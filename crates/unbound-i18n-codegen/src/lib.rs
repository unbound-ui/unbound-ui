//! lang-allow: i18n-codegen 单元测试样例包含多语种 TOML 词条
//! 纯 `build-dependencies` 的 TOML 词典编译期校验与 Rust 代码生成器。
//!
//! 实现 8 条 error 级硬拦截规则：
//! 1. 缺失必选语种文件（或分片目录）；
//! 2. 重复 key（含单文件内、跨分片重复及生成方法名碰撞）；
//! 3. 相对基准语种缺 key；
//! 4. 多余/僵尸 key；
//! 5. 空值或纯空白值；
//! 6. `{name}` 占位符集合跨语种严格一致（支持 `{{`/`}}` 字面量花括号转义）；
//! 7. 复数表 `.zero`/`.one`/`.other` 契约（`.other` 必选；基准内与跨语种占位符对齐；
//!    基准未定义 `.zero` 时允许其他语种 `.zero` 省略 `{count}`）；
//! 8. 禁止译文值裸露原始点分键名（如 `toast.clipboard.copy_badge`）。

mod codegen;
mod config;
mod parser;
mod validator;

use std::fmt;
use std::fs;
use std::path::PathBuf;

pub use config::{CatalogConfig, DEFAULT_BUILTIN_LOCALES, LocaleType};

