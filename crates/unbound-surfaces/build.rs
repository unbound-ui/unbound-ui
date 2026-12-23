//! 编译期校验 7 语种内置界面词典并生成静态文案表与 `LocalizedText` 构造器。

use unbound_i18n_codegen::{CatalogConfig, DEFAULT_BUILTIN_LOCALES, LocaleType};

fn main() {
    // 静态 Copy + const fn 文案表（供 4 个子模块运行时零分配读取）。
    CatalogConfig::new("SurfaceStrings", "locales")
        .out_file("surfaces_i18n_generated.rs")
        .base_locale("en-US")
        .required_locales(DEFAULT_BUILTIN_LOCALES)
        .locale_type(LocaleType::Builtin)
        .generate();

    // LocalizedText 构造集合（供 BuiltinSurfaceDescriptor 等纯数据元数据直接使用）。
    CatalogConfig::new("SurfaceLocalizedText", "locales")
        .out_file("surfaces_localized_text_generated.rs")
        .base_locale("en-US")
        .required_locales(DEFAULT_BUILTIN_LOCALES)
        .locale_type(LocaleType::Builtin)
        .emit_localized_text(true)
        .generate();
}
