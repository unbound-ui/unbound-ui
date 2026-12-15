//! 跨平台操作系统首选语言（System Locale）只读探测模块。
//!
//! 遵循「纯逻辑层 + 原生平台后端层」分层范式（零外部第三方 crate、零磁盘 I/O）：
//! * 最高优先级支持 `UNBOUND_LOCALE` 环境变量覆写（用于测试与排障，支持单标签或
//!   冒号/逗号/分号分隔的偏好列表）；
//! * Windows：优先调用 `GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, ...)` 获取有序
//!   UI 语言列表，失败或结果为空时回退至 `GetUserDefaultLocaleName`；
//! * Unix：按 `LC_ALL` > `LC_MESSAGES` > `LANG` 优先级读取环境变量，并展开冒号分隔的
//!   `LANGUAGE` 偏好列表；
//! * 其他平台或全部探测失败时返回空列表。

/// 将原始区域字符串规范化为标准 BCP-47 语言标签。
///
/// 处理规则：
/// 1. 去除首尾空白，并剥离 `.encoding`（如 `.UTF-8`）与 `@modifier`（如 `@euro`）；
/// 2. 过滤空串以及 POSIX 默认占位符 `C` / `POSIX`（不区分大小写）；
/// 3. 将下划线 `_` 转换为连字符 `-`，按 BCP-47 规则规范各子标签大小写：
///    主语言小写（`zh`）、4 字母脚本首字母大写（`Hans`/`Hant`）、2 字母或 3 数字地区大写（`CN`/`TW`/`419`）。
#[must_use]
pub fn normalize_locale_tag(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 剥离编码后缀（`.UTF-8`）与修饰符（`@euro`）。
    let base = match trimmed.find(['.', '@']) {
        Some(idx) => trimmed.get(..idx).unwrap_or(trimmed).trim(),
        None => trimmed,
    };
    if base.is_empty() || base.eq_ignore_ascii_case("c") || base.eq_ignore_ascii_case("posix") {
        return None;
    }

    let mut formatted = Vec::new();
    let mut after_singleton = false;
    for (index, part) in base.split(['-', '_']).filter(|s| !s.is_empty()).enumerate() {
        if !part.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        if index == 0 {
            formatted.push(part.to_ascii_lowercase());
            continue;
        }
        if after_singleton {
            formatted.push(part.to_ascii_lowercase());
            continue;
        }
        if part.len() == 1 {
            after_singleton = true;
            formatted.push(part.to_ascii_lowercase());
        } else if part.len() == 4 && part.bytes().all(|b| b.is_ascii_alphabetic()) {
            let mut chars = part.chars();
            if let Some(first) = chars.next() {
                let mut script = String::with_capacity(4);
                script.push(first.to_ascii_uppercase());
                for ch in chars {
                    script.push(ch.to_ascii_lowercase());
                }
                formatted.push(script);
            }
        } else if (part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic()))
            || (part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit()))
        {
            formatted.push(part.to_ascii_uppercase());
        } else {
            formatted.push(part.to_ascii_lowercase());
        }
    }

    if formatted.is_empty() {
        None
    } else {
        Some(formatted.join("-"))
    }
}

/// 按 POSIX 区域环境变量优先级解析有序、去重的首选语言标签列表。
///
/// 优先级顺序为 `LC_ALL` > `LC_MESSAGES` > `LANG`，随后展开冒号分隔的 `LANGUAGE`
/// 偏好列表；所有条目均经 [`normalize_locale_tag`] 规范化并去重保序（按 ASCII 忽略大小写判重）。
#[must_use]
pub fn parse_posix_locale_env(
    lc_all: Option<&str>,
    lc_messages: Option<&str>,
    lang: Option<&str>,
    language: Option<&str>,
) -> Vec<String> {
    let mut out = Vec::new();
    for candidate in [lc_all, lc_messages, lang].into_iter().flatten() {
        if let Some(tag) = normalize_locale_tag(candidate) {
            push_unique_locale(&mut out, tag);
        }
    }
    if let Some(raw_list) = language {
        for item in raw_list.split(':') {
            if let Some(tag) = normalize_locale_tag(item) {
                push_unique_locale(&mut out, tag);
            }
        }
    }
    out
}