/// 词典校验或代码生成错误集合。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodegenError {
    pub errors: Vec<String>,
}

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "[unbound-i18n-codegen ERROR]")?;
        for err in &self.errors {
            writeln!(f, "{err}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CodegenError {}

impl CatalogConfig {
    /// 纯函数校验与代码生成入口，返回 `(generated_rust_source, loaded_toml_files)`。
    pub fn generate_code(&self) -> Result<(String, Vec<PathBuf>), CodegenError> {
        let mut errors = Vec::new();
        if let Err(msg) = parser::validate_struct_name(&self.struct_name) {
            errors.push(msg);
        }
        if let Err(msg) = parser::validate_crate_path(&self.crate_path) {
            errors.push(msg);
        }
        if let Err(msg) = parser::validate_locale_tag(&self.base_locale) {
            errors.push(msg);
        }
        if !errors.is_empty() {
            return Err(CodegenError { errors });
        }

        let mut loaded = Vec::new();
        let mut files = Vec::new();
        let mut seen_tags = std::collections::BTreeSet::new();

        for tag in &self.required_locales {
            if let Err(msg) = parser::validate_locale_tag(tag) {
                errors.push(msg);
                continue;
            }
            let norm = parser::normalize_tag(tag);
            if !seen_tags.insert(norm) {
                errors.push(format!(
                    "[config_error] duplicate locale tag '{tag}' in required_locales"
                ));
                continue;
            }
            if let Some(loc) = parser::load_locale(
                &self.locales_dir,
                tag,
                self.allow_nested_tables,
                &mut errors,
            ) {
                files.extend(loc.files.iter().cloned());
                loaded.push(loc);
            }
        }

        let base_norm = parser::normalize_tag(&self.base_locale);
        if !loaded.iter().any(|l| l.tag == self.base_locale) && !seen_tags.contains(&base_norm) {
            if let Some(base_loc) = parser::load_locale(
                &self.locales_dir,
                &self.base_locale,
                self.allow_nested_tables,
                &mut errors,
            ) {
                files.extend(base_loc.files.iter().cloned());
                loaded.push(base_loc);
            }
        }

        validator::validate_locales(
            &self.base_locale,
            &loaded,
            validator::ValidationOptions {
                cow_override: self.cow_override,
                emit_localized_text: self.emit_localized_text,
                reject_raw_key_values: self.reject_raw_key_values,
            },
            &mut errors,
        );

        if !errors.is_empty() {
            return Err(CodegenError { errors });
        }

        match codegen::generate_rust(self, &loaded) {
            Ok(source) => Ok((source, files)),
            Err(msg) => Err(CodegenError { errors: vec![msg] }),
        }
    }

    /// 仅执行编译期词典校验并返回已加载的 TOML 文件列表（不生成 Rust 源码）。
    pub fn validate_only(&self) -> Result<Vec<PathBuf>, CodegenError> {
        self.generate_code().map(|(_, files)| files)
    }

    /// 在 `build.rs` 中生成代码至 `OUT_DIR/<out_file>` 并发射精确的文件级 `cargo:rerun-if-changed`。
    ///
    /// 若校验失败，向 stderr 输出完整 `[unbound-i18n-codegen ERROR]` 详情并立即退出进程（状态码 1）。
    pub fn generate_to_out_dir(&self, out_file: impl Into<PathBuf>) {
        let out_file = out_file.into();
        if let Err(msg) = parser::validate_out_file(&out_file) {
            eprintln!("[unbound-i18n-codegen ERROR]\n{msg}");
            std::process::exit(1);
        }
        let out_dir = match std::env::var_os("OUT_DIR") {
            Some(dir) => PathBuf::from(dir),
            None => {
                eprintln!("[unbound-i18n-codegen ERROR]\nOUT_DIR environment variable is not set");
                std::process::exit(1);
            }
        };

        let (source, files) = match self.generate_code() {
            Ok(res) => res,
            Err(err) => {
                eprintln!("{err}");
                std::process::exit(1);
            }
        };

        for file in &files {
            println!("cargo:rerun-if-changed={}", file.display());
        }
        // 也监听语种目录与分片目录，确保新增分片文件时能触发重跑。
        println!("cargo:rerun-if-changed={}", self.locales_dir.display());

        let dest = out_dir.join(&out_file);
        if let Some(parent) = dest.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                eprintln!(
                    "[unbound-i18n-codegen ERROR]\nfailed to create output directory '{}': {err}",
                    parent.display()
                );
                std::process::exit(1);
            }
        }
        if let Err(err) = fs::write(&dest, source) {
            eprintln!(
                "[unbound-i18n-codegen ERROR]\nfailed to write generated file '{}': {err}",
                dest.display()
            );
            std::process::exit(1);
        }
    }

    /// 使用当前配置的 [`Self::out_file`] 调用 [`Self::generate_to_out_dir`]。
    pub fn generate(&self) {
        self.generate_to_out_dir(self.out_file.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "unbound_i18n_codegen_test_{prefix}_{}_{id}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn write(&self, rel: &str, content: &str) {
            let path = self.0.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create parent");
            }
            fs::write(&path, content).expect("write file");
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn generates_static_code_with_escapes_placeholders_and_plural_zero_exemption() {
        let dir = TempDir::new("ok_static");
        dir.write(
            "en-US.toml",
            r#"
save = "Save"
hint = "Use {{url}} and {{host}}"
greeting = "Hello, {name} ({count})"

[item_count]
one = "{count} item"
other = "{count} items"
"#,
        );
        dir.write(
            "zh-CN.toml",
            r#"
save = "保存"
hint = "使用 {{url}} 与 {{host}}"
greeting = "你好，{name}（{count}）"

[item_count]
zero = "没有项目"
other = "{count} 个项目"
"#,
        );
        dir.write(
            "de-DE.toml",
            r#"
save = "Speichern"
hint = "Nutze {{url}} und {{host}}"
greeting = "Hallo, {name} ({count})"

[item_count]
zero = "Keine Elemente"
one = "{count} Element"
other = "{count} Elemente"
"#,
        );

        let (code, files) = CatalogConfig::new("DemoStrings", &dir.0)
            .required_locales(["en-US", "zh-CN", "de-DE"])
            .generate_code()
            .expect("should pass all 7 rules");

        assert_eq!(files.len(), 3);
        assert!(code.contains("pub const fn for_locale("));
        assert!(code.contains("::unbound_i18n::Locale::EnUs"));
        assert!(code.contains("::unbound_i18n::Locale::ZhCn"));
        assert!(code.contains("::unbound_i18n::Locale::DeDe"));
        // 转义字面量还原为单花括号 `{url}`。
        assert!(code.contains("\"Use {url} and {host}\""));
        // 强类型 fmt 方法。
        assert!(code.contains("pub fn fmt_greeting(&self, count: impl ::std::fmt::Display, name: impl ::std::fmt::Display) -> String"));
        assert!(code.contains("pub fn fmt_item_count(&self, count: usize) -> String"));
    }

    #[test]
    fn rule_1_missing_locale_rejected() {
        let dir = TempDir::new("rule1");
        dir.write("en-US.toml", "ok = \"OK\"\n");
        let err = CatalogConfig::new("S", &dir.0)
            .required_locales(["en-US", "zh-CN"])
            .generate_code()
            .expect_err("missing zh-CN must fail");
        assert!(err.to_string().contains("[rule 1: missing_locale]"));
    }

    #[test]
    fn rule_2_duplicate_key_within_and_across_shards_rejected() {
        let dir = TempDir::new("rule2_single");
        dir.write("en-US.toml", "ok = \"OK\"\nok = \"Again\"\n");
        let err = CatalogConfig::new("S", &dir.0)
            .required_locales(["en-US"])
            .generate_code()
            .expect_err("duplicate key must fail");
        assert!(err.to_string().contains("[rule 2: duplicate_key]"));

        let shard = TempDir::new("rule2_shard");
        shard.write("en-US/a.toml", "ok = \"OK\"\n");
        shard.write("en-US/b.toml", "ok = \"Dup\"\n");
        let err = CatalogConfig::new("S", &shard.0)
            .required_locales(["en-US"])
            .generate_code()
            .expect_err("duplicate key across shards must fail");
        assert!(err.to_string().contains("[rule 2: duplicate_key]"));
    }

    #[test]
    fn rule_3_and_4_missing_and_extra_keys_rejected() {
        let dir = TempDir::new("rule34");
        dir.write("en-US.toml", "ok = \"OK\"\ncancel = \"Cancel\"\n");
        dir.write("zh-CN.toml", "ok = \"确定\"\nextra = \"多余\"\n");
        let err = CatalogConfig::new("S", &dir.0)
            .required_locales(["en-US", "zh-CN"])
            .generate_code()
            .expect_err("missing/extra key must fail");
        let msg = err.to_string();
        assert!(msg.contains("[rule 3: missing_key]"));
        assert!(msg.contains("[rule 4: extra_key]"));
    }

    #[test]
    fn rule_5_empty_or_whitespace_value_rejected() {
        let dir = TempDir::new("rule5");
        dir.write("en-US.toml", "ok = \"OK\"\n");
        dir.write("zh-CN.toml", "ok = \"   \"\n");
        let err = CatalogConfig::new("S", &dir.0)
            .required_locales(["en-US", "zh-CN"])
            .generate_code()
            .expect_err("blank value must fail");
        assert!(err.to_string().contains("[rule 5: empty_value]"));
    }

    #[test]
    fn rule_6_placeholder_mismatch_and_unclosed_brace_rejected() {
        let dir = TempDir::new("rule6_mismatch");
        dir.write("en-US.toml", "msg = \"Hello {name} {count}\"\n");
        dir.write("zh-CN.toml", "msg = \"你好 {name} {cnt}\"\n");
        let err = CatalogConfig::new("S", &dir.0)
            .required_locales(["en-US", "zh-CN"])
            .generate_code()
            .expect_err("placeholder mismatch must fail");
        assert!(err.to_string().contains("[rule 6: placeholder_mismatch]"));

        let bad = TempDir::new("rule6_brace");
        bad.write("en-US.toml", "msg = \"Oops {unclosed\"\n");
        let err = CatalogConfig::new("S", &bad.0)
            .required_locales(["en-US"])
            .generate_code()
            .expect_err("unclosed brace must fail");
        assert!(err.to_string().contains("[rule 6: invalid_placeholder]"));
    }

    #[test]
    fn rule_7_plural_missing_other_unknown_subkey_and_mismatch_rejected() {
        let dir = TempDir::new("rule7");
        dir.write(
            "en-US.toml",
            r#"
[files]
one = "{count} file"
other = "{count} files"
"#,
        );
        dir.write(
            "zh-CN.toml",
            r#"
[files]
many = "{count} 个文件"
"#,
        );
        let err = CatalogConfig::new("S", &dir.0)
            .required_locales(["en-US", "zh-CN"])
            .generate_code()
            .expect_err("plural errors must fail");
        let msg = err.to_string();
        assert!(msg.contains("[rule 7: plural_unknown_subkey]"));
        assert!(msg.contains("[rule 7: plural_missing_other]"));
    }

    #[test]
    fn cow_override_localized_text_and_tag_locale_modes_emit_expected_apis() {
        let dir = TempDir::new("modes");
        dir.write("en-US.toml", "title = \"Welcome {user}\"\nok = \"OK\"\n");
        dir.write("zh-CN.toml", "title = \"欢迎 {user}\"\nok = \"确定\"\n");
        dir.write(
            "es-ES.toml",
            "title = \"Bienvenido {user}\"\nok = \"Aceptar\"\n",
        );

        let (cow_code, _) = CatalogConfig::new("WelcomeStrings", &dir.0)
            .required_locales(["en-US", "zh-CN", "es-ES"])
            .locale_type(LocaleType::Tag)
            .cow_override(true)
            .generate_code()
            .expect("cow + tag mode");
        assert!(cow_code.contains("pub title: ::std::borrow::Cow<'static, str>,"));
        assert!(cow_code.contains("pub fn for_tag(tag: &str) -> Self"));
        assert!(
            cow_code.contains("pub fn fmt_title(&self, user: impl ::std::fmt::Display) -> String")
        );

        let (lt_code, _) = CatalogConfig::new("SchemaText", &dir.0)
            .required_locales(["en-US", "zh-CN"])
            .emit_localized_text(true)
            .generate_code()
            .expect("localized_text mode");
        assert!(lt_code.contains("pub fn ok() -> ::unbound_i18n::LocalizedText"));
        assert!(lt_code.contains(".with_translation(\"zh-CN\", \"确定\")"));
    }

    #[test]
    fn rejects_path_traversal_in_locale_tags_and_out_file() {
        let dir = TempDir::new("path_traversal");
        dir.write("en-US.toml", "ok = \"OK\"\n");

        for bad_tag in [
            "../secret",
            "..\\secret",
            "/etc/passwd",
            "en/US",
            "en..US",
            "",
        ] {
            let err = CatalogConfig::new("S", &dir.0)
                .required_locales([bad_tag])
                .generate_code()
                .expect_err("path traversal tag must fail");
            assert!(
                err.to_string().contains("[config_error]"),
                "expected config_error for {bad_tag:?}, got {err}"
            );
        }

        for bad_out in [
            "",
            "../escape.rs",
            "sub/../../escape.rs",
            "/abs/path.rs",
            ".",
        ] {
            assert!(
                parser::validate_out_file(std::path::Path::new(bad_out)).is_err(),
                "out_file {bad_out:?} must be rejected"
            );
        }
        assert!(parser::validate_out_file(std::path::Path::new("i18n_generated.rs")).is_ok());
        assert!(parser::validate_out_file(std::path::Path::new("sub/i18n_generated.rs")).is_ok());
    }

    #[test]
    fn rejects_code_injection_in_struct_name_and_crate_path() {
        let dir = TempDir::new("code_injection");
        dir.write("en-US.toml", "ok = \"OK\"\n");

        for bad_name in ["", "Foo {}", "123Bad", "fn", "Self", "_"] {
            let err = CatalogConfig::new(bad_name, &dir.0)
                .required_locales(["en-US"])
                .generate_code()
                .expect_err("malicious struct_name must fail");
            assert!(err.to_string().contains("[config_error]"));
        }

        for bad_path in ["", "::", "::foo; fn evil(){}", "foo::123", "foo::fn"] {
            let err = CatalogConfig::new("SafeStrings", &dir.0)
                .crate_path(bad_path)
                .required_locales(["en-US"])
                .generate_code()
                .expect_err("malicious crate_path must fail");
            assert!(err.to_string().contains("[config_error]"));
        }
    }

    #[test]
    fn rejects_empty_overlong_keyword_colliding_keys_and_reserved_placeholders() {
        let dir = TempDir::new("bad_keys");
        let overlong = "a".repeat(parser::MAX_KEY_LEN + 1);
        dir.write(
            "en-US.toml",
            &format!(
                "\"\" = \"empty\"\n\"{overlong}\" = \"long\"\ntype = \"kw\"\n__locale_idx = \"reserved\"\n\"a-b\" = \"dash\"\n\"a_b\" = \"under\"\n"
            ),
        );
        let err = CatalogConfig::new("SafeStrings", &dir.0)
            .required_locales(["en-US"])
            .generate_code()
            .expect_err("invalid keys must fail");
        let msg = err.to_string();
        assert!(msg.contains("[invalid_key]"));
        assert!(msg.contains("collide on Rust identifier 'a_b'"));

        let ph_dir = TempDir::new("bad_placeholders");
        ph_dir.write(
            "en-US.toml",
            "a = \"hello {type}\"\nb = \"hello {__out}\"\n",
        );
        let err = CatalogConfig::new("SafeStrings", &ph_dir.0)
            .required_locales(["en-US"])
            .generate_code()
            .expect_err("reserved placeholders must fail");
        assert!(err.to_string().contains("[rule 6: invalid_placeholder]"));
    }

    #[test]
    fn rejects_duplicate_required_locales_and_cow_plural_field_collision() {
        let dir = TempDir::new("dup_locale");
        dir.write("en-US.toml", "ok = \"OK\"\n");
        let err = CatalogConfig::new("SafeStrings", &dir.0)
            .required_locales(["en-US", "en_us"])
            .generate_code()
            .expect_err("duplicate normalized locale must fail");
        assert!(err.to_string().contains("duplicate locale tag"));

        let cow_dir = TempDir::new("cow_plural_collision");
        cow_dir.write(
            "en-US.toml",
            "item_other = \"plain\"\n[item]\nother = \"{count} items\"\n",
        );
        let err = CatalogConfig::new("SafeStrings", &cow_dir.0)
            .required_locales(["en-US"])
            .cow_override(true)
            .generate_code()
            .expect_err("cow plural field collision must fail");
        let msg = err.to_string();
        assert!(msg.contains("duplicate_key") && msg.contains("item_other"));
    }

    #[test]
    fn nested_tables_flatten_to_typed_fields_and_i18n_catalog_impl() {
        let dir = TempDir::new("nested_tables");
        dir.write(
            "en-US.toml",
            r#"
[toast.clipboard]
copy_badge = "Copied"
copy_detail = "Copied {count} chars"

[toast.clipboard.items]
one = "{count} item"
other = "{count} items"
"#,
        );
        dir.write(
            "zh-CN.toml",
            r#"
[toast.clipboard]
copy_badge = "已复制"
copy_detail = "已复制 {count} 个字符"

[toast.clipboard.items]
other = "{count} 项"
"#,
        );

        let (code, files) = CatalogConfig::new("DuntingStrings", &dir.0)
            .required_locales(["en-US", "zh-CN"])
            .allow_nested_tables(true)
            .generate_code()
            .expect("nested tables with plural leaf must succeed");
        assert_eq!(files.len(), 2);
        assert!(code.contains("pub toast_clipboard_copy_badge: &'static str,"));
        assert!(code.contains(
            "pub fn fmt_toast_clipboard_copy_detail(&self, count: impl ::std::fmt::Display) -> String"
        ));
        assert!(code.contains("pub fn fmt_toast_clipboard_items(&self, count: usize) -> String"));
        assert!(
            code.contains(
                "\"toast.clipboard.copy_badge\" => Some(self.toast_clipboard_copy_badge)"
            )
        );
        assert!(code.contains("impl ::unbound_i18n::I18nCatalog for DuntingStrings"));
        assert!(code.contains("\"toast.clipboard.copy_badge\""));
    }

    #[test]
    fn rule_8_rejects_raw_dot_key_leak_in_translation_values() {
        let dir = TempDir::new("rule8_raw_key");
        dir.write(
            "en-US.toml",
            r#"
"toast.clipboard.copy_badge" = "Copied"
"toast.clipboard.copy_detail" = "toast.clipboard.copy_badge · toast.clipboard.copy_detail"
"#,
        );
        dir.write(
            "zh-CN.toml",
            r#"
"toast.clipboard.copy_badge" = "toast.clipboard.copy_badge"
"toast.clipboard.copy_detail" = "已复制详情"
"#,
        );

        let err = CatalogConfig::new("ToastStrings", &dir.0)
            .required_locales(["en-US", "zh-CN"])
            .generate_code()
            .expect_err("raw dot-key leak must fail rule 8");
        let msg = err.to_string();
        assert!(msg.contains("[rule 8: raw_key_leak]"));
        assert!(msg.contains("toast.clipboard.copy_badge"));

        // 显式关闭后允许放行（保持向后兼容与特例逃生舱）。
        let files = CatalogConfig::new("ToastStrings", &dir.0)
            .required_locales(["en-US", "zh-CN"])
            .reject_raw_key_values(false)
            .validate_only()
            .expect("opt-out must allow raw dot-key values");
        assert_eq!(files.len(), 2);
    }

    #[test]
    fn rejects_fmt_method_collision_reserved_idents_and_base_plural_drift() {
        let dir = TempDir::new("collisions_and_base_plural");
        dir.write(
            "en-US.toml",
            r#"
greeting = "Hello {name}"
fmt_greeting = "Format greeting"
lookup_plain = "Reserved"

[files]
one = "{count} {foo}"
other = "{count} {bar}"
"#,
        );

        let err = CatalogConfig::new("SafeStrings", &dir.0)
            .required_locales(["en-US"])
            .generate_code()
            .expect_err("collisions and base plural drift must fail");
        let msg = err.to_string();
        assert!(msg.contains("generated method 'fmt_greeting'"));
        assert!(msg.contains("reserved Rust identifier 'lookup_plain'"));
        assert!(msg.contains("[rule 7: plural_placeholder_mismatch]"));
    }

    #[test]
    fn localized_text_mode_skips_placeholder_templates_instead_of_dropping_placeholders() {
        let dir = TempDir::new("lt_skip_ph");
        dir.write("en-US.toml", "ok = \"OK\"\ngreet = \"Hi {name}\"\n");
        dir.write("zh-CN.toml", "ok = \"确定\"\ngreet = \"你好 {name}\"\n");
        let (code, _) = CatalogConfig::new("SchemaText", &dir.0)
            .required_locales(["en-US", "zh-CN"])
            .emit_localized_text(true)
            .generate_code()
            .expect("localized text mode must succeed");
        assert!(code.contains("pub fn ok() -> ::unbound_i18n::LocalizedText"));
        assert!(!code.contains("pub fn greet()"));
    }
}
