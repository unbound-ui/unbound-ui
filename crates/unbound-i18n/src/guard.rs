use std::fmt;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

pub const MISSING_KEY_PLACEHOLDER: &str = "<missing-i18n-key>";

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MissingKeyPolicy {
    #[default]
    FallbackToKey = 0,
    FallbackToPlaceholder = 1,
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

#[must_use]
pub fn missing_key_policy() -> MissingKeyPolicy {
    MissingKeyPolicy::from_u8(MISSING_KEY_POLICY.load(Ordering::Relaxed))
}

pub fn set_missing_key_policy(policy: MissingKeyPolicy) {
    MISSING_KEY_POLICY.store(policy as u8, Ordering::Relaxed);
}

#[must_use]
pub fn missing_key_count() -> u64 {
    MISSING_KEY_COUNT.load(Ordering::Relaxed)
}

pub fn reset_missing_key_count() {
    MISSING_KEY_COUNT.store(0, Ordering::Relaxed);
}

#[derive(Debug)]
pub struct StrictMissingKeyGuard {
    prev: MissingKeyPolicy,
}

impl StrictMissingKeyGuard {
    #[must_use]
    pub fn enter() -> Self {
        Self::with_policy(MissingKeyPolicy::Panic)
    }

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingKeyError {
    pub catalog: String,
    pub locale: String,
    pub key: String,
}

impl MissingKeyError {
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

pub trait I18nCatalog {
    const LOCALES: &'static [&'static str];

    const KEYS: &'static [&'static str];

    #[must_use]
    fn lookup_plain(&self, key: &str) -> Option<&str>;

    fn strict_lookup_plain(
        &self,
        catalog: &str,
        locale: &str,
        key: &str,
    ) -> Result<&str, MissingKeyError> {
        self.lookup_plain(key)
            .ok_or_else(|| MissingKeyError::new(catalog, locale, key))
    }

    #[must_use]
    fn lookup_plain_or_guard<'a>(&'a self, catalog: &str, locale: &str, key: &'a str) -> &'a str {
        if let Some(val) = self.lookup_plain(key) {
            val
        } else {
            handle_missing_key(catalog, locale, key)
        }
    }
}

const COMMON_FILE_EXTENSIONS: [&str; 42] = [
    "rs", "toml", "json", "yaml", "yml", "md", "txt", "png", "jpg", "jpeg", "gif", "webp", "svg",
    "ico", "bmp", "mp3", "mp4", "wav", "ogg", "flac", "zip", "tar", "gz", "7z", "exe", "dll", "so",
    "dylib", "log", "cfg", "ini", "env", "lock", "css", "html", "htm", "js", "ts", "py", "sh",
    "pdf", "csv",
];

const COMMON_DOMAIN_TLDS: [&str; 14] = [
    "com", "org", "net", "io", "dev", "cn", "edu", "gov", "app", "gg", "ai", "co", "me", "uk",
];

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

    has_underscore || KNOWN_I18N_PREFIXES.contains(&first_seg)
}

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
