//! 词典 TOML 加载、分片合并与占位符/转义解析。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// 模板片段（区分转义后的字面量文本与 `{name}` 占位符）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TemplatePart {
    Literal(String),
    Placeholder(String),
}

/// 已解析的单条模板文本。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedTemplate {
    pub(crate) raw: String,
    pub(crate) parts: Vec<TemplatePart>,
    pub(crate) placeholders: BTreeSet<String>,
}

/// 词典中的单个条目（普通文本或 CLDR 最小复数表）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CatalogEntry {
    Plain(ParsedTemplate),
    Plural(BTreeMap<String, ParsedTemplate>),
}

/// 单个语种加载结果。
#[derive(Clone, Debug)]
pub(crate) struct LoadedLocale {
    pub(crate) tag: String,
    pub(crate) entries: BTreeMap<String, CatalogEntry>,
    pub(crate) files: Vec<PathBuf>,
}

/// 语种标签最大字节长度。
pub(crate) const MAX_LOCALE_TAG_LEN: usize = 64;
/// 词条键名最大字节长度。
pub(crate) const MAX_KEY_LEN: usize = 128;
/// 占位符名称最大字节长度。
pub(crate) const MAX_PLACEHOLDER_LEN: usize = 64;
/// 结构体名称最大字节长度。
pub(crate) const MAX_STRUCT_NAME_LEN: usize = 128;
/// `crate_path` 最大字节长度。
pub(crate) const MAX_CRATE_PATH_LEN: usize = 256;
/// 单个词典 TOML 文件最大字节数（16 MiB，防止恶意超大文件触发 OOM）。
const MAX_TOML_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// 嵌套 TOML 命名空间表最大允许深度（防止恶意深度嵌套）。
const MAX_NESTED_TABLE_DEPTH: usize = 8;
/// CLDR 复数表候选子键集合（用于在嵌套表模式下区分复数叶子表与普通命名空间表）。
const CLDR_PLURAL_CANDIDATE_KEYS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

/// 规范化 BCP-47 语种标签为小写连字符形式，剥离 `.UTF-8`/`@euro` 并过滤 `C`/`POSIX`。
pub(crate) fn normalize_tag(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let base = trimmed.split(['.', '@']).next().unwrap_or(trimmed).trim();
    if base.is_empty() || base.eq_ignore_ascii_case("c") || base.eq_ignore_ascii_case("posix") {
        return String::new();
    }
    let mut out = String::with_capacity(base.len());
    for part in base.split(['-', '_']).filter(|s| !s.is_empty()) {
        if !out.is_empty() {
            out.push('-');
        }
        for ch in part.chars() {
            out.push(ch.to_ascii_lowercase());
        }
    }
    out
}

/// 判断给定标识符是否为 Rust 严格/保留关键字。
pub(crate) fn is_rust_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "as" | "async"
            | "await"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "gen"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "abstract"
            | "become"
            | "box"
            | "do"
            | "final"
            | "macro"
            | "override"
            | "priv"
            | "try"
            | "typeof"
            | "unsized"
            | "virtual"
            | "yield"
    )
}

/// 校验普通 Rust 标识符是否合法（`[A-Za-z_][A-Za-z0-9_]*`、非纯下划线、非关键字）。
pub(crate) fn is_valid_rust_ident(name: &str) -> bool {
    if name.is_empty() || name == "_" || is_rust_keyword(name) {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 校验配置中的目标结构体名称，防止代码注入。
pub(crate) fn validate_struct_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err(String::from("[config_error] struct_name must not be empty"));
    }
    if name.len() > MAX_STRUCT_NAME_LEN {
        return Err(format!(
            "[config_error] struct_name length {} exceeds maximum {MAX_STRUCT_NAME_LEN}",
            name.len()
        ));
    }
    if !is_valid_rust_ident(name) {
        return Err(format!(
            "[config_error] struct_name '{name}' is not a valid Rust identifier"
        ));
    }
    Ok(())
}

