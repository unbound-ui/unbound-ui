//! 国际化缺失键守卫、原始点分键泄漏检测与强类型词典查表契约。
//!
//! 为框架层及下游应用提供编译期之外的纵深防御：
//! - [`MissingKeyPolicy`] / [`StrictMissingKeyGuard`]：支持在测试期或严格模式下拦截缺失键静默回退；
//! - [`looks_like_raw_i18n_key`] / [`contains_raw_i18n_key_token`]：检测意外裸露在 UI 文本中的原始 dot-key（例如 `toast.clipboard.copy_badge`）；
//! - [`I18nCatalog`]：供 `unbound-i18n-codegen` 生成的强类型词典实现统一的键清单与非静默查表契约。

use std::fmt;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

/// 当策略为 [`MissingKeyPolicy::FallbackToPlaceholder`] 时返回的显眼占位文案（避免暴露内部键名）。
pub const MISSING_KEY_PLACEHOLDER: &str = "<missing-i18n-key>";

/// 运行期或测试期遇到缺失 i18n 键时的处理策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MissingKeyPolicy {
    /// 兼容默认：记录缺失计数后回退返回原键名。
    #[default]
    FallbackToKey = 0,
    /// 安全回退：记录缺失计数并返回统一占位文案 [`MISSING_KEY_PLACEHOLDER`]，避免裸露内部键名。
    FallbackToPlaceholder = 1,
    /// 严格拦截：记录缺失计数并立即 `panic!`，推荐在测试套件与开发态启用。
    Panic = 2,
}

impl MissingKeyPolicy {
    #[must_use]
    const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::FallbackToPlaceholder,
            2 => Self::Panic,
            _ => Self::FallbackToKey,
        }
    }
}

static MISSING_KEY_POLICY: AtomicU8 = AtomicU8::new(MissingKeyPolicy::FallbackToKey as u8);
static MISSING_KEY_COUNT: AtomicU64 = AtomicU64::new(0);

/// 获取当前全局缺失键处理策略。
#[must_use]
pub fn missing_key_policy() -> MissingKeyPolicy {
    MissingKeyPolicy::from_u8(MISSING_KEY_POLICY.load(Ordering::Relaxed))
}

/// 设置全局缺失键处理策略。
pub fn set_missing_key_policy(policy: MissingKeyPolicy) {
    MISSING_KEY_POLICY.store(policy as u8, Ordering::Relaxed);
}

/// 返回自进程启动或上次重置以来累计捕获的缺失键次数。
#[must_use]
pub fn missing_key_count() -> u64 {
    MISSING_KEY_COUNT.load(Ordering::Relaxed)
}

/// 将全局缺失键计数器归零（通常在测试前调用）。
pub fn reset_missing_key_count() {
    MISSING_KEY_COUNT.store(0, Ordering::Relaxed);
}

/// 作用域级缺失键策略守卫（`Drop` 时自动恢复原策略）。
#[derive(Debug)]
pub struct StrictMissingKeyGuard {
    prev: MissingKeyPolicy,
}

impl StrictMissingKeyGuard {
    /// 进入严格模式（遇到任意缺失键立即 `panic!`），离开作用域时恢复原策略。
    #[must_use]
    pub fn enter() -> Self {
        Self::with_policy(MissingKeyPolicy::Panic)
    }

    /// 以指定 [`MissingKeyPolicy`] 进入作用域守卫，离开作用域时恢复原策略。
    #[must_use]
    pub fn with_policy(policy: MissingKeyPolicy) -> Self {
        let prev = missing_key_policy();
        set_missing_key_policy(policy);
        Self { prev }
    }
}

impl Drop for StrictMissingKeyGuard {
    fn drop(&mut self) {
        set_missing_key_policy(self.prev);
    }
}

/// 强校验查表缺失键错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingKeyError {
    /// 词典名称（例如结构体名或命名空间）。
    pub catalog: String,
    /// 查找时激活的语种标签。
    pub locale: String,
    /// 未命中的键名。
    pub key: String,
}

impl MissingKeyError {
    /// 构造缺失键错误。
    #[must_use]
    pub fn new(
        catalog: impl Into<String>,
        locale: impl Into<String>,
        key: impl Into<String>,
    ) -> Self {
        Self {
            catalog: catalog.into(),
            locale: locale.into(),
            key: key.into(),
        }
    }
}

impl fmt::Display for MissingKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "missing i18n key '{}' in catalog '{}' for locale '{}'",
            self.key, self.catalog, self.locale
        )
    }
}

impl std::error::Error for MissingKeyError {}