/// 解析 `UNBOUND_LOCALE` 覆写字符串（支持单标签或冒号/逗号/分号分隔的多标签列表）。
fn parse_override_locales(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw.split([':', ',', ';']) {
        if let Some(tag) = normalize_locale_tag(item) {
            push_unique_locale(&mut out, tag);
        }
    }
    out
}

/// 向偏好列表追加语言标签，按 ASCII 忽略大小写去重保序。
fn push_unique_locale(out: &mut Vec<String>, tag: String) {
    if !out
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(&tag))
    {
        out.push(tag);
    }
}

/// 解析 Win32 `MULTI_SZ` 双 NUL 结尾 UTF-16 语言列表并规范化、去重保序。
#[cfg(any(windows, test))]
fn parse_win32_multi_sz(buf: &[u16]) -> Vec<String> {
    let mut out = Vec::new();
    for segment in buf.split(|&u| u == 0) {
        if segment.is_empty() {
            break;
        }
        let raw = String::from_utf16_lossy(segment);
        if let Some(tag) = normalize_locale_tag(&raw) {
            push_unique_locale(&mut out, tag);
        }
    }
    out
}

/// 查询当前操作系统的有序首选语言标签列表（已按 BCP-47 规范化并去重）。
///
/// 若设置了有效的 `UNBOUND_LOCALE` 环境变量，则优先返回该覆写列表；
/// 否则查询原生操作系统 API 或 POSIX 环境变量。
#[must_use]
pub fn system_preferred_locales() -> Vec<String> {
    if let Ok(raw) = std::env::var("UNBOUND_LOCALE") {
        let overridden = parse_override_locales(&raw);
        if !overridden.is_empty() {
            return overridden;
        }
    }

    #[cfg(windows)]
    {
        win32::preferred_locales()
    }
    #[cfg(unix)]
    {
        unix::preferred_locales()
    }
    #[cfg(not(any(windows, unix)))]
    {
        Vec::new()
    }
}

/// 查询当前操作系统的第一首选语言标签（等价于 [`system_preferred_locales`] 的首元素）。
#[must_use]
pub fn system_locale_tag() -> Option<String> {
    system_preferred_locales().into_iter().next()
}

#[cfg(windows)]
mod win32 {
    use ::windows::Win32::Globalization::{
        GetUserDefaultLocaleName, GetUserPreferredUILanguages, MUI_LANGUAGE_NAME,
    };
    use ::windows::Win32::System::SystemServices::LOCALE_NAME_MAX_LENGTH;
    use ::windows::core::PWSTR;

    use super::{normalize_locale_tag, parse_win32_multi_sz};

    pub(super) fn preferred_locales() -> Vec<String> {
        let preferred = query_user_preferred_ui_languages();
        if !preferred.is_empty() {
            return preferred;
        }
        query_user_default_locale_name().into_iter().collect()
    }

    fn query_user_preferred_ui_languages() -> Vec<String> {
        let mut num_languages: u32 = 0;
        let mut buf_len: u32 = 0;
        // SAFETY: 首次调用传入 `None` 与 `buf_len = 0` 查询所需 UTF-16 字符数，
        // `num_languages` 与 `buf_len` 均为栈上有效可写指针。
        let query_ok = unsafe {
            GetUserPreferredUILanguages(
                MUI_LANGUAGE_NAME,
                &raw mut num_languages,
                None,
                &raw mut buf_len,
            )
        };
        if query_ok.is_err() || buf_len <= 1 {
            return Vec::new();
        }

        let mut buf = vec![0u16; buf_len as usize];
        // SAFETY: `buf` 已分配 `buf_len` 个 UTF-16 单元，`PWSTR::from_raw(buf.as_mut_ptr())`
        // 指向有效可写内存，且与 `buf_len` 长度严格一致。
        let fill_ok = unsafe {
            GetUserPreferredUILanguages(
                MUI_LANGUAGE_NAME,
                &raw mut num_languages,
                Some(PWSTR::from_raw(buf.as_mut_ptr())),
                &raw mut buf_len,
            )
        };
        if fill_ok.is_err() {
            return Vec::new();
        }
        let used = (buf_len as usize).min(buf.len());
        parse_win32_multi_sz(&buf[..used])
    }