/// 校验配置中的 `crate_path`（允许可选前导 `::` 与合法路径段），防止代码注入。
pub(crate) fn validate_crate_path(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err(String::from("[config_error] crate_path must not be empty"));
    }
    if path.len() > MAX_CRATE_PATH_LEN {
        return Err(format!(
            "[config_error] crate_path length {} exceeds maximum {MAX_CRATE_PATH_LEN}",
            path.len()
        ));
    }
    let body = path.strip_prefix("::").unwrap_or(path);
    if body.is_empty() {
        return Err(format!(
            "[config_error] crate_path '{path}' has no path segments"
        ));
    }
    for seg in body.split("::") {
        let valid_seg = matches!(seg, "crate" | "super" | "self") || is_valid_rust_ident(seg);
        if !valid_seg {
            return Err(format!(
                "[config_error] crate_path '{path}' contains invalid segment '{seg}'"
            ));
        }
    }
    Ok(())
}

/// 校验语种标签合法性，阻断路径穿越（`..`、`/`、`\`、控制字符）与非法标签。
pub(crate) fn validate_locale_tag(tag: &str) -> Result<(), String> {
    if tag.is_empty() {
        return Err(String::from("[config_error] locale tag must not be empty"));
    }
    if tag.len() > MAX_LOCALE_TAG_LEN {
        return Err(format!(
            "[config_error] locale tag '{tag}' exceeds maximum length {MAX_LOCALE_TAG_LEN}"
        ));
    }
    if tag.contains("..")
        || tag.contains('/')
        || tag.contains('\\')
        || tag.starts_with('-')
        || tag.ends_with('-')
        || tag.starts_with('_')
        || tag.ends_with('_')
        || !tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!(
            "[config_error] invalid locale tag '{tag}': only ASCII alphanumeric, '-' and '_' are allowed"
        ));
    }
    if normalize_tag(tag).is_empty() {
        return Err(format!(
            "[config_error] locale tag '{tag}' normalizes to empty"
        ));
    }
    Ok(())
}

/// 校验输出文件路径必须位于 `OUT_DIR` 内的相对路径，阻断路径穿越。
pub(crate) fn validate_out_file(out_file: &Path) -> Result<(), String> {
    use std::path::Component;

    if out_file.as_os_str().is_empty() {
        return Err(String::from("[config_error] out_file must not be empty"));
    }
    if out_file.is_absolute() {
        return Err(format!(
            "[config_error] out_file '{}' must be relative to OUT_DIR",
            out_file.display()
        ));
    }
    let mut has_normal = false;
    for comp in out_file.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.is_empty() || s.chars().any(char::is_control) {
                    return Err(format!(
                        "[config_error] out_file '{}' contains control characters",
                        out_file.display()
                    ));
                }
                has_normal = true;
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "[config_error] out_file '{}' escapes OUT_DIR",
                    out_file.display()
                ));
            }
        }
    }
    if !has_normal {
        return Err(format!(
            "[config_error] out_file '{}' must contain a file name",
            out_file.display()
        ));
    }
    Ok(())
}

/// 校验占位符标识符是否符合 `[a-zA-Z_][a-zA-Z0-9_]*`、非关键字且非保留内部变量名。
fn is_valid_placeholder_name(name: &str) -> bool {
    if name.len() > MAX_PLACEHOLDER_LEN || name == "__out" {
        return false;
    }
    is_valid_rust_ident(name)
}

/// 解析模板中的 `{{`/`}}` 字面量花括号转义与 `{name}` 占位符。
pub(crate) fn parse_template(raw: &str) -> Result<ParsedTemplate, String> {
    let mut parts = Vec::new();
    let mut placeholders = BTreeSet::new();
    let mut lit = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '{' => {
                if chars.peek() == Some(&'{') {
                    // 字面量左花括号转义 `{{` -> `{`。
                    let _ = chars.next();
                    lit.push('{');
                } else {
                    let mut name = String::new();
                    let mut closed = false;
                    for inner in chars.by_ref() {
                        if inner == '}' {
                            closed = true;
                            break;
                        }
                        if inner == '{' {
                            return Err(format!(
                                "unexpected '{{' inside placeholder in template {raw:?}"
                            ));
                        }
                        name.push(inner);
                    }
                    if !closed {
                        return Err(format!("unclosed '{{' in template {raw:?}"));
                    }
                    if name.is_empty() {
                        return Err(format!("empty placeholder '{{}}' in template {raw:?}"));
                    }
                    if !is_valid_placeholder_name(&name) {
                        return Err(format!(
                            "invalid placeholder name '{{{name}}}' in template {raw:?}"
                        ));
                    }
                    if !lit.is_empty() {
                        parts.push(TemplatePart::Literal(std::mem::take(&mut lit)));
                    }
                    placeholders.insert(name.clone());
                    parts.push(TemplatePart::Placeholder(name));
                }
            }
            '}' => {
                if chars.peek() == Some(&'}') {
                    // 字面量右花括号转义 `}}` -> `}`。
                    let _ = chars.next();
                    lit.push('}');
                } else {
                    return Err(format!("unmatched '}}' in template {raw:?}"));
                }
            }
            other => lit.push(other),
        }
    }

    if !lit.is_empty() {
        parts.push(TemplatePart::Literal(lit));
    }

    Ok(ParsedTemplate {
        raw: raw.to_owned(),
        parts,
        placeholders,
    })
}