/// 按当前全局 [`MissingKeyPolicy`] 处理缺失键事件。
///
/// - 始终递增 [`missing_key_count`]；
/// - [`MissingKeyPolicy::Panic`] 立即触发 `panic!`；
/// - [`MissingKeyPolicy::FallbackToPlaceholder`] 返回 [`MISSING_KEY_PLACEHOLDER`]；
/// - [`MissingKeyPolicy::FallbackToKey`] 返回原始 `key`。
#[must_use]
pub fn handle_missing_key<'a>(catalog: &str, locale: &str, key: &'a str) -> &'a str {
    MISSING_KEY_COUNT.fetch_add(1, Ordering::Relaxed);
    match missing_key_policy() {
        MissingKeyPolicy::FallbackToKey => key,
        MissingKeyPolicy::FallbackToPlaceholder => MISSING_KEY_PLACEHOLDER,
        MissingKeyPolicy::Panic => {
            panic!(
                "missing i18n key '{key}' in catalog '{catalog}' for locale '{locale}' (strict mode enabled)"
            );
        }
    }
}

/// 强类型词典统一元信息与受控查表契约。
///
/// 由 `unbound-i18n-codegen` 自动为生成的词典结构体实现，使强类型静态字段访问与
/// 受控动态键查表共享同一套编译期真相源，彻底消除无界字符串静默回退。
pub trait I18nCatalog {
    /// 当前词典已编译期校验的语种标签列表。
    const LOCALES: &'static [&'static str];

    /// 当前词典已注册的全部原始键名列表（按字典序）。
    const KEYS: &'static [&'static str];

    /// 按原始键名查找无占位符纯文本词条；键不存在时返回 `None`，绝不静默回退原键名。
    #[must_use]
    fn lookup_plain(&self, key: &str) -> Option<&str>;

    /// 强校验查找无占位符纯文本词条；键不存在时返回结构化 [`MissingKeyError`]。
    ///
    /// # Errors
    ///
    /// 当 `key` 不存在于当前词典纯文本条目集合中时返回 [`MissingKeyError`]。
    fn strict_lookup_plain(
        &self,
        catalog: &str,
        locale: &str,
        key: &str,
    ) -> Result<&str, MissingKeyError> {
        self.lookup_plain(key)
            .ok_or_else(|| MissingKeyError::new(catalog, locale, key))
    }

    /// 查找纯文本词条，未命中时委托 [`handle_missing_key`] 按全局策略处理。
    #[must_use]
    fn lookup_plain_or_guard<'a>(&'a self, catalog: &str, locale: &str, key: &'a str) -> &'a str {
        if let Some(val) = self.lookup_plain(key) {
            val
        } else {
            handle_missing_key(catalog, locale, key)
        }
    }
}

/// 常见文件扩展名白名单（避免将 `settings.json` / `main.rs` 误判为原始 i18n 键）。
const COMMON_FILE_EXTENSIONS: [&str; 42] = [
    "rs", "toml", "json", "yaml", "yml", "md", "txt", "png", "jpg", "jpeg", "gif", "webp", "svg",
    "ico", "bmp", "mp3", "mp4", "wav", "ogg", "flac", "zip", "tar", "gz", "7z", "exe", "dll", "so",
    "dylib", "log", "cfg", "ini", "env", "lock", "css", "html", "htm", "js", "ts", "py", "sh",
    "pdf", "csv",
];

/// 常见域名顶级后缀白名单（避免将 `docs.rs` / `example.com` 误判为原始 i18n 键）。
const COMMON_DOMAIN_TLDS: [&str; 14] = [
    "com", "org", "net", "io", "dev", "cn", "edu", "gov", "app", "gg", "ai", "co", "me", "uk",
];

/// 常见 UI / i18n 命名空间首段前缀（用于两段式 `prefix.key` 精准识别）。
const KNOWN_I18N_PREFIXES: [&str; 48] = [
    "toast",
    "dialog",
    "menu",
    "btn",
    "button",
    "label",
    "title",
    "error",
    "err",
    "warn",
    "warning",
    "msg",
    "message",
    "hint",
    "tooltip",
    "nav",
    "settings",
    "status",
    "action",
    "panel",
    "tab",
    "modal",
    "alert",
    "confirm",
    "clipboard",
    "i18n",
    "common",
    "app",
    "window",
    "sidebar",
    "toolbar",
    "footer",
    "header",
    "empty",
    "loading",
    "search",
    "filter",
    "sort",
    "view",
    "edit",
    "file",
    "help",
    "about",
    "update",
    "updater",
    "welcome",
    "tray",
    "shortcut",
];

/// 判断单个点分段是否为合法小写标识符片段（`[a-z][a-z0-9_-]*`）。
#[must_use]
fn is_valid_key_segment(seg: &str) -> bool {
    let mut bytes = seg.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// 判断给定文本整体是否疑似未翻译的原始点分 i18n 键名（例如 `toast.clipboard.copy_badge`）。
///
/// 设计上避免误报正常自然语言句子、文件名（如 `settings.json`）、版本号（如 `v1.2.3`）
/// 以及域名（如 `example.com`），供编译期校验与 UI/测试期防泄漏断言复用。
#[must_use]
pub fn looks_like_raw_i18n_key(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) || !trimmed.contains('.') {
        return false;
    }

    let mut seg_count = 0usize;
    let mut first_seg = "";
    let mut last_seg = "";
    let mut has_underscore = false;

    for seg in trimmed.split('.') {
        if !is_valid_key_segment(seg) {
            return false;
        }
        if seg_count == 0 {
            first_seg = seg;
        }
        last_seg = seg;
        if seg.contains('_') {
            has_underscore = true;
        }
        seg_count += 1;
    }

    if seg_count < 2 {
        return false;
    }

    if COMMON_FILE_EXTENSIONS.contains(&last_seg) || COMMON_DOMAIN_TLDS.contains(&last_seg) {
        return false;
    }

    if seg_count >= 3 {
        return true;
    }

    // 两段式（`a.b`）：要求包含下划线或首段命中常见 UI/i18n 命名空间，降低误报率。
    has_underscore || KNOWN_I18N_PREFIXES.contains(&first_seg)
}

