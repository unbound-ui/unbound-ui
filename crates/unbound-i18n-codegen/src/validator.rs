//! 编译期 7 条 error 级硬拦截校验器。

use std::collections::BTreeSet;

use crate::parser::{CatalogEntry, LoadedLocale};

const ALLOWED_PLURAL_SUBKEYS: [&str; 3] = ["zero", "one", "other"];

/// 格式化占位符集合以便错误输出清晰可读。
fn format_set(set: &BTreeSet<String>) -> String {
    let items: Vec<String> = set.iter().map(|s| format!("\"{s}\"")).collect();
    format!("{{{}}}", items.join(", "))
}

/// 校验所有已加载语种相对于基准语种 `base_tag` 的完整性、非空性、占位符与复数契约。
pub(crate) fn validate_locales(base_tag: &str, locales: &[LoadedLocale], errors: &mut Vec<String>) {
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

    // 先校验基准语种自身的空值与复数子键契约。
    for (key, entry) in &base.entries {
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
            }
        }
    }

    for loc in locales {
        if loc.tag == base.tag {
            continue;
        }

        // 规则 3：相对基准语种缺 key。
        for key in base.entries.keys() {
            if !loc.entries.contains_key(key) {
                errors.push(format!(
                    "[rule 3: missing_key] locale '{}' is missing key '{key}' (required by base '{}')",
                    loc.tag, base.tag
                ));
            }
        }

        // 规则 4：多余/僵尸 key。
        for key in loc.entries.keys() {
            if !base.entries.contains_key(key) {
                errors.push(format!(
                    "[rule 4: extra_key] locale '{}' has extra key '{key}' not present in base '{}'",
                    loc.tag, base.tag
                ));
            }
        }

        // 规则 5 / 6 / 7：逐条校验非空、占位符对齐与复数子键契约。
        for (key, base_entry) in &base.entries {
            let Some(loc_entry) = loc.entries.get(key) else {
                continue;
            };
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
                            // 优先按基准同名子键对齐占位符。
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
                            // 规则 7 `.zero` 豁免：当基准未定义 `.zero` 时，允许其他语种 `.zero` 省略 `{count}`。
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

/// 校验单个复数表的子键合法性、`.other` 必选性与非空值。
fn validate_plural_structure(
    tag: &str,
    key: &str,
    forms: &std::collections::BTreeMap<String, crate::parser::ParsedTemplate>,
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
