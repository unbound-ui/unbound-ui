use std::collections::{BTreeMap, BTreeSet};

use crate::codegen::to_ident;
use crate::parser::{
    CatalogEntry, LoadedLocale, MAX_KEY_LEN, ParsedTemplate, is_rust_keyword, is_valid_rust_ident,
};

const ALLOWED_PLURAL_SUBKEYS: [&str; 3] = ["zero", "one", "other"];

const RESERVED_GENERATED_IDENTS: [&str; 7] = [
    "__locale_idx",
    "for_locale",
    "for_tag",
    "__resolve_tag_index",
    "lookup_plain",
    "strict_lookup_plain",
    "lookup_plain_or_guard",
];

const COMMON_FILE_EXTENSIONS: [&str; 42] = [
    "rs", "toml", "json", "yaml", "yml", "md", "txt", "png", "jpg", "jpeg", "gif", "webp", "svg",
    "ico", "bmp", "mp3", "mp4", "wav", "ogg", "flac", "zip", "tar", "gz", "7z", "exe", "dll", "so",
    "dylib", "log", "cfg", "ini", "env", "lock", "css", "html", "htm", "js", "ts", "py", "sh",
    "pdf", "csv",
];

const COMMON_DOMAIN_TLDS: [&str; 14] = [
    "com", "org", "net", "io", "dev", "cn", "edu", "gov", "app", "gg", "ai", "co", "me", "uk",
];

const KNOWN_I18N_PREFIXES: [&str; 48] = [
    "toast",
    "dialog",
    "menu",
    "btn",
    "button",
    "label",
    "title",
    "error",
    "err",
    "warn",
    "warning",
    "msg",
    "message",
    "hint",
    "tooltip",
    "nav",
    "settings",
    "status",
    "action",
    "panel",
    "tab",
    "modal",
    "alert",
    "confirm",
    "clipboard",
    "i18n",
    "common",
    "app",
    "window",
    "sidebar",
    "toolbar",
    "footer",
    "header",
    "empty",
    "loading",
    "search",
    "filter",
    "sort",
    "view",
    "edit",
    "file",
    "help",
    "about",
    "update",
    "updater",
    "welcome",
    "tray",
    "shortcut",
];

#[derive(Copy, Clone, Debug)]
pub(crate) struct ValidationOptions {
    pub(crate) cow_override: bool,
    pub(crate) emit_localized_text: bool,
    pub(crate) reject_raw_key_values: bool,
}

fn format_set(set: &BTreeSet<String>) -> String {
    let mut out = String::with_capacity(set.len() * 12 + 2);
    out.push('{');
    for (idx, item) in set.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        out.push('"');
        out.push_str(item);
        out.push('"');
    }
    out.push('}');
    out
}

fn is_valid_dot_key_segment(seg: &str) -> bool {
    let mut bytes = seg.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() {
        return false;
    }
    bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn looks_like_raw_dot_key(token: &str) -> bool {
    let trimmed = token.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) || !trimmed.contains('.') {
        return false;
    }
    let mut seg_count = 0usize;
    let mut first_seg = "";
    let mut last_seg = "";
    let mut has_underscore = false;
    for seg in trimmed.split('.') {
        if !is_valid_dot_key_segment(seg) {
            return false;
        }
        if seg_count == 0 {
            first_seg = seg;
        }
        last_seg = seg;
        if seg.contains('_') {
            has_underscore = true;
        }
        seg_count += 1;
    }
    if seg_count < 2 {
        return false;
    }
    if COMMON_FILE_EXTENSIONS.contains(&last_seg) || COMMON_DOMAIN_TLDS.contains(&last_seg) {
        return false;
    }
    if seg_count >= 3 {
        return true;
    }
    has_underscore || KNOWN_I18N_PREFIXES.contains(&first_seg)
}

