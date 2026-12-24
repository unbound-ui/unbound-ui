//! 零 UI、零平台依赖的核心国际化叶子 crate。
//!
//! 承载框架级单一真相源：
//! - [`Locale`]、[`AUTO_LOCALE_TAG`]、[`global_locale`]、[`set_global_locale`]；
//! - [`normalize_bcp47_tag`] / [`normalize_bcp47_tag_into`]：BCP-47 标签规范化（剥离 `.`/`@` 后缀、过滤 `C`/`POSIX`）；
//! - [`LayoutDirection`] 与 [`is_rtl_tag`]：书写与布局方向判定；
//! - [`LocalizedText`]：纯数据多语种文本值类型（生产环境禁止隐式单语转换）；
//! - [`format_number`] / [`format_number_into`]：纯规则区域数字格式化；
//! - [`I18nCatalog`]、[`MissingKeyPolicy`]、[`StrictMissingKeyGuard`]、[`looks_like_raw_i18n_key`]：缺失键守卫与原始点分键泄漏检测。

mod direction;
mod format;
mod guard;
mod locale;
mod localized_text;
mod tag;

pub use direction::{LayoutDirection, is_rtl_tag};
pub use format::{format_number, format_number_into};
pub use guard::{
    I18nCatalog, MISSING_KEY_PLACEHOLDER, MissingKeyError, MissingKeyPolicy, StrictMissingKeyGuard,
    contains_raw_i18n_key_token, handle_missing_key, looks_like_raw_i18n_key, missing_key_count,
    missing_key_policy, reset_missing_key_count, set_missing_key_policy,
};
pub use locale::{AUTO_LOCALE_TAG, Locale, global_locale, set_global_locale};
pub use localized_text::LocalizedText;
pub use tag::{normalize_bcp47_tag, normalize_bcp47_tag_into};
