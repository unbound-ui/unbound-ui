//! Rust 词典源码生成器（支持静态 `Copy` + `const fn`、`Cow` 覆写与 `LocalizedText` 模式）。

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::config::{CatalogConfig, LocaleType};
use crate::parser::{
    CatalogEntry, LoadedLocale, ParsedTemplate, TemplatePart, normalize_tag, unescape_literal,
};

/// 将 TOML key 规范化为合法 Rust 字段标识符。
fn to_ident(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for (idx, ch) in key.chars().enumerate() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            if idx == 0 && ch.is_ascii_digit() {
                out.push('_');
            }
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out
}

/// 将内置 7 语种 BCP-47 tag 映射到 `unbound_i18n::Locale` 枚举变体名（严格沿用 `EnUs`/`ZhCn` 风格）。
fn builtin_variant(tag: &str) -> Option<&'static str> {
    match normalize_tag(tag).as_str() {
        "en-us" => Some("EnUs"),
        "zh-cn" => Some("ZhCn"),
        "zh-tw" => Some("ZhTw"),
        "ja-jp" => Some("JaJp"),
        "ko-kr" => Some("KoKr"),
        "de-de" => Some("DeDe"),
        "fr-fr" => Some("FrFr"),
        _ => None,
    }
}

/// 按 Rust 字符串字面量语法转义。
fn rust_str_lit(s: &str) -> String {
    format!("{s:?}")
}

/// 将已解析模板生成为向 `out` 写入的 Rust 片段表达式（零 `.replace`，无二次替换风险）。
fn emit_template_write_body(out: &mut String, tpl: &ParsedTemplate, indent: &str) {
    for part in &tpl.parts {
        match part {
            TemplatePart::Literal(lit) => {
                let mut chars = lit.chars();
                if let (Some(ch), None) = (chars.next(), chars.next()) {
                    let _ = writeln!(out, "{indent}__out.push({ch:?});");
                } else {
                    let _ = writeln!(out, "{indent}__out.push_str({});", rust_str_lit(lit));
                }
            }
            TemplatePart::Placeholder(name) => {
                let _ = writeln!(
                    out,
                    "{indent}let _ = ::std::fmt::Write::write_fmt(&mut __out, format_args!(\"{{}}\", {name}));"
                );
            }
        }
    }
}

/// 计算复数条目的参数列表（`count` 固定为首参，其余参数按字典序排列）。
fn collect_plural_extra_params(
    base_forms: &std::collections::BTreeMap<String, ParsedTemplate>,
) -> Vec<String> {
    let mut set = BTreeSet::new();
    for tpl in base_forms.values() {
        for p in &tpl.placeholders {
            if p != "count" {
                set.insert(p.clone());
            }
        }
    }
    set.into_iter().collect()
}