fn detect_raw_key_leak<'a>(key: &str, raw_value: &'a str) -> Option<&'a str> {
    let trimmed = raw_value.trim();
    if key.contains('.') && trimmed == key {
        return Some(trimmed);
    }
    for raw_token in trimmed.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '\u{00B7}' | '|' | '/' | ',' | ';' | '(' | ')' | '[' | ']' | '<' | '>'
            )
    }) {
        let token = raw_token.trim_matches(|c: char| matches!(c, ':' | '"' | '\'' | '`'));
        if looks_like_raw_dot_key(token) {
            return Some(token);
        }
    }
    None
}

fn validate_key_ident(tag: &str, key: &str, errors: &mut Vec<String>) -> Option<String> {
    if key.is_empty() {
        errors.push(format!(
            "[invalid_key] locale '{tag}' contains an empty key"
        ));
        return None;
    }
    if key.len() > MAX_KEY_LEN {
        errors.push(format!(
            "[invalid_key] locale '{tag}' key '{key}' length {} exceeds maximum {MAX_KEY_LEN}",
            key.len()
        ));
        return None;
    }
    if key.chars().any(char::is_control) {
        errors.push(format!(
            "[invalid_key] locale '{tag}' key {key:?} contains control characters"
        ));
        return None;
    }
    let ident = to_ident(key);
    if ident.is_empty()
        || ident.bytes().all(|b| b == b'_')
        || RESERVED_GENERATED_IDENTS.contains(&ident.as_str())
        || is_rust_keyword(&ident)
        || !is_valid_rust_ident(&ident)
    {
        errors.push(format!(
            "[invalid_key] locale '{tag}' key '{key}' maps to invalid or reserved Rust identifier '{ident}'"
        ));
        return None;
    }
    Some(ident)
}

fn validate_base_plural_internal_placeholders(
    tag: &str,
    key: &str,
    forms: &BTreeMap<String, ParsedTemplate>,
    errors: &mut Vec<String>,
) {
    let Some(base_other) = forms.get("other") else {
        return;
    };
    for (subkey, tpl) in forms {
        if subkey == "other" || !ALLOWED_PLURAL_SUBKEYS.contains(&subkey.as_str()) {
            continue;
        }
        if subkey == "zero" {
            let mut without_count = base_other.placeholders.clone();
            without_count.remove("count");
            if tpl.placeholders != base_other.placeholders && tpl.placeholders != without_count {
                errors.push(format!(
                    "[rule 7: plural_placeholder_mismatch] locale '{tag}' key '{key}.zero': placeholders {} do not match '{key}.other' {} (omitting {{count}} is allowed)",
                    format_set(&tpl.placeholders),
                    format_set(&base_other.placeholders)
                ));
            }
        } else if tpl.placeholders != base_other.placeholders {
            errors.push(format!(
                "[rule 7: plural_placeholder_mismatch] locale '{tag}' key '{key}.{subkey}': placeholders {} do not match '{key}.other' {}",
                format_set(&tpl.placeholders),
                format_set(&base_other.placeholders)
            ));
        }
    }
}

fn check_raw_key_leak_entry(tag: &str, key: &str, entry: &CatalogEntry, errors: &mut Vec<String>) {
    match entry {
        CatalogEntry::Plain(tpl) => {
            if let Some(leaked) = detect_raw_key_leak(key, &tpl.raw) {
                errors.push(format!(
                    "[rule 8: raw_key_leak] locale '{tag}' key '{key}' value contains raw dot-key token '{leaked}'"
                ));
            }
        }
        CatalogEntry::Plural(forms) => {
            for (subkey, tpl) in forms {
                let full_key = format!("{key}.{subkey}");
                if let Some(leaked) = detect_raw_key_leak(&full_key, &tpl.raw) {
                    errors.push(format!(
                        "[rule 8: raw_key_leak] locale '{tag}' key '{full_key}' value contains raw dot-key token '{leaked}'"
                    ));
                }
            }
        }
    }
}

