use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TemplatePart {
    Literal(String),
    Placeholder(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedTemplate {
    pub(crate) raw: String,
    pub(crate) parts: Vec<TemplatePart>,
    pub(crate) placeholders: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CatalogEntry {
    Plain(ParsedTemplate),
    Plural(BTreeMap<String, ParsedTemplate>),
}

#[derive(Clone, Debug)]
pub(crate) struct LoadedLocale {
    pub(crate) tag: String,
    pub(crate) entries: BTreeMap<String, CatalogEntry>,
    pub(crate) files: Vec<PathBuf>,
}

pub(crate) const MAX_LOCALE_TAG_LEN: usize = 64;
pub(crate) const MAX_KEY_LEN: usize = 128;
pub(crate) const MAX_PLACEHOLDER_LEN: usize = 64;
pub(crate) const MAX_STRUCT_NAME_LEN: usize = 128;
pub(crate) const MAX_CRATE_PATH_LEN: usize = 256;
const MAX_TOML_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_NESTED_TABLE_DEPTH: usize = 8;
const CLDR_PLURAL_CANDIDATE_KEYS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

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

fn is_valid_placeholder_name(name: &str) -> bool {
    if name.len() > MAX_PLACEHOLDER_LEN || name == "__out" {
        return false;
    }
    is_valid_rust_ident(name)
}

pub(crate) fn parse_template(raw: &str) -> Result<ParsedTemplate, String> {
    let mut parts = Vec::new();
    let mut placeholders = BTreeSet::new();
    let mut lit = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '{' => {
                if chars.peek() == Some(&'{') {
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

pub(crate) fn unescape_literal(template: &ParsedTemplate) -> String {
    let mut out = String::new();
    for part in &template.parts {
        if let TemplatePart::Literal(s) = part {
            out.push_str(s);
        }
    }
    out
}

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

fn is_plural_leaf_table(table: &toml::Table) -> bool {
    !table.is_empty()
        && table.iter().all(|(k, v)| {
            CLDR_PLURAL_CANDIDATE_KEYS.contains(&k.as_str()) && matches!(v, toml::Value::String(_))
        })
}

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

struct CollectCtx<'a> {
    tag: &'a str,
    file: &'a Path,
    allow_nested_tables: bool,
}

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