/// 生成 `LocaleType::Tag` 用的 `for_tag` 匹配函数体（严格遵循回退链，严禁 `zh-TW -> zh-CN`）。
fn emit_tag_index_resolver(out: &mut String, base_tag: &str, locales: &[LoadedLocale]) {
    let base_idx = locales.iter().position(|l| l.tag == base_tag).unwrap_or(0);
    let _ = writeln!(out, "    fn __resolve_tag_index(tag: &str) -> usize {{");
    let _ = writeln!(out, "        let trimmed = tag.trim();");
    let _ = writeln!(
        out,
        "        let base = trimmed.split(['.', '@']).next().unwrap_or(trimmed).trim();"
    );
    let _ = writeln!(
        out,
        "        if base.is_empty() || base.eq_ignore_ascii_case(\"c\") || base.eq_ignore_ascii_case(\"posix\") {{"
    );
    let _ = writeln!(out, "            return {base_idx};");
    let _ = writeln!(out, "        }}");
    let _ = writeln!(
        out,
        "        let normalized = base.split(['-', '_']).filter(|s| !s.is_empty()).map(str::to_ascii_lowercase).collect::<Vec<_>>().join(\"-\");"
    );
    let _ = writeln!(out, "        match normalized.as_str() {{");
    for (idx, loc) in locales.iter().enumerate() {
        let norm = normalize_tag(&loc.tag);
        let _ = writeln!(out, "            {} => return {idx},", rust_str_lit(&norm));
    }
    let _ = writeln!(out, "            _ => {{}}");
    let _ = writeln!(out, "        }}");

    // 同脚本中文别名（严格禁止跨简繁回退）。
    let zh_cn_idx = locales
        .iter()
        .position(|l| normalize_tag(&l.tag) == "zh-cn");
    let zh_tw_idx = locales
        .iter()
        .position(|l| normalize_tag(&l.tag) == "zh-tw");
    if let Some(idx) = zh_tw_idx {
        let _ = writeln!(
            out,
            "        if normalized == \"zh-hk\" || normalized == \"zh-mo\" || normalized == \"zh-hant\" || normalized.starts_with(\"zh-hant-\") || normalized.starts_with(\"zh-tw-\") {{"
        );
        let _ = writeln!(out, "            return {idx};");
        let _ = writeln!(out, "        }}");
    }
    if let Some(idx) = zh_cn_idx {
        let _ = writeln!(
            out,
            "        if normalized == \"zh\" || normalized == \"zh-sg\" || normalized == \"zh-hans\" || normalized.starts_with(\"zh-hans-\") || normalized.starts_with(\"zh-cn-\") {{"
        );
        let _ = writeln!(out, "            return {idx};");
        let _ = writeln!(out, "        }}");
    }

    // 主语种前缀回退（非中文）。
    let _ = writeln!(
        out,
        "        if let Some((primary, _)) = normalized.split_once('-') {{"
    );
    let _ = writeln!(out, "            if primary != \"zh\" {{");
    let _ = writeln!(out, "                match primary {{");
    let mut emitted_primary = BTreeSet::new();
    for (idx, loc) in locales.iter().enumerate() {
        let norm = normalize_tag(&loc.tag);
        let primary = norm.split('-').next().unwrap_or("");
        if !primary.is_empty() && primary != "zh" && emitted_primary.insert(primary.to_owned()) {
            let _ = writeln!(
                out,
                "                    {} => return {idx},",
                rust_str_lit(primary)
            );
        }
    }
    let _ = writeln!(out, "                    _ => {{}}");
    let _ = writeln!(out, "                }}");
    let _ = writeln!(out, "            }}");
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "        {base_idx}");
    let _ = writeln!(out, "    }}");
}

/// 生成完整 Rust 源文件。
pub(crate) fn generate_rust(
    config: &CatalogConfig,
    locales: &[LoadedLocale],
) -> Result<String, String> {
    let base = locales
        .iter()
        .find(|l| l.tag == config.base_locale)
        .ok_or_else(|| format!("base locale '{}' not found", config.base_locale))?;

    let mut out = String::new();
    let _ = writeln!(out, "// @generated by unbound-i18n-codegen. DO NOT EDIT.");
    let _ = writeln!(out);

    if config.emit_localized_text {
        return emit_localized_text_mode(config, base, locales, &mut out);
    }

    if config.cow_override {
        return emit_cow_override_mode(config, base, locales, &mut out);
    }

    emit_static_mode(config, base, locales, &mut out)
}

