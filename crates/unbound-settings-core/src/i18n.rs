//! 统一国际化基础类型重导出。
//!
//! 本模块不再维护独立的 [`LocalizedText`] 定义或 5 语种 `REQUIRED_BUILTIN_LOCALES` 常量，
//! 全部收敛至零 UI / 零平台核心叶子 crate `unbound-i18n`。

pub use unbound_i18n::{Locale, LocalizedText, normalize_bcp47_tag};
