//! 编译期校验 7 语种设置 Schema 词典并生成 `OUT_DIR/schema_i18n_generated.rs`。

use unbound_i18n_codegen::{CatalogConfig, DEFAULT_BUILTIN_LOCALES};

fn main() {
    CatalogConfig::new("SchemaI18n", "locales")
        .out_file("schema_i18n_generated.rs")
        .base_locale("en-US")
        .required_locales(DEFAULT_BUILTIN_LOCALES)
        .emit_localized_text(true)
        .generate();
}
