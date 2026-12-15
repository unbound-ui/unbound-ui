//! 纯字节 UTF-8 安全字符串原语（零裸切片、永不因非字符边界触发 panic）。
//!
//! 面向全工作区与下游应用提供前缀匹配、前缀剥离与字节上限截断能力，
//! 配合工作区 `clippy::string_slice = "deny"` 与 `clippy.toml` 门禁根治字符串切片越界崩溃。

/// 以纯字节方式执行忽略 ASCII 大小写的前缀匹配（零切片、永不 panic）。
///
/// 对 ASCII 字母不区分大小写，对非 ASCII 的多字节 UTF-8 字节按原字节精确比对；
/// 即使 `prefix` 字节长度落在 `haystack` 的多字节字符内部，也只会安全返回 `false`。
#[must_use]
pub fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// 以纯字节方式移除忽略 ASCII 大小写的前缀并返回剩余子串（零裸切片、永不 panic）。
///
/// 当且仅当 [`starts_with_ignore_ascii_case`] 返回 `true` 时，`prefix.len()` 必然落在
/// `haystack` 的合法 UTF-8 字符边界上，通过 `str::get` 安全返回剩余部分；否则返回 `None`。
#[must_use]
pub fn strip_prefix_ignore_ascii_case<'a>(haystack: &'a str, prefix: &str) -> Option<&'a str> {
    if starts_with_ignore_ascii_case(haystack, prefix) {
        haystack.get(prefix.len()..)
    } else {
        None
    }
}

/// 按最大字节上限安全截断 UTF-8 字符串，向下对齐到最近的合法字符边界（永不 panic）。
///
/// 基于 `str::floor_char_boundary` 定位不超过 `max_bytes` 的最大字符边界：
/// - `max_bytes >= text.len()` 时原样返回 `text`；
/// - `max_bytes == 0` 或小于首个字符字节宽度时返回空串 `""`。
#[must_use]
pub fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> &str {
    let mut end = max_bytes.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::{
        starts_with_ignore_ascii_case, strip_prefix_ignore_ascii_case, truncate_utf8_bytes,
    };

    #[test]
    fn starts_with_ignore_ascii_case_handles_ascii_cjk_emoji_and_empty() {
        assert!(starts_with_ignore_ascii_case("Bearer token", "bearer "));
        assert!(starts_with_ignore_ascii_case(
            "HTTP://example.com",
            "http://"
        ));
        assert!(starts_with_ignore_ascii_case("anything", ""));
        assert!(starts_with_ignore_ascii_case("", ""));
        assert!(!starts_with_ignore_ascii_case("", "a"));
        assert!(!starts_with_ignore_ascii_case("ab", "abc"));

        // 前缀字节长度落在中文多字节字符内部时必须安全返回 false。
        let cjk = "中文路径/docs"; // lang-ok: UTF-8 CJK test fixture
        assert!(!starts_with_ignore_ascii_case(cjk, "a"));
        assert!(!starts_with_ignore_ascii_case(cjk, "ab"));
        assert!(starts_with_ignore_ascii_case(cjk, "中文")); // lang-ok: UTF-8 CJK test fixture
        assert!(!starts_with_ignore_ascii_case(cjk, "文")); // lang-ok: UTF-8 CJK test fixture

        // Emoji 4 字节序列与混合 ASCII 大小写。
        let mixed = "🚀Launch项目"; // lang-ok: UTF-8 Emoji+CJK test fixture
        assert!(starts_with_ignore_ascii_case(mixed, "🚀launch"));
        assert!(!starts_with_ignore_ascii_case(mixed, "ab"));
    }

    #[test]
    fn strip_prefix_ignore_ascii_case_returns_safe_remainder() {
        assert_eq!(
            strip_prefix_ignore_ascii_case("HTTPS://Example.org/path", "https://"),
            Some("Example.org/path")
        );
        assert_eq!(strip_prefix_ignore_ascii_case("abc", ""), Some("abc"));
        assert_eq!(strip_prefix_ignore_ascii_case("", ""), Some(""));
        assert_eq!(strip_prefix_ignore_ascii_case("abc", "abcd"), None);

        let cjk = "前缀:中文内容"; // lang-ok: UTF-8 CJK test fixture
        assert_eq!(
            strip_prefix_ignore_ascii_case(cjk, "前缀:"), // lang-ok: UTF-8 CJK test fixture
            Some("中文内容")                              // lang-ok: UTF-8 CJK test fixture
        );
        assert_eq!(strip_prefix_ignore_ascii_case(cjk, "x"), None);

        let emoji_prefixed = "File:🎉成功"; // lang-ok: UTF-8 Emoji+CJK test fixture
        assert_eq!(
            strip_prefix_ignore_ascii_case(emoji_prefixed, "file:"),
            Some("🎉成功") // lang-ok: UTF-8 Emoji+CJK test fixture
        );
    }

    #[test]
    fn truncate_utf8_bytes_aligns_down_on_every_byte_boundary() {
        assert_eq!(truncate_utf8_bytes("", 0), "");
        assert_eq!(truncate_utf8_bytes("", 10), "");
        assert_eq!(truncate_utf8_bytes("hello", 0), "");
        assert_eq!(truncate_utf8_bytes("hello", 3), "hel");
        assert_eq!(truncate_utf8_bytes("hello", 99), "hello");

        // 中文每字 3 字节，验证所有内部字节偏移均向下对齐且不 panic。
        let cjk = "你好世界"; // lang-ok: UTF-8 CJK test fixture
        assert_eq!(truncate_utf8_bytes(cjk, 0), "");
        assert_eq!(truncate_utf8_bytes(cjk, 1), "");
        assert_eq!(truncate_utf8_bytes(cjk, 2), "");
        assert_eq!(truncate_utf8_bytes(cjk, 3), "你"); // lang-ok: UTF-8 CJK test fixture
        assert_eq!(truncate_utf8_bytes(cjk, 4), "你"); // lang-ok: UTF-8 CJK test fixture
        assert_eq!(truncate_utf8_bytes(cjk, 5), "你"); // lang-ok: UTF-8 CJK test fixture
        assert_eq!(truncate_utf8_bytes(cjk, 6), "你好"); // lang-ok: UTF-8 CJK test fixture
        assert_eq!(truncate_utf8_bytes(cjk, 12), cjk);
        assert_eq!(truncate_utf8_bytes(cjk, 64), cjk);

        // Emoji 4 字节与混合字符串遍历全部字节偏移。
        let mixed = "a🚀中🔥z"; // lang-ok: UTF-8 Emoji+CJK test fixture
        for max_bytes in 0..=mixed.len() + 2 {
            let sliced = truncate_utf8_bytes(mixed, max_bytes);
            assert!(sliced.len() <= max_bytes);
            assert!(mixed.starts_with(sliced));
        }
        assert_eq!(truncate_utf8_bytes(mixed, 1), "a");
        assert_eq!(truncate_utf8_bytes(mixed, 4), "a");
        assert_eq!(truncate_utf8_bytes(mixed, 5), "a🚀");
        assert_eq!(truncate_utf8_bytes(mixed, 7), "a🚀");
        assert_eq!(truncate_utf8_bytes(mixed, 8), "a🚀中"); // lang-ok: UTF-8 Emoji+CJK test fixture
    }
}
