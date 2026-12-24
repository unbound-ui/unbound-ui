//! Rust 词典源码生成器（支持静态 `Copy` + `const fn`、`Cow` 覆写与 `LocalizedText` 模式）。

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::config::{CatalogConfig, LocaleType};
use crate::parser::{
    CatalogEntry, LoadedLocale, ParsedTemplate, TemplatePart, normalize_tag, unescape_literal,
};

/// 将 TOML key 规范化为合法 Rust 字段标识符。
pub(crate) fn to_ident(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 1);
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

/// 估算模板在运行期展开的最小字节容量，用于生成 `String::with_capacity` 减少重分配。
fn estimate_template_capacity(tpl: &ParsedTemplate) -> usize {
    let mut cap = 0usize;
    for part in &tpl.parts {
        match part {
            TemplatePart::Literal(lit) => cap = cap.saturating_add(lit.len()),
            TemplatePart::Placeholder(_) => cap = cap.saturating_add(16),
        }
    }
    cap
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
                    let _ = writeln!(out, "{indent}__out.push_str({lit:?});");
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
        let _ = writeln!(out, "            {norm:?} => return {idx},");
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
            let _ = writeln!(out, "                    {primary:?} => return {idx},");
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

    let estimated_cap = base
        .entries
        .len()
        .saturating_mul(locales.len().max(1))
        .saturating_mul(96)
        .saturating_add(1024);
    let mut out = String::with_capacity(estimated_cap);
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
        if let CatalogEntry::Plain(base_tpl) = entry
            && base_tpl.placeholders.is_empty()
        {
            let fn_name = to_ident(key);
            let base_val = unescape_literal(base_tpl);
            let _ = writeln!(out, "    #[must_use]");
            let _ = writeln!(
                out,
                "    pub fn {fn_name}() -> {crate_path}::LocalizedText {{"
            );
            let _ = writeln!(
                out,
                "        {crate_path}::LocalizedText::new({base_val:?})"
            );
            for loc in locales {
                if loc.tag == base.tag {
                    continue;
                }
                if let Some(CatalogEntry::Plain(tpl)) = loc.entries.get(key) {
                    let val = unescape_literal(tpl);
                    let _ = writeln!(out, "            .with_translation({:?}, {val:?})", loc.tag);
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

    let mut plain_keys: Vec<(&String, String, &ParsedTemplate)> = Vec::new();
    let mut fmt_keys: Vec<(&String, String, &ParsedTemplate)> = Vec::new();
    let mut plural_keys = Vec::new();

    for (key, entry) in &base.entries {
        let ident = to_ident(key);
        match entry {
            CatalogEntry::Plain(tpl) if tpl.placeholders.is_empty() => {
                plain_keys.push((key, ident, tpl));
            }
            CatalogEntry::Plain(tpl) => fmt_keys.push((key, ident, tpl)),
            CatalogEntry::Plural(forms) => plural_keys.push((key, ident, forms)),
        }
    }

    let needs_idx = !fmt_keys.is_empty() || !plural_keys.is_empty();

    let _ = writeln!(out, "#[derive(Copy, Clone, Debug, PartialEq, Eq)]");
    let _ = writeln!(out, "pub struct {name} {{");
    for (_, ident, _) in &plain_keys {
        let _ = writeln!(out, "    pub {ident}: &'static str,");
    }
    if needs_idx {
        let _ = writeln!(out, "    __locale_idx: usize,");
    }
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);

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
                "    pub const fn for_locale(locale: {crate_path}::Locale) -> Self {{"
            );
            let _ = writeln!(out, "        match locale {{");
            for (idx, loc) in locales.iter().enumerate() {
                let variant = builtin_variant(&loc.tag).unwrap_or("EnUs");
                let _ = writeln!(
                    out,
                    "            {crate_path}::Locale::{variant} => Self {{"
                );
                for (key, ident, _) in &plain_keys {
                    if let Some(CatalogEntry::Plain(tpl)) = loc.entries.get(*key) {
                        let val = unescape_literal(tpl);
                        let _ = writeln!(out, "                {ident}: {val:?},");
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
                for (_, ident, tpl) in &plain_keys {
                    let val = unescape_literal(tpl);
                    let _ = writeln!(out, "                {ident}: {val:?},");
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
                let _ = if idx + 1 == locales.len() {
                    writeln!(out, "            _ => Self {{")
                } else {
                    writeln!(out, "            {idx} => Self {{")
                };
                for (key, ident, _) in &plain_keys {
                    if let Some(CatalogEntry::Plain(tpl)) = loc.entries.get(*key) {
                        let val = unescape_literal(tpl);
                        let _ = writeln!(out, "                {ident}: {val:?},");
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
    for (key, ident, base_tpl) in &fmt_keys {
        let _ = writeln!(out);
        let _ = writeln!(out, "    #[must_use]");
        let _ = write!(out, "    pub fn fmt_{ident}(&self");
        for p in &base_tpl.placeholders {
            let _ = write!(out, ", {p}: impl ::std::fmt::Display");
        }
        let _ = writeln!(out, ") -> String {{");
        let cap = estimate_template_capacity(base_tpl);
        let _ = writeln!(out, "        let mut __out = String::with_capacity({cap});");
        let _ = writeln!(out, "        match self.__locale_idx {{");
        for (idx, loc) in locales.iter().enumerate() {
            if let Some(CatalogEntry::Plain(tpl)) = loc.entries.get(*key) {
                let _ = if idx + 1 == locales.len() {
                    writeln!(out, "            _ => {{")
                } else {
                    writeln!(out, "            {idx} => {{")
                };
                emit_template_write_body(out, tpl, "                ");
                let _ = writeln!(out, "            }}");
            }
        }
        let _ = writeln!(out, "        }}");
        let _ = writeln!(out, "        __out");
        let _ = writeln!(out, "    }}");
    }

    // 生成复数词条的强类型 `fmt_<field>(&self, count: usize, ...)` 方法。
    for (key, ident, base_forms) in &plural_keys {
        let extra_params = collect_plural_extra_params(base_forms);
        let _ = writeln!(out);
        let _ = writeln!(out, "    #[must_use]");
        let _ = write!(out, "    pub fn fmt_{ident}(&self, count: usize");
        for p in &extra_params {
            let _ = write!(out, ", {p}: impl ::std::fmt::Display");
        }
        let _ = writeln!(out, ") -> String {{");
        let cap = base_forms
            .get("other")
            .map_or(32, estimate_template_capacity);
        let _ = writeln!(out, "        let mut __out = String::with_capacity({cap});");
        let _ = writeln!(out, "        match self.__locale_idx {{");
        for (idx, loc) in locales.iter().enumerate() {
            if let Some(CatalogEntry::Plural(forms)) = loc.entries.get(*key) {
                let has_zero = forms.contains_key("zero");
                let has_one = forms.contains_key("one");
                if !has_zero && !has_one {
                    if let Some(other) = forms.get("other") {
                        let _ = if idx + 1 == locales.len() {
                            writeln!(out, "            _ => {{")
                        } else {
                            writeln!(out, "            {idx} => {{")
                        };
                        emit_template_write_body(out, other, "                ");
                        let _ = writeln!(out, "            }}");
                    }
                } else {
                    let _ = if idx + 1 == locales.len() {
                        writeln!(out, "            _ => match count {{")
                    } else {
                        writeln!(out, "            {idx} => match count {{")
                    };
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

    // 生成无占位符纯文本词条的受控键查表方法（缺失严格返回 None，绝不静默回退原键名）。
    let _ = writeln!(out);
    let _ = writeln!(out, "    #[must_use]");
    let _ = writeln!(
        out,
        "    pub fn lookup_plain(&self, key: &str) -> Option<&'static str> {{"
    );
    let _ = writeln!(out, "        match key {{");
    for (key, ident, _) in &plain_keys {
        let _ = writeln!(out, "            {key:?} => Some(self.{ident}),");
    }
    let _ = writeln!(out, "            _ => None,");
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "    }}");

    let _ = writeln!(out, "}}");
    emit_i18n_catalog_trait_impl(out, name, crate_path, base, locales);
    Ok(std::mem::take(out))
}

/// 为生成的词典结构体实现 `{crate_path}::I18nCatalog`，暴露编译期语种/键清单与非静默查表。
fn emit_i18n_catalog_trait_impl(
    out: &mut String,
    name: &str,
    crate_path: &str,
    base: &LoadedLocale,
    locales: &[LoadedLocale],
) {
    let _ = writeln!(out);
    let _ = writeln!(out, "impl {crate_path}::I18nCatalog for {name} {{");
    let _ = write!(out, "    const LOCALES: &'static [&'static str] = &[");
    for (idx, loc) in locales.iter().enumerate() {
        if idx > 0 {
            let _ = write!(out, ", ");
        }
        let _ = write!(out, "{:?}", loc.tag);
    }
    let _ = writeln!(out, "];");

    let _ = write!(out, "    const KEYS: &'static [&'static str] = &[");
    for (idx, key) in base.entries.keys().enumerate() {
        if idx > 0 {
            let _ = write!(out, ", ");
        }
        let _ = write!(out, "{key:?}");
    }
    let _ = writeln!(out, "];");

    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "    fn lookup_plain(&self, key: &str) -> Option<&str> {{"
    );
    let _ = writeln!(out, "        Self::lookup_plain(self, key)");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");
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

    let key_idents: Vec<(&String, String, &CatalogEntry)> = base
        .entries
        .iter()
        .map(|(key, entry)| (key, to_ident(key), entry))
        .collect();

    let _ = writeln!(out, "#[derive(Clone, Debug, PartialEq, Eq)]");
    let _ = writeln!(out, "pub struct {name} {{");
    for (_, ident, entry) in &key_idents {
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
        let _ = writeln!(out, "                    let mut closed = false;");
        let _ = writeln!(out, "                    for inner in chars.by_ref() {{");
        let _ = writeln!(out, "                        if inner == '}}' {{");
        let _ = writeln!(out, "                            closed = true;");
        let _ = writeln!(out, "                            break;");
        let _ = writeln!(out, "                        }}");
        let _ = writeln!(out, "                        name.push(inner);");
        let _ = writeln!(out, "                    }}");
        let _ = writeln!(out, "                    if !closed {{");
        let _ = writeln!(out, "                        out.push('{{');");
        let _ = writeln!(out, "                        out.push_str(&name);");
        let _ = writeln!(
            out,
            "                    }} else if let Some((_, val)) = args.iter().find(|(k, _)| *k == name) {{"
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
        for (key, ident, base_entry) in &key_idents {
            let loc_entry = loc.entries.get(*key).unwrap_or(base_entry);
            match loc_entry {
                CatalogEntry::Plain(tpl) => {
                    if tpl.placeholders.is_empty() {
                        let val = unescape_literal(tpl);
                        let _ = writeln!(
                            out,
                            "{indent}    {ident}: ::std::borrow::Cow::Borrowed({val:?}),"
                        );
                    } else {
                        let _ = writeln!(
                            out,
                            "{indent}    {ident}: ::std::borrow::Cow::Borrowed({:?}),",
                            tpl.raw
                        );
                    }
                }
                CatalogEntry::Plural(forms) => {
                    if let Some(zero) = forms.get("zero") {
                        let _ = writeln!(
                            out,
                            "{indent}    {ident}_zero: Some(::std::borrow::Cow::Borrowed({:?})),",
                            zero.raw
                        );
                    } else {
                        let _ = writeln!(out, "{indent}    {ident}_zero: None,");
                    }
                    if let Some(one) = forms.get("one") {
                        let _ = writeln!(
                            out,
                            "{indent}    {ident}_one: Some(::std::borrow::Cow::Borrowed({:?})),",
                            one.raw
                        );
                    } else {
                        let _ = writeln!(out, "{indent}    {ident}_one: None,");
                    }
                    if let Some(other) = forms.get("other") {
                        let _ = writeln!(
                            out,
                            "{indent}    {ident}_other: ::std::borrow::Cow::Borrowed({:?}),",
                            other.raw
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
    for (_, ident, entry) in &key_idents {
        match entry {
            CatalogEntry::Plain(tpl) if !tpl.placeholders.is_empty() => {
                let _ = writeln!(out);
                let _ = writeln!(out, "    #[must_use]");
                let _ = write!(out, "    pub fn fmt_{ident}(&self");
                for p in &tpl.placeholders {
                    let _ = write!(out, ", {p}: impl ::std::fmt::Display");
                }
                let _ = writeln!(out, ") -> String {{");
                let _ = write!(
                    out,
                    "        __unbound_i18n_fmt_cow(self.{ident}.as_ref(), &["
                );
                for (idx, p) in tpl.placeholders.iter().enumerate() {
                    if idx > 0 {
                        let _ = write!(out, ", ");
                    }
                    let _ = write!(out, "({p:?}, &{p})");
                }
                let _ = writeln!(out, "])");
                let _ = writeln!(out, "    }}");
            }
            CatalogEntry::Plural(forms) => {
                let extra_params = collect_plural_extra_params(forms);
                let _ = writeln!(out);
                let _ = writeln!(out, "    #[must_use]");
                let _ = write!(out, "    pub fn fmt_{ident}(&self, count: usize");
                for p in &extra_params {
                    let _ = write!(out, ", {p}: impl ::std::fmt::Display");
                }
                let _ = writeln!(out, ") -> String {{");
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
                let _ = write!(
                    out,
                    "        __unbound_i18n_fmt_cow(tpl, &[(\"count\", &count)"
                );
                for p in &extra_params {
                    let _ = write!(out, ", ({p:?}, &{p})");
                }
                let _ = writeln!(out, "])");
                let _ = writeln!(out, "    }}");
            }
            _ => {}
        }
    }

    // 生成无占位符纯文本词条的受控键查表方法（尊重 Cow 覆写，缺失严格返回 None）。
    let _ = writeln!(out);
    let _ = writeln!(out, "    #[must_use]");
    let _ = writeln!(
        out,
        "    pub fn lookup_plain(&self, key: &str) -> Option<&str> {{"
    );
    let _ = writeln!(out, "        match key {{");
    for (key, ident, entry) in &key_idents {
        if let CatalogEntry::Plain(tpl) = entry
            && tpl.placeholders.is_empty()
        {
            let _ = writeln!(out, "            {key:?} => Some(self.{ident}.as_ref()),");
        }
    }
    let _ = writeln!(out, "            _ => None,");
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "    }}");

    let _ = writeln!(out, "}}");
    emit_i18n_catalog_trait_impl(out, name, crate_path, base, locales);
    Ok(std::mem::take(out))
}