/// 扫描复合展示文本，返回首个疑似裸露的原始点分 i18n 键片段。
///
/// 可直接捕获拼接展示中的键泄漏，例如 `"toast.clipboard.copy_badge · toast.clipboard.copy_detail"`。
#[must_use]
pub fn contains_raw_i18n_key_token(text: &str) -> Option<&str> {
    for raw_token in text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '\u{00B7}' | '|' | '/' | ',' | ';' | '(' | ')' | '[' | ']' | '<' | '>'
            )
    }) {
        let token = raw_token.trim_matches(|c: char| matches!(c, ':' | '"' | '\'' | '`'));
        if looks_like_raw_i18n_key(token) {
            return Some(token);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static TEST_POLICY_LOCK: Mutex<()> = Mutex::new(());

    struct DemoCatalog;

    impl I18nCatalog for DemoCatalog {
        const LOCALES: &'static [&'static str] = &["en-US", "zh-CN"];
        const KEYS: &'static [&'static str] = &["ok", "toast.clipboard.copy_badge"];

        fn lookup_plain(&self, key: &str) -> Option<&str> {
            match key {
                "ok" => Some("OK"),
                "toast.clipboard.copy_badge" => Some("Copied"),
                _ => None,
            }
        }
    }

    #[test]
    fn detects_raw_i18n_keys_without_false_positives() {
        assert!(looks_like_raw_i18n_key("toast.clipboard.copy_badge"));
        assert!(looks_like_raw_i18n_key("toast.clipboard.copy_detail"));
        assert!(looks_like_raw_i18n_key("dialog.confirm_delete"));
        assert!(looks_like_raw_i18n_key("settings.appearance"));
        assert!(looks_like_raw_i18n_key("a.b.c"));

        assert!(!looks_like_raw_i18n_key("Copied to clipboard."));
        assert!(!looks_like_raw_i18n_key("settings.json"));
        assert!(!looks_like_raw_i18n_key("main.rs"));
        assert!(!looks_like_raw_i18n_key("example.com"));
        assert!(!looks_like_raw_i18n_key("docs.rs"));
        assert!(!looks_like_raw_i18n_key("v1.2.3"));
        assert!(!looks_like_raw_i18n_key("OK"));
        assert!(!looks_like_raw_i18n_key(""));
    }

    #[test]
    fn detects_raw_keys_inside_compound_toast_text() {
        let leaked = "toast.clipboard.copy_badge \u{00B7} toast.clipboard.copy_detail";
        assert_eq!(
            contains_raw_i18n_key_token(leaked),
            Some("toast.clipboard.copy_badge")
        );
        assert_eq!(
            contains_raw_i18n_key_token("Copied to clipboard \u{00B7} 24 bytes"),
            None
        );
        assert_eq!(
            contains_raw_i18n_key_token("Saved to settings.json successfully"),
            None
        );
    }

    #[test]
    fn catalog_strict_lookup_and_placeholder_policy_work() {
        let _lock = TEST_POLICY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cat = DemoCatalog;
        assert_eq!(cat.lookup_plain("ok"), Some("OK"));
        assert_eq!(cat.lookup_plain("missing.key"), None);
        assert_eq!(
            cat.strict_lookup_plain("DemoCatalog", "en-US", "ok"),
            Ok("OK")
        );
        let err = cat
            .strict_lookup_plain("DemoCatalog", "en-US", "toast.missing")
            .expect_err("missing key must return error");
        assert!(err.to_string().contains("toast.missing"));

        let before = missing_key_count();
        {
            let _guard =
                StrictMissingKeyGuard::with_policy(MissingKeyPolicy::FallbackToPlaceholder);
            assert_eq!(
                cat.lookup_plain_or_guard("DemoCatalog", "en-US", "toast.missing"),
                MISSING_KEY_PLACEHOLDER
            );
        }
        assert!(missing_key_count() > before);
    }

    #[test]
    #[should_panic(expected = "toast.clipboard.copy_badge")]
    fn strict_guard_panics_on_missing_key() {
        let _lock = TEST_POLICY_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _guard = StrictMissingKeyGuard::enter();
        let _ = handle_missing_key("DemoCatalog", "en-US", "toast.clipboard.copy_badge");
    }
}