/// 将无占位符模板的片段拼接为已反转义的纯字面量文本。
pub(crate) fn unescape_literal(template: &ParsedTemplate) -> String {
    let mut out = String::new();
    for part in &template.parts {
        if let TemplatePart::Literal(s) = part {
            out.push_str(s);
        }
    }
    out
}

/// 收集指定语种对应的词典文件路径（单文件 `<tag>.toml` 与可选分片目录 `<tag>/*.toml`）。
fn discover_locale_files(locales_dir: &Path, tag: &str) -> Result<Vec<PathBuf>, String> {
    validate_locale_tag(tag)?;
    let mut files = Vec::new();

    let single = locales_dir.join(format!("{tag}.toml"));
    if single.is_file() {
        files.push(single);
    }

    let shard_dir = locales_dir.join(tag);
    if shard_dir.is_dir() {
        let mut shard_files = Vec::new();
        let read_dir = fs::read_dir(&shard_dir).map_err(|err| {
            format!(
                "[rule 1: missing_locale] failed to read shard directory '{}': {err}",
                shard_dir.display()
            )
        })?;
        for entry in read_dir {
            let entry = entry.map_err(|err| {
                format!(
                    "[rule 1: missing_locale] failed to iterate shard directory '{}': {err}",
                    shard_dir.display()
                )
            })?;
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("toml") {
                shard_files.push(path);
            }
        }
        shard_files.sort();
        files.extend(shard_files);
    }

    Ok(files)
}

/// 判断一个嵌套 TOML 表是否为复数叶子表（非空、所有子键均属 CLDR 复数候选键且值均为字符串）。
fn is_plural_leaf_table(table: &toml::Table) -> bool {
    !table.is_empty()
        && table.iter().all(|(k, v)| {
            CLDR_PLURAL_CANDIDATE_KEYS.contains(&k.as_str()) && matches!(v, toml::Value::String(_))
        })
}

/// 将单张复数叶子表解析并写入 `entries`。
fn insert_plural_table(
    tag: &str,
    full_key: String,
    subtable: toml::Table,
    entries: &mut BTreeMap<String, CatalogEntry>,
    errors: &mut Vec<String>,
) {
    let mut forms = BTreeMap::new();
    for (subkey, subval) in subtable {
        match subval {
            toml::Value::String(raw) => match parse_template(&raw) {
                Ok(tpl) => {
                    forms.insert(subkey, tpl);
                }
                Err(err) => {
                    errors.push(format!(
                        "[rule 6: invalid_placeholder] locale '{tag}' key '{full_key}.{subkey}': {err}"
                    ));
                }
            },
            other => {
                errors.push(format!(
                    "[rule 7: plural_invalid_value] locale '{tag}' key '{full_key}.{subkey}': expected string, found {}",
                    other.type_str()
                ));
            }
        }
    }
    entries.insert(full_key, CatalogEntry::Plural(forms));
}

/// 递归收集 TOML 词条时的不可变上下文。
struct CollectCtx<'a> {
    tag: &'a str,
    file: &'a Path,
    allow_nested_tables: bool,
}