pub(crate) fn validate_locales(
    base_tag: &str,
    locales: &[LoadedLocale],
    options: ValidationOptions,
    errors: &mut Vec<String>,
) {
    let Some(base) = locales.iter().find(|l| l.tag == base_tag) else {
        if !errors
            .iter()
            .any(|e| e.contains("[rule 1: missing_locale]"))
        {
            errors.push(format!(
                "[rule 1: missing_locale] base locale '{base_tag}' is not loaded"
            ));
        }
        return;
    };

    let mut seen_idents: BTreeMap<String, &str> = BTreeMap::new();
    let mut generated_methods: BTreeMap<String, &str> = BTreeMap::new();
    for (key, entry) in &base.entries {
        if let Some(ident) = validate_key_ident(&base.tag, key, errors) {
            if let Some(prev_key) = seen_idents.insert(ident.clone(), key.as_str()) {
                errors.push(format!(
                    "[rule 2: duplicate_key] locale '{}' keys '{prev_key}' and '{key}' collide on Rust identifier '{ident}'",
                    base.tag
                ));
            }
            if options.cow_override && matches!(entry, CatalogEntry::Plural(_)) {
                for suffix in ["_zero", "_one", "_other"] {
                    let expanded = format!("{ident}{suffix}");
                    if let Some(prev_key) = seen_idents.insert(expanded.clone(), key.as_str()) {
                        errors.push(format!(
                            "[rule 2: duplicate_key] locale '{}' plural key '{key}' field '{expanded}' collides with key '{prev_key}'",
                            base.tag
                        ));
                    }
                }
            }
            let emits_fmt = match entry {
                CatalogEntry::Plain(tpl) => !tpl.placeholders.is_empty(),
                CatalogEntry::Plural(_) => true,
            };
            if emits_fmt && !options.emit_localized_text {
                generated_methods.insert(format!("fmt_{ident}"), key.as_str());
            }
        }
        match entry {
            CatalogEntry::Plain(tpl) => {
                if tpl.raw.trim().is_empty() {
                    errors.push(format!(
                        "[rule 5: empty_value] locale '{}' key '{key}' is empty or whitespace-only",
                        base.tag
                    ));
                }
            }
            CatalogEntry::Plural(forms) => {
                validate_plural_structure(&base.tag, key, forms, errors);
                validate_base_plural_internal_placeholders(&base.tag, key, forms, errors);
            }
        }
        if options.reject_raw_key_values {
            check_raw_key_leak_entry(&base.tag, key, entry, errors);
        }
    }

    for (method_name, src_key) in &generated_methods {
        if let Some(colliding_key) = seen_idents.get(method_name) {
            errors.push(format!(
                "[rule 2: duplicate_key] locale '{}' generated method '{method_name}' (from '{src_key}') collides with field identifier from key '{colliding_key}'",
                base.tag
            ));
        }
    }

    for loc in locales {
        if loc.tag == base.tag {
            continue;
        }

        for key in base.entries.keys() {
            if !loc.entries.contains_key(key) {
                errors.push(format!(
                    "[rule 3: missing_key] locale '{}' is missing key '{key}' (required by base '{}')",
                    loc.tag, base.tag
                ));
            }
        }

        for key in loc.entries.keys() {
            if !base.entries.contains_key(key) {
                errors.push(format!(
                    "[rule 4: extra_key] locale '{}' has extra key '{key}' not present in base '{}'",
                    loc.tag, base.tag
                ));
            }
        }

        for (key, base_entry) in &base.entries {
            let Some(loc_entry) = loc.entries.get(key) else {
                continue;
            };
            if options.reject_raw_key_values {
                check_raw_key_leak_entry(&loc.tag, key, loc_entry, errors);
            }
            match (base_entry, loc_entry) {
                (CatalogEntry::Plain(base_tpl), CatalogEntry::Plain(loc_tpl)) => {
                    if loc_tpl.raw.trim().is_empty() {
                        errors.push(format!(
                            "[rule 5: empty_value] locale '{}' key '{key}' is empty or whitespace-only",
                            loc.tag
                        ));
                    }
                    if loc_tpl.placeholders != base_tpl.placeholders {
                        errors.push(format!(
                            "[rule 6: placeholder_mismatch] locale '{}' key '{key}': placeholders {} do not match base '{}' {}",
                            loc.tag,
                            format_set(&loc_tpl.placeholders),
                            base.tag,
                            format_set(&base_tpl.placeholders)
                        ));
                    }
                }
                (CatalogEntry::Plural(base_forms), CatalogEntry::Plural(loc_forms)) => {
                    validate_plural_structure(&loc.tag, key, loc_forms, errors);
                    let Some(base_other) = base_forms.get("other") else {
                        continue;
                    };
                    for (subkey, loc_tpl) in loc_forms {
                        if !ALLOWED_PLURAL_SUBKEYS.contains(&subkey.as_str()) {
                            continue;
                        }
                        if let Some(base_same) = base_forms.get(subkey) {
                            if loc_tpl.placeholders != base_same.placeholders {
                                errors.push(format!(
                                    "[rule 7: plural_placeholder_mismatch] locale '{}' key '{key}.{subkey}': placeholders {} do not match base '{}' '{key}.{subkey}' {}",
                                    loc.tag,
                                    format_set(&loc_tpl.placeholders),
                                    base.tag,
                                    format_set(&base_same.placeholders)
                                ));
                            }
                        } else if subkey == "zero" {
                            let mut without_count = base_other.placeholders.clone();
                            without_count.remove("count");
                            if loc_tpl.placeholders != base_other.placeholders
                                && loc_tpl.placeholders != without_count
                            {
                                errors.push(format!(
                                    "[rule 7: plural_placeholder_mismatch] locale '{}' key '{key}.zero': placeholders {} do not match base '{}' '{key}.other' {} (omitting {{count}} is allowed)",
                                    loc.tag,
                                    format_set(&loc_tpl.placeholders),
                                    base.tag,
                                    format_set(&base_other.placeholders)
                                ));
                            }
                        } else if loc_tpl.placeholders != base_other.placeholders {
                            errors.push(format!(
                                "[rule 7: plural_placeholder_mismatch] locale '{}' key '{key}.{subkey}': placeholders {} do not match base '{}' '{key}.other' {}",
                                loc.tag,
                                format_set(&loc_tpl.placeholders),
                                base.tag,
                                format_set(&base_other.placeholders)
                            ));
                        }
                    }
                }
                (CatalogEntry::Plain(_), CatalogEntry::Plural(_)) => {
                    errors.push(format!(
                        "[rule 7: plural_kind_mismatch] locale '{}' key '{key}' is a plural table, but base '{}' defines it as a plain string",
                        loc.tag, base.tag
                    ));
                }
                (CatalogEntry::Plural(_), CatalogEntry::Plain(_)) => {
                    errors.push(format!(
                        "[rule 7: plural_kind_mismatch] locale '{}' key '{key}' is a plain string, but base '{}' defines it as a plural table",
                        loc.tag, base.tag
                    ));
                }
            }
        }
    }
}

fn validate_plural_structure(
    tag: &str,
    key: &str,
    forms: &BTreeMap<String, ParsedTemplate>,
    errors: &mut Vec<String>,
) {
    for subkey in forms.keys() {
        if !ALLOWED_PLURAL_SUBKEYS.contains(&subkey.as_str()) {
            errors.push(format!(
                "[rule 7: plural_unknown_subkey] locale '{tag}' key '{key}.{subkey}': allowed subkeys are 'zero', 'one', 'other'"
            ));
        }
    }
    if !forms.contains_key("other") {
        errors.push(format!(
            "[rule 7: plural_missing_other] locale '{tag}' key '{key}' is missing required '.other' subkey"
        ));
    }
    for (subkey, tpl) in forms {
        if tpl.raw.trim().is_empty() {
            errors.push(format!(
                "[rule 5: empty_value] locale '{tag}' key '{key}.{subkey}' is empty or whitespace-only"
            ));
        }
    }
}
