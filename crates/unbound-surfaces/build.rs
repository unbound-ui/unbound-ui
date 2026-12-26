use unbound_i18n_codegen::{CatalogConfig, DEFAULT_BUILTIN_LOCALES, LocaleType};

fn main() {
    CatalogConfig::new("SurfaceStrings", "locales")
        .out_file("surfaces_i18n_generated.rs")
        .base_locale("en-US")
        .required_locales(DEFAULT_BUILTIN_LOCALES)
        .locale_type(LocaleType::Builtin)
        .generate();

    CatalogConfig::new("SurfaceLocalizedText", "locales")
        .out_file("surfaces_localized_text_generated.rs")
        .base_locale("en-US")
        .required_locales(DEFAULT_BUILTIN_LOCALES)
        .locale_type(LocaleType::Builtin)
        .emit_localized_text(true)
        .generate();
}