/// 生成 `LocalizedText` 聚合模式（供 `schema_i18n` 使用）。
fn emit_localized_text_mode(
    config: &CatalogConfig,
    base: &LoadedLocale,
    locales: &[LoadedLocale],
    out: &mut String,
) -> Result<String, String> {
    let name = &config.struct_name;
    let crate_path = &config.crate_path;

    let _ = writeln!(
        out,
        "/// 编译期由多语种 TOML 词典生成的 [`{crate_path}::LocalizedText`] 构造集合。"
    );
    let _ = writeln!(out, "pub struct {name};");
    let _ = writeln!(out);
    let _ = writeln!(out, "impl {name} {{");

    for (key, entry) in &base.entries {
        if let CatalogEntry::Plain(base_tpl) = entry {
            let fn_name = to_ident(key);
            let base_val = unescape_literal(base_tpl);
            let _ = writeln!(out, "    #[must_use]");
            let _ = writeln!(
                out,
                "    pub fn {fn_name}() -> {crate_path}::LocalizedText {{"
            );
            let _ = writeln!(
                out,
                "        {crate_path}::LocalizedText::new({})",
                rust_str_lit(&base_val)
            );
            for loc in locales {
                if loc.tag == base.tag {
                    continue;
                }
                if let Some(CatalogEntry::Plain(tpl)) = loc.entries.get(key) {
                    let val = unescape_literal(tpl);
                    let _ = writeln!(
                        out,
                        "            .with_translation({}, {})",
                        rust_str_lit(&loc.tag),
                        rust_str_lit(&val)
                    );
                }
            }
            let _ = writeln!(out, "    }}");
            let _ = writeln!(out);
        }
    }

    let _ = writeln!(out, "}}");
    Ok(std::mem::take(out))
}

