//! `CatalogConfig` Builder 配置定义。

use std::path::PathBuf;

/// 内置 7 语种默认 BCP-47 标签集合。
pub const DEFAULT_BUILTIN_LOCALES: [&str; 7] = [
    "en-US", "zh-CN", "zh-TW", "ja-JP", "ko-KR", "de-DE", "fr-FR",
];

/// 生成的语言查找入口类型。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum LocaleType {
    /// 绑定框架内置 [`unbound_i18n::Locale`]，生成 `for_locale(Locale) -> Self`。
    #[default]
    Builtin,
    /// 支持任意扩展 BCP-47 标签（如下游自定义 `es-ES`），生成 `for_tag(&str) -> Self`。
    Tag,
}

/// 词典代码生成配置。
#[derive(Clone, Debug)]
pub struct CatalogConfig {
    pub(crate) struct_name: String,
    pub(crate) locales_dir: PathBuf,
    pub(crate) out_file: PathBuf,
    pub(crate) base_locale: String,
    pub(crate) required_locales: Vec<String>,
    pub(crate) locale_type: LocaleType,
    pub(crate) cow_override: bool,
    pub(crate) emit_localized_text: bool,
    pub(crate) crate_path: String,
    pub(crate) allow_nested_tables: bool,
    pub(crate) reject_raw_key_values: bool,
}

impl CatalogConfig {
    /// 创建默认配置（基准语种 `"en-US"`、7 个内置必选语种、`LocaleType::Builtin`）。
    #[must_use]
    pub fn new(struct_name: impl Into<String>, locales_dir: impl Into<PathBuf>) -> Self {
        Self {
            struct_name: struct_name.into(),
            locales_dir: locales_dir.into(),
            out_file: PathBuf::from("i18n_generated.rs"),
            base_locale: "en-US".to_owned(),
            required_locales: DEFAULT_BUILTIN_LOCALES
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            locale_type: LocaleType::Builtin,
            cow_override: false,
            emit_localized_text: false,
            crate_path: "::unbound_i18n".to_owned(),
            allow_nested_tables: false,
            reject_raw_key_values: true,
        }
    }

    /// 设置输出到 `OUT_DIR` 下的文件名（默认 `"i18n_generated.rs"`）。
    #[must_use]
    pub fn out_file(mut self, out_file: impl Into<PathBuf>) -> Self {
        self.out_file = out_file.into();
        self
    }

    /// 设置基准语种标签（默认 `"en-US"`）。
    #[must_use]
    pub fn base_locale(mut self, base_locale: impl Into<String>) -> Self {
        self.base_locale = base_locale.into();
        self
    }

    /// 设置必选语种标签列表（覆盖默认 7 语种）。
    #[must_use]
    pub fn required_locales<I, S>(mut self, locales: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.required_locales = locales.into_iter().map(|s| s.as_ref().to_owned()).collect();
        self
    }

    /// 设置生成入口的语言类型（[`LocaleType::Builtin`] 或 [`LocaleType::Tag`]）。
    #[must_use]
    pub fn locale_type(mut self, locale_type: LocaleType) -> Self {
        self.locale_type = locale_type;
        self
    }

    /// [`Self::locale_type`] 的别名，与规格文档示例保持一致。
    #[must_use]
    pub fn emit_locale_type(self, locale_type: LocaleType) -> Self {
        self.locale_type(locale_type)
    }

    /// 是否启用 `Cow<'static, str>` 公有字段覆写模式（默认 `false`）。
    #[must_use]
    pub fn cow_override(mut self, enabled: bool) -> Self {
        self.cow_override = enabled;
        self
    }

    /// 是否生成返回 `LocalizedText` 的聚合构造方法（默认 `false`）。
    #[must_use]
    pub fn emit_localized_text(mut self, enabled: bool) -> Self {
        self.emit_localized_text = enabled;
        self
    }

    /// 设置生成代码中引用 `unbound-i18n` crate 的路径（默认 `"::unbound_i18n"`）。
    #[must_use]
    pub fn crate_path(mut self, crate_path: impl Into<String>) -> Self {
        self.crate_path = crate_path.into();
        self
    }

    /// 是否允许嵌套 TOML 命名空间表（默认 `false`）。
    ///
    /// 开启后支持如 `[toast.clipboard]\ncopy_badge = "..."` 的多级分组写法，
    /// 自动展平为点分逻辑键 `toast.clipboard.copy_badge` 并映射为强类型 Rust 字段
    /// `toast_clipboard_copy_badge`，同时继续识别叶子复数表（`zero`/`one`/`other`）。
    #[must_use]
    pub fn allow_nested_tables(mut self, enabled: bool) -> Self {
        self.allow_nested_tables = enabled;
        self
    }

    /// 是否在编译期拦截疑似裸露原始点分键名的译文值（默认 `true`）。
    ///
    /// 例如译文误填为 `"toast.clipboard.copy_badge"` 时直接以 `[rule 8: raw_key_leak]` 拒绝编译。
    #[must_use]
    pub fn reject_raw_key_values(mut self, enabled: bool) -> Self {
        self.reject_raw_key_values = enabled;
        self
    }
}
