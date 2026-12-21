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
    base.split(['-', '_'])
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join("-")
}

/// 校验占位符标识符是否符合 `[a-zA-Z_][a-zA-Z0-9_]*`。
fn is_valid_placeholder_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 解析模板中的 `{{`/`}}` 字面量花括号转义与 `{name}` 占位符。
pub(crate) fn parse_template(raw: &str) -> Result<ParsedTemplate, String> {
    let mut parts = Vec::new();
    let mut placeholders = BTreeSet::new();
    let mut lit = String::new();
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

/// 加载单个语种的全部词典文件，并在解析阶段拦截重复键与占位符语法错误。
pub(crate) fn load_locale(
    locales_dir: &Path,
    tag: &str,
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

        for (key, value) in table {
            if entries.contains_key(&key) {
                errors.push(format!(
                    "[rule 2: duplicate_key] locale '{tag}' has duplicate key '{key}' across files (found in '{}')",
                    file.display()
                ));
                continue;
            }

            match value {
                toml::Value::String(raw) => match parse_template(&raw) {
                    Ok(tpl) => {
                        entries.insert(key, CatalogEntry::Plain(tpl));
                    }
                    Err(err) => {
                        errors.push(format!(
                            "[rule 6: invalid_placeholder] locale '{tag}' key '{key}': {err}"
                        ));
                    }
                },
                toml::Value::Table(subtable) => {
                    let mut forms = BTreeMap::new();
                    for (subkey, subval) in subtable {
                        match subval {
                            toml::Value::String(raw) => match parse_template(&raw) {
                                Ok(tpl) => {
                                    forms.insert(subkey, tpl);
                                }
                                Err(err) => {
                                    errors.push(format!(
                                        "[rule 6: invalid_placeholder] locale '{tag}' key '{key}.{subkey}': {err}"
                                    ));
                                }
                            },
                            other => {
                                errors.push(format!(
                                    "[rule 7: plural_invalid_value] locale '{tag}' key '{key}.{subkey}': expected string, found {}",
                                    other.type_str()
                                ));
                            }
                        }
                    }
                    entries.insert(key, CatalogEntry::Plural(forms));
                }
                other => {
                    errors.push(format!(
                        "[rule 7: invalid_entry_type] locale '{tag}' key '{key}': expected string or plural table, found {}",
                        other.type_str()
                    ));
                }
            }
        }
    }

    Some(LoadedLocale {
        tag: tag.to_owned(),
        entries,
        files,
    })
}
