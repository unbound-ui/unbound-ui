//! 纯规则区域数字格式化。

use std::fmt::Write as _;

use crate::tag::primary_subtag_raw;

/// 防止极端 `decimals` 参数导致异常大内存分配的安全上限。
const MAX_FORMAT_DECIMALS: usize = 128;

/// 按 BCP-47 语言标签习惯的千分位与小数点分隔符，将数字格式化并追加写入调用方缓冲区 `out`。
///
/// 边界语义：
/// - `NaN` 统一输出 `"NaN"`（不带负号）；
/// - `+∞` / `-∞` 分别输出 `"inf"` / `"-inf"`；
/// - 极大 `decimals` 自动钳制至 `128`，避免异常内存分配；
/// - 负值四舍五入后全零（如 `-0.0` 或 `-0.001` 保留 2 位小数）不输出前导负号。
pub fn format_number_into(locale_tag: &str, value: f64, decimals: usize, out: &mut String) {
    if value.is_nan() {
        out.push_str("NaN");
        return;
    }
    if value.is_infinite() {
        if value.is_sign_negative() {
            out.push_str("-inf");
        } else {
            out.push_str("inf");
        }
        return;
    }

    let capped_decimals = decimals.min(MAX_FORMAT_DECIMALS);
    let abs = value.abs();
    let mut raw = String::with_capacity(24 + capped_decimals);
    let _ = write!(&mut raw, "{abs:.capped_decimals$}");

    let (int_part, frac_part) = match raw.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (raw.as_str(), None),
    };

    let is_all_zero = int_part.bytes().all(|b| b == b'0')
        && frac_part.is_none_or(|f| f.bytes().all(|b| b == b'0'));
    let neg = value.is_sign_negative() && !is_all_zero;

    let (thousands_sep, decimal_sep) = match primary_subtag_raw(locale_tag) {
        Some(primary)
            if primary.eq_ignore_ascii_case("de") || primary.eq_ignore_ascii_case("fr") =>
        {
            ('.', ',')
        }
        _ => (',', '.'),
    };

    let sep_count = int_part.len().saturating_sub(1) / 3;
    let frac_extra = frac_part.map_or(0, |f| if f.is_empty() { 0 } else { f.len() + 1 });
    out.reserve(usize::from(neg) + int_part.len() + sep_count + frac_extra);

    if neg {
        out.push('-');
    }

    // 单趟正向写入整数部分与千分位分隔符，消除临时反转缓冲区分配。
    let first_group = match int_part.len() % 3 {
        0 => 3,
        rem => rem,
    };
    for (idx, ch) in int_part.chars().enumerate() {
        if idx >= first_group && (idx - first_group) % 3 == 0 {
            out.push(thousands_sep);
        }
        out.push(ch);
    }

    if let Some(frac) = frac_part
        && !frac.is_empty()
    {
        out.push(decimal_sep);
        out.push_str(frac);
    }
}

/// 按 BCP-47 语言标签习惯的千分位与小数点分隔符格式化数字。
#[must_use]
pub fn format_number(locale_tag: &str, value: f64, decimals: usize) -> String {
    let mut out = String::new();
    format_number_into(locale_tag, value, decimals, &mut out);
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
        assert_eq!(format_number("en-US", 10_000.0, 0), "10,000");
        assert_eq!(format_number("en-US", 100_000.0, 0), "100,000");
    }

    #[test]
    fn formats_non_finite_rounded_zero_and_reuses_buffer() {
        assert_eq!(format_number("en-US", f64::NAN, 2), "NaN");
        assert_eq!(format_number("de-DE", -f64::NAN, 2), "NaN");
        assert_eq!(format_number("en-US", f64::INFINITY, 2), "inf");
        assert_eq!(format_number("de-DE", f64::NEG_INFINITY, 2), "-inf");
        // 四舍五入后全零的极小负数不输出 `-0.00`。
        assert_eq!(format_number("en-US", -0.000_1, 2), "0.00");
        // 极端小数位参数受安全上限保护，不触发 OOM。
        let extreme = format_number("en-US", 1.5, usize::MAX);
        assert!(extreme.starts_with("1.5000"));
        assert!(extreme.len() <= 2 + MAX_FORMAT_DECIMALS);

        // 缓冲区复用追加语义。
        let mut buf = String::from("Total: ");
        format_number_into("de-DE", 12_345.6, 1, &mut buf);
        assert_eq!(buf, "Total: 12.345,6");
    }
}
