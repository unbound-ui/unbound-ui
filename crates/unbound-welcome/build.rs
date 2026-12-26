use unbound_i18n_codegen::{CatalogConfig, DEFAULT_BUILTIN_LOCALES, LocaleType};

fn main() {
    CatalogConfig::new("WelcomeStrings", "locales")
        .out_file("welcome_i18n_generated.rs")
        .base_locale("en-US")
        .required_locales(DEFAULT_BUILTIN_LOCALES)
        .locale_type(LocaleType::Builtin)
        .cow_override(true)
        .generate();
}
