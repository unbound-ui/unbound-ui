//! 编译期从 `locales/<bcp47>.toml` 校验并生成 `SettingsStrings`。

use unbound_i18n_codegen::CatalogConfig;

fn main() {
    CatalogConfig::new("SettingsStrings", "locales").generate_to_out_dir("i18n_generated.rs");
}