    fn query_user_default_locale_name() -> Option<String> {
        let mut buf = [0u16; LOCALE_NAME_MAX_LENGTH as usize];
        // SAFETY: `buf` 为栈上有效可写 UTF-16 切片，长度为 `LOCALE_NAME_MAX_LENGTH`。
        let written = unsafe { GetUserDefaultLocaleName(&mut buf) };
        let Ok(written_len) = usize::try_from(written) else {
            return None;
        };
        if written_len <= 1 {
            return None;
        }
        let len = written_len.saturating_sub(1).min(buf.len());
        let slice = &buf[..len];
        let end = slice.iter().position(|&u| u == 0).unwrap_or(slice.len());
        let raw = String::from_utf16_lossy(&slice[..end]);
        normalize_locale_tag(&raw)
    }
}

#[cfg(unix)]
mod unix {
    use super::parse_posix_locale_env;

    pub(super) fn preferred_locales() -> Vec<String> {
        let lc_all = std::env::var("LC_ALL").ok();
        let lc_messages = std::env::var("LC_MESSAGES").ok();
        let lang = std::env::var("LANG").ok();
        let language = std::env::var("LANGUAGE").ok();
        parse_posix_locale_env(
            lc_all.as_deref(),
            lc_messages.as_deref(),
            lang.as_deref(),
            language.as_deref(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvRestoreGuard {
        key: &'static str,
        previous: Option<String>,
    }

    impl EnvRestoreGuard {
        fn set(key: &'static str, value: &str) -> Self {
            let previous = std::env::var(key).ok();
            // SAFETY: 测试内通过 `ENV_LOCK` 串行化环境变量变更并在作用域结束时还原。
            unsafe {
                std::env::set_var(key, value);
            }
            Self { key, previous }
        }

        fn remove(key: &'static str) -> Self {
            let previous = std::env::var(key).ok();
            // SAFETY: 测试内通过 `ENV_LOCK` 串行化环境变量变更并在作用域结束时还原。
            unsafe {
                std::env::remove_var(key);
            }
            Self { key, previous }
        }
    }

    impl Drop for EnvRestoreGuard {
        fn drop(&mut self) {
            match &self.previous {
                Some(prev) => {
                    // SAFETY: 与 `set` 配对还原进程环境变量，受 `ENV_LOCK` 保护。
                    unsafe {
                        std::env::set_var(self.key, prev);
                    }
                }
                None => {
                    // SAFETY: 与 `set` 配对清理进程环境变量，受 `ENV_LOCK` 保护。
                    unsafe {
                        std::env::remove_var(self.key);
                    }
                }
            }
        }
    }

    #[test]
    fn normalize_locale_tag_strips_encoding_modifier_filters_posix_and_formats_bcp47() {
        assert_eq!(
            normalize_locale_tag("zh_CN.UTF-8"),
            Some("zh-CN".to_owned())
        );
        assert_eq!(
            normalize_locale_tag("  en_US.utf8@euro  "),
            Some("en-US".to_owned())
        );
        assert_eq!(
            normalize_locale_tag("ZH_hans_cn"),
            Some("zh-Hans-CN".to_owned())
        );
        assert_eq!(
            normalize_locale_tag("zh-HANT-tw"),
            Some("zh-Hant-TW".to_owned())
        );
        assert_eq!(normalize_locale_tag("es_419"), Some("es-419".to_owned()));
        assert_eq!(
            normalize_locale_tag("sr_RS@latin"),
            Some("sr-RS".to_owned())
        );
        assert_eq!(normalize_locale_tag("ja"), Some("ja".to_owned()));
        assert_eq!(
            normalize_locale_tag("en-US-u-ca-gregory"),
            Some("en-US-u-ca-gregory".to_owned())
        );

        assert_eq!(normalize_locale_tag(""), None);
        assert_eq!(normalize_locale_tag("   "), None);
        assert_eq!(normalize_locale_tag("C"), None);
        assert_eq!(normalize_locale_tag("C.UTF-8"), None);
        assert_eq!(normalize_locale_tag("POSIX"), None);
        assert_eq!(normalize_locale_tag("posix@euro"), None);
        assert_eq!(normalize_locale_tag("bad/locale"), None);
    }

    #[test]
    fn parse_posix_locale_env_respects_priority_expands_language_and_deduplicates() {
        assert_eq!(
            parse_posix_locale_env(
                Some("ja_JP.UTF-8"),
                Some("zh_CN.UTF-8"),
                Some("en_US.UTF-8"),
                Some("ko_KR:zh_CN:fr_FR"),
            ),
            vec!["ja-JP", "zh-CN", "en-US", "ko-KR", "fr-FR"]
        );

        assert_eq!(
            parse_posix_locale_env(
                Some("C.UTF-8"),
                Some("zh_TW.UTF-8"),
                Some("en_US.UTF-8"),
                Some("zh_TW:en_US:ja_JP"),
            ),
            vec!["zh-TW", "en-US", "ja-JP"]
        );

        assert_eq!(
            parse_posix_locale_env(
                None,
                None,
                Some("POSIX"),
                Some("C:fr_FR.UTF-8:zh_hans_CN:fr-FR"),
            ),
            vec!["fr-FR", "zh-Hans-CN"]
        );

        assert!(parse_posix_locale_env(None, Some("C"), Some("POSIX"), Some("")).is_empty());
    }

    #[test]
    fn parse_win32_multi_sz_extracts_ordered_unique_tags() {
        let mut wide: Vec<u16> = Vec::new();
        for entry in ["zh-Hans-CN", "en-US", "zh-hans-cn", "ja-JP"] {
            wide.extend(entry.encode_utf16());
            wide.push(0);
        }
        wide.push(0);
        // 追加尾随垃圾以验证遇到双 NUL 时立即停止解析。
        wide.extend("ko-KR".encode_utf16());
        wide.push(0);

        assert_eq!(
            parse_win32_multi_sz(&wide),
            vec!["zh-Hans-CN", "en-US", "ja-JP"]
        );
    }

    #[test]
    fn system_preferred_locales_honors_unbound_locale_override() {
        let _lock = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _guard = EnvRestoreGuard::set("UNBOUND_LOCALE", "fr_FR:zh_CN.UTF-8:fr-FR");

        assert_eq!(system_preferred_locales(), vec!["fr-FR", "zh-CN"]);
        assert_eq!(system_locale_tag(), Some("fr-FR".to_owned()));
    }

    #[test]
    fn parse_win32_multi_sz_handles_empty_double_nul_buffer() {
        assert!(parse_win32_multi_sz(&[0, 0]).is_empty());
        assert!(parse_win32_multi_sz(&[]).is_empty());
    }

    #[test]
    fn system_preferred_locales_falls_back_when_unbound_locale_is_empty_or_posix_c() {
        let _lock = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        #[cfg(unix)]
        let _lc_all = EnvRestoreGuard::set("LC_ALL", "ja_JP.UTF-8");
        #[cfg(unix)]
        let _language = EnvRestoreGuard::remove("LANGUAGE");

        let expected = {
            let _unset = EnvRestoreGuard::remove("UNBOUND_LOCALE");
            system_preferred_locales()
        };
        #[cfg(unix)]
        assert_eq!(expected.first().map(String::as_str), Some("ja-JP"));

        for invalid in ["", "   ", "C", "C.UTF-8", "POSIX"] {
            let _guard = EnvRestoreGuard::set("UNBOUND_LOCALE", invalid);
            assert_eq!(
                system_preferred_locales(),
                expected,
                "UNBOUND_LOCALE={invalid:?} should fall back to platform backend"
            );
        }
    }
}