/// 生成默认静态 `&'static str` + `Copy` + `const fn for_locale` 模式。
fn emit_static_mode(
    config: &CatalogConfig,
    base: &LoadedLocale,
    locales: &[LoadedLocale],
    out: &mut String,
) -> Result<String, String> {
    let name = &config.struct_name;
    let crate_path = &config.crate_path;

    let mut plain_keys = Vec::new();
    let mut fmt_keys = Vec::new();
    let mut plural_keys = Vec::new();

    for (key, entry) in &base.entries {
        match entry {
            CatalogEntry::Plain(tpl) if tpl.placeholders.is_empty() => plain_keys.push((key, tpl)),
            CatalogEntry::Plain(tpl) => fmt_keys.push((key, tpl)),
            CatalogEntry::Plural(forms) => plural_keys.push((key, forms)),
        }
    }

    let needs_idx = !fmt_keys.is_empty() || !plural_keys.is_empty();

    let _ = writeln!(out, "#[derive(Copy, Clone, Debug, PartialEq, Eq)]");
    let _ = writeln!(out, "pub struct {name} {{");
    for (key, _) in &plain_keys {
        let _ = writeln!(out, "    pub {}: &'static str,", to_ident(key));
    }
    if needs_idx {
        let _ = writeln!(out, "    __locale_idx: usize,");
    }
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);

    let _ = writeln!(out, "impl {name} {{");

    match config.locale_type {
        LocaleType::Builtin => {
            for (idx, loc) in locales.iter().enumerate() {
                if builtin_variant(&loc.tag).is_none() {
                    return Err(format!(
                        "locale '{}' is not a built-in {crate_path}::Locale variant; use LocaleType::Tag for custom locales",
                        loc.tag
                    ));
                }
                let _ = writeln!(out, "    #[allow(dead_code)]");
                let _ = writeln!(out, "    const __IDX_{idx}: usize = {idx};");
            }
            let _ = writeln!(out, "    #[must_use]");
            let _ = writeln!(
                out,
                "    pub const fn for_locale(locale: {crate_path}::Locale) -> Self {{"
            );
            let _ = writeln!(out, "        match locale {{");
            for (idx, loc) in locales.iter().enumerate() {
                let variant = builtin_variant(&loc.tag).unwrap_or("EnUs");
                let _ = writeln!(
                    out,
                    "            {crate_path}::Locale::{variant} => Self {{"
                );
                for (key, _) in &plain_keys {
                    if let Some(CatalogEntry::Plain(tpl)) = loc.entries.get(*key) {
                        let _ = writeln!(
                            out,
                            "                {}: {},",
                            to_ident(key),
                            rust_str_lit(&unescape_literal(tpl))
                        );
                    }
                }
                if needs_idx {
                    let _ = writeln!(out, "                __locale_idx: {idx},");
                }
                let _ = writeln!(out, "            }},");
            }
            // 若调用方传入未在 required_locales 中的内置变体，兜底回退 base。
            if locales.len() < 7 {
                let base_idx = locales.iter().position(|l| l.tag == base.tag).unwrap_or(0);
                let _ = writeln!(out, "            _ => Self {{");
                for (key, tpl) in &plain_keys {
                    let _ = writeln!(
                        out,
                        "                {}: {},",
                        to_ident(key),
                        rust_str_lit(&unescape_literal(tpl))
                    );
                }
                if needs_idx {
                    let _ = writeln!(out, "                __locale_idx: {base_idx},");
                }
                let _ = writeln!(out, "            }},");
            }
            let _ = writeln!(out, "        }}");
            let _ = writeln!(out, "    }}");
        }
        LocaleType::Tag => {
            emit_tag_index_resolver(out, &base.tag, locales);
            let _ = writeln!(out);
            let _ = writeln!(out, "    #[must_use]");
            let _ = writeln!(out, "    pub fn for_tag(tag: &str) -> Self {{");
            let _ = writeln!(out, "        let idx = Self::__resolve_tag_index(tag);");
            let _ = writeln!(out, "        match idx {{");
            for (idx, loc) in locales.iter().enumerate() {
                let arm = if idx + 1 == locales.len() {
                    "_".to_owned()
                } else {
                    idx.to_string()
                };
                let _ = writeln!(out, "            {arm} => Self {{");
                for (key, _) in &plain_keys {
                    if let Some(CatalogEntry::Plain(tpl)) = loc.entries.get(*key) {
                        let _ = writeln!(
                            out,
                            "                {}: {},",
                            to_ident(key),
                            rust_str_lit(&unescape_literal(tpl))
                        );
                    }
                }
                if needs_idx {
                    let _ = writeln!(out, "                __locale_idx: {idx},");
                }
                let _ = writeln!(out, "            }},");
            }
            let _ = writeln!(out, "        }}");
            let _ = writeln!(out, "    }}");
        }
    }

    // 生成带占位符词条的强类型 `fmt_<field>` 方法。
    for (key, base_tpl) in &fmt_keys {
        let params: Vec<&str> = base_tpl.placeholders.iter().map(String::as_str).collect();
        let sig_params: Vec<String> = params
            .iter()
            .map(|p| format!("{p}: impl ::std::fmt::Display"))
            .collect();
        let _ = writeln!(out);
        let _ = writeln!(out, "    #[must_use]");
        let _ = writeln!(
            out,
            "    pub fn fmt_{}(&self, {}) -> String {{",
            to_ident(key),
            sig_params.join(", ")
        );
        let _ = writeln!(out, "        let mut __out = String::new();");
        let _ = writeln!(out, "        match self.__locale_idx {{");
        for (idx, loc) in locales.iter().enumerate() {
            let arm = if idx + 1 == locales.len() {
                "_".to_owned()
            } else {
                idx.to_string()
            };
            if let Some(CatalogEntry::Plain(tpl)) = loc.entries.get(*key) {
                let _ = writeln!(out, "            {arm} => {{");
                emit_template_write_body(out, tpl, "                ");
                let _ = writeln!(out, "            }}");
            }
        }
        let _ = writeln!(out, "        }}");
        let _ = writeln!(out, "        __out");
        let _ = writeln!(out, "    }}");
    }

    // 生成复数词条的强类型 `fmt_<field>(&self, count: usize, ...)` 方法。
    for (key, base_forms) in &plural_keys {
        let extra_params = collect_plural_extra_params(base_forms);
        let mut sig_params = vec!["count: usize".to_owned()];
        for p in &extra_params {
            sig_params.push(format!("{p}: impl ::std::fmt::Display"));
        }
        let _ = writeln!(out);
        let _ = writeln!(out, "    #[must_use]");
        let _ = writeln!(
            out,
            "    pub fn fmt_{}(&self, {}) -> String {{",
            to_ident(key),
            sig_params.join(", ")
        );
        let _ = writeln!(out, "        let mut __out = String::new();");
        let _ = writeln!(out, "        match self.__locale_idx {{");
        for (idx, loc) in locales.iter().enumerate() {
            let arm = if idx + 1 == locales.len() {
                "_".to_owned()
            } else {
                idx.to_string()
            };
            if let Some(CatalogEntry::Plural(forms)) = loc.entries.get(*key) {
                let has_zero = forms.contains_key("zero");
                let has_one = forms.contains_key("one");
                if !has_zero && !has_one {
                    if let Some(other) = forms.get("other") {
                        let _ = writeln!(out, "            {arm} => {{");
                        emit_template_write_body(out, other, "                ");
                        let _ = writeln!(out, "            }}");
                    }
                } else {
                    let _ = writeln!(out, "            {arm} => match count {{");
                    if let Some(zero) = forms.get("zero") {
                        let _ = writeln!(out, "                0 => {{");
                        emit_template_write_body(out, zero, "                    ");
                        let _ = writeln!(out, "                }}");
                    }
                    if let Some(one) = forms.get("one") {
                        let _ = writeln!(out, "                1 => {{");
                        emit_template_write_body(out, one, "                    ");
                        let _ = writeln!(out, "                }}");
                    }
                    if let Some(other) = forms.get("other") {
                        let _ = writeln!(out, "                _ => {{");
                        emit_template_write_body(out, other, "                    ");
                        let _ = writeln!(out, "                }}");
                    }
                    let _ = writeln!(out, "            }},");
                }
            }
        }
        let _ = writeln!(out, "        }}");
        let _ = writeln!(out, "        __out");
        let _ = writeln!(out, "    }}");
    }

    let _ = writeln!(out, "}}");
    Ok(std::mem::take(out))
}

