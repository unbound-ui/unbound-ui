use std::path::PathBuf;

pub const DEFAULT_BUILTIN_LOCALES: [&str; 7] = [
    "en-US", "zh-CN", "zh-TW", "ja-JP", "ko-KR", "de-DE", "fr-FR",
];

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum LocaleType {
    #[default]
    Builtin,
    Tag,
}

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

    #[must_use]
    pub fn out_file(mut self, out_file: impl Into<PathBuf>) -> Self {
        self.out_file = out_file.into();
        self
    }

    #[must_use]
    pub fn base_locale(mut self, base_locale: impl Into<String>) -> Self {
        self.base_locale = base_locale.into();
        self
    }

    #[must_use]
    pub fn required_locales<I, S>(mut self, locales: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.required_locales = locales.into_iter().map(|s| s.as_ref().to_owned()).collect();
        self
    }

    #[must_use]
    pub fn locale_type(mut self, locale_type: LocaleType) -> Self {
        self.locale_type = locale_type;
        self
    }

    #[must_use]
    pub fn emit_locale_type(self, locale_type: LocaleType) -> Self {
        self.locale_type(locale_type)
    }

    #[must_use]
    pub fn cow_override(mut self, enabled: bool) -> Self {
        self.cow_override = enabled;
        self
    }

    #[must_use]
    pub fn emit_localized_text(mut self, enabled: bool) -> Self {
        self.emit_localized_text = enabled;
        self
    }

    #[must_use]
    pub fn crate_path(mut self, crate_path: impl Into<String>) -> Self {
        self.crate_path = crate_path.into();
        self
    }

    #[must_use]
    pub fn allow_nested_tables(mut self, enabled: bool) -> Self {
        self.allow_nested_tables = enabled;
        self
    }

    #[must_use]
    pub fn reject_raw_key_values(mut self, enabled: bool) -> Self {
        self.reject_raw_key_values = enabled;
        self
    }
}
