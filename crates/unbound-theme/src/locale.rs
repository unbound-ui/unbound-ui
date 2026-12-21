//! 引擎级标准语言区域预设与全局激活语种 re-export。
//!
//! 单一真相源已迁至 [`unbound_i18n`] 叶子 crate；本模块仅作路径转发，
//! 保持 `unbound_theme::locale::*` 与 `unbound_theme::{AUTO_LOCALE_TAG, Locale, global_locale, set_global_locale}`
//! 对外导出路径兼容。

pub use unbound_i18n::{AUTO_LOCALE_TAG, Locale, global_locale, set_global_locale};