/// 递归加载 TOML 表条目（当 `allow_nested_tables` 为 `true` 时支持点分展平嵌套命名空间表）。
fn collect_table_entries(
    ctx: &CollectCtx<'_>,
    prefix: &str,
    table: toml::Table,
    depth: usize,
    entries: &mut BTreeMap<String, CatalogEntry>,
    errors: &mut Vec<String>,
) {
    if depth > MAX_NESTED_TABLE_DEPTH {
        errors.push(format!(
            "[parse_error] locale '{}' key '{prefix}': nested table depth exceeds maximum {MAX_NESTED_TABLE_DEPTH}",
            ctx.tag
        ));
        return;
    }

    for (key, value) in table {
        let full_key = if prefix.is_empty() {
            key
        } else {
            format!("{prefix}.{key}")
        };

        match value {
            toml::Value::String(raw) => {
                if entries.contains_key(&full_key) {
                    errors.push(format!(
                        "[rule 2: duplicate_key] locale '{}' has duplicate key '{full_key}' across files (found in '{}')",
                        ctx.tag,
                        ctx.file.display()
                    ));
                    continue;
                }
                match parse_template(&raw) {
                    Ok(tpl) => {
                        entries.insert(full_key, CatalogEntry::Plain(tpl));
                    }
                    Err(err) => {
                        errors.push(format!(
                            "[rule 6: invalid_placeholder] locale '{}' key '{full_key}': {err}",
                            ctx.tag
                        ));
                    }
                }
            }
            toml::Value::Table(subtable) => {
                if !ctx.allow_nested_tables || is_plural_leaf_table(&subtable) {
                    if entries.contains_key(&full_key) {
                        errors.push(format!(
                            "[rule 2: duplicate_key] locale '{}' has duplicate key '{full_key}' across files (found in '{}')",
                            ctx.tag,
                            ctx.file.display()
                        ));
                        continue;
                    }
                    insert_plural_table(ctx.tag, full_key, subtable, entries, errors);
                } else if subtable.is_empty() {
                    errors.push(format!(
                        "[rule 5: empty_value] locale '{}' key '{full_key}' is an empty nested table",
                        ctx.tag
                    ));
                } else {
                    collect_table_entries(ctx, &full_key, subtable, depth + 1, entries, errors);
                }
            }
            other => {
                errors.push(format!(
                    "[rule 7: invalid_entry_type] locale '{}' key '{full_key}': expected string or plural table, found {}",
                    ctx.tag,
                    other.type_str()
                ));
            }
        }
    }
}

/// 加载单个语种的全部词典文件，并在解析阶段拦截重复键与占位符语法错误。
pub(crate) fn load_locale(
    locales_dir: &Path,
    tag: &str,
    allow_nested_tables: bool,
    errors: &mut Vec<String>,
) -> Option<LoadedLocale> {
    let files = match discover_locale_files(locales_dir, tag) {
        Ok(f) => f,
        Err(msg) => {
            errors.push(msg);
            return None;
        }
    };

    if files.is_empty() {
        errors.push(format!(
            "[rule 1: missing_locale] locale '{tag}' is missing (expected '{}.toml' or '{}/' under '{}')",
            locales_dir.join(tag).display(),
            locales_dir.join(tag).display(),
            locales_dir.display()
        ));
        return None;
    }

    let mut entries: BTreeMap<String, CatalogEntry> = BTreeMap::new();

    for file in &files {
        match fs::metadata(file) {
            Ok(meta) if meta.len() > MAX_TOML_FILE_BYTES => {
                errors.push(format!(
                    "[parse_error] locale '{tag}' file '{}' size {} exceeds limit {MAX_TOML_FILE_BYTES}",
                    file.display(),
                    meta.len()
                ));
                continue;
            }
            Ok(_) => {}
            Err(err) => {
                errors.push(format!(
                    "[rule 1: missing_locale] failed to stat '{}' for locale '{tag}': {err}",
                    file.display()
                ));
                continue;
            }
        }

        let content = match fs::read_to_string(file) {
            Ok(c) => c,
            Err(err) => {
                errors.push(format!(
                    "[rule 1: missing_locale] failed to read '{}' for locale '{tag}': {err}",
                    file.display()
                ));
                continue;
            }
        };

        // `toml` 0.8 严格拒绝同一文件内的重复键。
        let table: toml::Table = match toml::from_str(&content) {
            Ok(t) => t,
            Err(err) => {
                let msg = err.to_string();
                if msg.contains("duplicate key") {
                    errors.push(format!(
                        "[rule 2: duplicate_key] locale '{tag}' file '{}': {msg}",
                        file.display()
                    ));
                } else {
                    errors.push(format!(
                        "[parse_error] locale '{tag}' file '{}': {msg}",
                        file.display()
                    ));
                }
                continue;
            }
        };

        let ctx = CollectCtx {
            tag,
            file,
            allow_nested_tables,
        };
        collect_table_entries(&ctx, "", table, 0, &mut entries, errors);
    }

    Some(LoadedLocale {
        tag: tag.to_owned(),
        entries,
        files,
    })
}