/// 生成 `Cow<'static, str>` 可覆写模式（供 `WelcomeStrings`、`PathPickerLabels` 等使用）。
fn emit_cow_override_mode(
    config: &CatalogConfig,
    base: &LoadedLocale,
    locales: &[LoadedLocale],
    out: &mut String,
) -> Result<String, String> {
    let name = &config.struct_name;
    let crate_path = &config.crate_path;

    let mut has_placeholder_or_plural = false;
    for entry in base.entries.values() {
        match entry {
            CatalogEntry::Plain(tpl) if !tpl.placeholders.is_empty() => {
                has_placeholder_or_plural = true;
            }
            CatalogEntry::Plural(_) => {
                has_placeholder_or_plural = true;
            }
            _ => {}
        }
    }

    let _ = writeln!(out, "#[derive(Clone, Debug, PartialEq, Eq)]");
    let _ = writeln!(out, "pub struct {name} {{");
    for (key, entry) in &base.entries {
        let ident = to_ident(key);
        match entry {
            CatalogEntry::Plain(_) => {
                let _ = writeln!(out, "    pub {ident}: ::std::borrow::Cow<'static, str>,");
            }
            CatalogEntry::Plural(_) => {
                let _ = writeln!(
                    out,
                    "    pub {ident}_zero: Option<::std::borrow::Cow<'static, str>>,"
                );
                let _ = writeln!(
                    out,
                    "    pub {ident}_one: Option<::std::borrow::Cow<'static, str>>,"
                );
                let _ = writeln!(
                    out,
                    "    pub {ident}_other: ::std::borrow::Cow<'static, str>,"
                );
            }
        }
    }
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);

    if has_placeholder_or_plural {
        let _ = writeln!(
            out,
            "fn __unbound_i18n_fmt_cow(tpl: &str, args: &[(&str, &dyn ::std::fmt::Display)]) -> String {{"
        );
        let _ = writeln!(out, "    let mut out = String::with_capacity(tpl.len());");
        let _ = writeln!(out, "    let mut chars = tpl.chars().peekable();");
        let _ = writeln!(out, "    while let Some(ch) = chars.next() {{");
        let _ = writeln!(out, "        match ch {{");
        let _ = writeln!(out, "            '{{' => {{");
        let _ = writeln!(out, "                if chars.peek() == Some(&'{{') {{");
        let _ = writeln!(out, "                    let _ = chars.next();");
        let _ = writeln!(out, "                    out.push('{{');");
        let _ = writeln!(out, "                }} else {{");
        let _ = writeln!(out, "                    let mut name = String::new();");
        let _ = writeln!(out, "                    for inner in chars.by_ref() {{");
        let _ = writeln!(out, "                        if inner == '}}' {{ break; }}");
        let _ = writeln!(out, "                        name.push(inner);");
        let _ = writeln!(out, "                    }}");
        let _ = writeln!(
            out,
            "                    if let Some((_, val)) = args.iter().find(|(k, _)| *k == name) {{"
        );
        let _ = writeln!(
            out,
            "                        let _ = ::std::fmt::Write::write_fmt(&mut out, format_args!(\"{{}}\", val));"
        );
        let _ = writeln!(out, "                    }} else {{");
        let _ = writeln!(out, "                        out.push('{{');");
        let _ = writeln!(out, "                        out.push_str(&name);");
        let _ = writeln!(out, "                        out.push('}}');");
        let _ = writeln!(out, "                    }}");
        let _ = writeln!(out, "                }}");
        let _ = writeln!(out, "            }}");
        let _ = writeln!(out, "            '}}' => {{");
        let _ = writeln!(out, "                if chars.peek() == Some(&'}}') {{");
        let _ = writeln!(out, "                    let _ = chars.next();");
        let _ = writeln!(out, "                    out.push('}}');");
        let _ = writeln!(out, "                }} else {{");
        let _ = writeln!(out, "                    out.push('}}');");
        let _ = writeln!(out, "                }}");
        let _ = writeln!(out, "            }}");
        let _ = writeln!(out, "            other => out.push(other),");
        let _ = writeln!(out, "        }}");
        let _ = writeln!(out, "    }}");
        let _ = writeln!(out, "    out");
        let _ = writeln!(out, "}}");
        let _ = writeln!(out);
    }

    let emit_ctor_body = |out: &mut String, loc: &LoadedLocale, indent: &str| {
        let _ = writeln!(out, "{indent}Self {{");
        for (key, base_entry) in &base.entries {
            let ident = to_ident(key);
            let loc_entry = loc.entries.get(key).unwrap_or(base_entry);
            match loc_entry {
                CatalogEntry::Plain(tpl) => {
                    let val = if tpl.placeholders.is_empty() {
                        unescape_literal(tpl)
                    } else {
                        tpl.raw.clone()
                    };
                    let _ = writeln!(
                        out,
                        "{indent}    {ident}: ::std::borrow::Cow::Borrowed({}),",
                        rust_str_lit(&val)
                    );
                }
                CatalogEntry::Plural(forms) => {
                    if let Some(zero) = forms.get("zero") {
                        let _ = writeln!(
                            out,
                            "{indent}    {ident}_zero: Some(::std::borrow::Cow::Borrowed({})),",
                            rust_str_lit(&zero.raw)
                        );
                    } else {
                        let _ = writeln!(out, "{indent}    {ident}_zero: None,");
                    }
                    if let Some(one) = forms.get("one") {
                        let _ = writeln!(
                            out,
                            "{indent}    {ident}_one: Some(::std::borrow::Cow::Borrowed({})),",
                            rust_str_lit(&one.raw)
                        );
                    } else {
                        let _ = writeln!(out, "{indent}    {ident}_one: None,");
                    }
                    if let Some(other) = forms.get("other") {
                        let _ = writeln!(
                            out,
                            "{indent}    {ident}_other: ::std::borrow::Cow::Borrowed({}),",
                            rust_str_lit(&other.raw)
                        );
                    }
                }
            }
        }
        let _ = writeln!(out, "{indent}}}");
    };

    let _ = writeln!(out, "impl {name} {{");
    match config.locale_type {
        LocaleType::Builtin => {
            for loc in locales {
                if builtin_variant(&loc.tag).is_none() {
                    return Err(format!(
                        "locale '{}' is not a built-in {crate_path}::Locale variant; use LocaleType::Tag for custom locales",
                        loc.tag
                    ));
                }
            }
            let _ = writeln!(out, "    #[must_use]");
            let _ = writeln!(
                out,
                "    pub fn for_locale(locale: {crate_path}::Locale) -> Self {{"
            );
            let _ = writeln!(out, "        match locale {{");
            for loc in locales {
                let variant = builtin_variant(&loc.tag).unwrap_or("EnUs");
                let _ = writeln!(out, "            {crate_path}::Locale::{variant} => {{");
                emit_ctor_body(out, loc, "                ");
                let _ = writeln!(out, "            }}");
            }
            if locales.len() < 7 {
                let _ = writeln!(out, "            _ => {{");
                emit_ctor_body(out, base, "                ");
                let _ = writeln!(out, "            }}");
            }
            let _ = writeln!(out, "        }}");
            let _ = writeln!(out, "    }}");
        }
        LocaleType::Tag => {
            emit_tag_index_resolver(out, &base.tag, locales);
            let _ = writeln!(out);
            let _ = writeln!(out, "    #[must_use]");
            let _ = writeln!(out, "    pub fn for_tag(tag: &str) -> Self {{");
            let _ = writeln!(out, "        match Self::__resolve_tag_index(tag) {{");
            for (idx, loc) in locales.iter().enumerate() {
                let arm = if idx + 1 == locales.len() {
                    "_".to_owned()
                } else {
                    idx.to_string()
                };
                let _ = writeln!(out, "            {arm} => {{");
                emit_ctor_body(out, loc, "                ");
                let _ = writeln!(out, "            }}");
            }
            let _ = writeln!(out, "        }}");
            let _ = writeln!(out, "    }}");
        }
    }

    // `Cow` 模式下的强类型格式化方法（读取当前字段，尊重宿主覆写）。
    for (key, entry) in &base.entries {
        let ident = to_ident(key);
        match entry {
            CatalogEntry::Plain(tpl) if !tpl.placeholders.is_empty() => {
                let params: Vec<&str> = tpl.placeholders.iter().map(String::as_str).collect();
                let sig_params: Vec<String> = params
                    .iter()
                    .map(|p| format!("{p}: impl ::std::fmt::Display"))
                    .collect();
                let args: Vec<String> = params
                    .iter()
                    .map(|p| format!("({}, &{p})", rust_str_lit(p)))
                    .collect();
                let _ = writeln!(out);
                let _ = writeln!(out, "    #[must_use]");
                let _ = writeln!(
                    out,
                    "    pub fn fmt_{ident}(&self, {}) -> String {{",
                    sig_params.join(", ")
                );
                let _ = writeln!(
                    out,
                    "        __unbound_i18n_fmt_cow(self.{ident}.as_ref(), &[{}])",
                    args.join(", ")
                );
                let _ = writeln!(out, "    }}");
            }
            CatalogEntry::Plural(forms) => {
                let extra_params = collect_plural_extra_params(forms);
                let mut sig_params = vec!["count: usize".to_owned()];
                let mut args = vec![("(\"count\", &count)").to_owned()];
                for p in &extra_params {
                    sig_params.push(format!("{p}: impl ::std::fmt::Display"));
                    args.push(format!("({}, &{p})", rust_str_lit(p)));
                }
                let _ = writeln!(out);
                let _ = writeln!(out, "    #[must_use]");
                let _ = writeln!(
                    out,
                    "    pub fn fmt_{ident}(&self, {}) -> String {{",
                    sig_params.join(", ")
                );
                let _ = writeln!(out, "        let tpl = match count {{");
                let _ = writeln!(
                    out,
                    "            0 => self.{ident}_zero.as_deref().unwrap_or(self.{ident}_other.as_ref()),"
                );
                let _ = writeln!(
                    out,
                    "            1 => self.{ident}_one.as_deref().unwrap_or(self.{ident}_other.as_ref()),"
                );
                let _ = writeln!(out, "            _ => self.{ident}_other.as_ref(),");
                let _ = writeln!(out, "        }};");
                let _ = writeln!(
                    out,
                    "        __unbound_i18n_fmt_cow(tpl, &[{}])",
                    args.join(", ")
                );
                let _ = writeln!(out, "    }}");
            }
            _ => {}
        }
    }

    let _ = writeln!(out, "}}");
    Ok(std::mem::take(out))
}
