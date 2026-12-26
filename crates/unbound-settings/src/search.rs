use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::sync::OnceLock;

use unbound_app::i18n::Locale;
use unbound_app::prompt_decisions::{PROMPT_ID_WINDOW_CLOSE, PromptDescriptor};
use unbound_settings_core::{
    PinyinMatcher, PinyinSearchConfig, SettingDefinition, SettingSchemaRegistry, SettingSurface,
    SettingsStore, ShuangpinScheme as CoreShuangpinScheme,
};
use unbound_text::search::{SearchConfig, SearchField, SearchMatcher};

use super::event::SettingsViewState;
use super::i18n::LocalizedText;
use super::install_artifacts::InstallArtifactDescriptor;
use super::module::{
    BuiltinSettingsModule, SettingsItemMeta, SettingsModuleId, SettingsModuleKind,
    SettingsRegistry, builtin_module_descriptor_ref,
};

pub const MAX_SEARCH_QUERY_CHARS: usize = 128;

pub const MAX_SEARCH_QUERY_TOKENS: usize = 16;

fn builtin_schema_defaults() -> &'static SettingSchemaRegistry {
    static DEFAULTS: OnceLock<SettingSchemaRegistry> = OnceLock::new();
    DEFAULTS.get_or_init(SettingSchemaRegistry::with_builtin_defaults)
}

fn sanitize_search_query(query: &str) -> Cow<'_, str> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Cow::Borrowed("");
    }
    let has_control = trimmed.chars().any(char::is_control);
    let char_count = trimmed.chars().count();
    let token_count = trimmed.split_whitespace().count();
    if !has_control
        && char_count <= MAX_SEARCH_QUERY_CHARS
        && token_count <= MAX_SEARCH_QUERY_TOKENS
    {
        return Cow::Borrowed(trimmed);
    }

    let mut out = String::with_capacity(trimmed.len().min(MAX_SEARCH_QUERY_CHARS * 4));
    let mut emitted_chars = 0usize;
    let mut emitted_tokens = 0usize;
    let mut in_token = false;

    for ch in trimmed.chars() {
        if ch.is_control() || ch.is_whitespace() {
            in_token = false;
            continue;
        }
        if !in_token {
            if emitted_tokens >= MAX_SEARCH_QUERY_TOKENS {
                break;
            }
            if emitted_tokens > 0 {
                if emitted_chars + 1 >= MAX_SEARCH_QUERY_CHARS {
                    break;
                }
                out.push(' ');
                emitted_chars += 1;
            }
            emitted_tokens += 1;
            in_token = true;
        }
        if emitted_chars >= MAX_SEARCH_QUERY_CHARS {
            break;
        }
        out.push(ch);
        emitted_chars += 1;
    }

    if out.is_empty() {
        Cow::Borrowed("")
    } else {
        Cow::Owned(out)
    }
}

fn contains_ascii_case_insensitive(haystack: &str, needle_lower_ascii: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle_lower_ascii.as_bytes();
    if n.is_empty() {
        return true;
    }
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len())
        .any(|window| window.eq_ignore_ascii_case(n))
}

fn starts_with_ascii_case_insensitive(haystack: &str, needle_lower_ascii: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle_lower_ascii.as_bytes();
    h.len() >= n.len() && h[..n.len()].eq_ignore_ascii_case(n)
}

fn compute_title_bonus<'a>(
    candidates: impl IntoIterator<Item = &'a str>,
    full_query_lower: &str,
) -> u32 {
    let query_is_ascii = full_query_lower.is_ascii();
    let mut best_title_bonus = 0u32;
    for candidate in candidates {
        if query_is_ascii && candidate.is_ascii() {
            if candidate.eq_ignore_ascii_case(full_query_lower) {
                return BONUS_FULL_QUERY_TITLE_EXACT;
            } else if starts_with_ascii_case_insensitive(candidate, full_query_lower) {
                best_title_bonus = best_title_bonus.max(BONUS_FULL_QUERY_TITLE_PREFIX);
            } else if contains_ascii_case_insensitive(candidate, full_query_lower) {
                best_title_bonus = best_title_bonus.max(BONUS_FULL_QUERY_TITLE_CONTAINS);
            }
        } else {
            let lower = candidate.to_lowercase();
            if lower == full_query_lower {
                return BONUS_FULL_QUERY_TITLE_EXACT;
            } else if lower.starts_with(full_query_lower) {
                best_title_bonus = best_title_bonus.max(BONUS_FULL_QUERY_TITLE_PREFIX);
            } else if lower.contains(full_query_lower) {
                best_title_bonus = best_title_bonus.max(BONUS_FULL_QUERY_TITLE_CONTAINS);
            }
        }
    }
    best_title_bonus
}

const WEIGHT_TITLE_PRIMARY: u32 = 120;
const WEIGHT_TITLE_ALT: u32 = 110;
const WEIGHT_KEYWORD: u32 = 60;
const WEIGHT_DESC_PRIMARY: u32 = 35;
const WEIGHT_DESC_ALT: u32 = 28;
const WEIGHT_MODULE_TITLE_PRIMARY: u32 = 22;
const WEIGHT_MODULE_TITLE_ALT: u32 = 20;
const WEIGHT_ITEM_ID: u32 = 15;
const BONUS_FULL_QUERY_TITLE_EXACT: u32 = 80_000;
const BONUS_FULL_QUERY_TITLE_PREFIX: u32 = 40_000;
const BONUS_FULL_QUERY_TITLE_CONTAINS: u32 = 20_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsSearchHit {
    pub module_id: SettingsModuleId,
    pub subpage_id: Option<String>,
    pub section_id: Option<String>,
    pub surface: SettingSurface,
    pub item_id: String,
    pub title: String,
    pub description: String,
    pub module_title: String,
    pub score: u32,
}

#[derive(Copy, Clone, Debug, Default)]
pub struct SettingsSearchIndex;

struct SearchQueryContext<'a> {
    locale: Locale,
    trimmed_query: &'a str,
    full_query_lower: String,
    primary_matcher: SearchMatcher,
    fuzzy_matcher: Option<SearchMatcher>,
    core_pinyin_matcher: Option<PinyinMatcher>,
}

#[must_use]
pub const fn locale_to_bcp47(locale: Locale) -> &'static str {
    match locale {
        Locale::EnUs => "en-US",
        Locale::ZhCn => "zh-CN",
        Locale::ZhTw => "zh-TW",
        Locale::JaJp => "ja-JP",
        Locale::KoKr => "ko-KR",
        Locale::DeDe => "de-DE",
        Locale::FrFr => "fr-FR",
    }
}

#[must_use]
pub fn pinyin_config_from_store(store: &SettingsStore) -> PinyinSearchConfig {
    let sec = &store.builtin().input_and_search;
    PinyinSearchConfig {
        enable_quanpin: sec.search_quanpin_enabled,
        enable_shuangpin: sec.search_shuangpin_enabled,
        shuangpin_scheme: sec.search_shuangpin_scheme,
        enable_initials: sec.search_initials_enabled,
    }
}

pub const fn core_shuangpin_to_text(
    scheme: CoreShuangpinScheme,
) -> unbound_text::pinyin::ShuangpinScheme {
    match scheme {
        CoreShuangpinScheme::Microsoft => unbound_text::pinyin::ShuangpinScheme::Microsoft,
        CoreShuangpinScheme::Xiaohe => unbound_text::pinyin::ShuangpinScheme::Xiaohe,
        CoreShuangpinScheme::Ziranma => unbound_text::pinyin::ShuangpinScheme::Natural,
        CoreShuangpinScheme::Sogou => unbound_text::pinyin::ShuangpinScheme::Sogou,
        CoreShuangpinScheme::SmartAbc => unbound_text::pinyin::ShuangpinScheme::SmartAbc,
        CoreShuangpinScheme::Ziguang => unbound_text::pinyin::ShuangpinScheme::Ziguang,
    }
}

pub(crate) fn resolve_module_id_from_str(module_id: &str) -> SettingsModuleId {
    if let Some(builtin) = BuiltinSettingsModule::ALL
        .into_iter()
        .find(|m| m.id() == module_id)
    {
        SettingsModuleId::Builtin(builtin)
    } else {
        SettingsModuleId::Custom(module_id.to_owned())
    }
}

impl SettingsSearchIndex {
    #[must_use]
    pub fn search(
        registry: &SettingsRegistry,
        query: &str,
        locale: Locale,
        max_results: usize,
    ) -> Vec<SettingsSearchHit> {
        Self::search_with_config(registry, query, locale, max_results, SearchConfig::new())
    }

    #[must_use]
    pub fn search_with_config(
        registry: &SettingsRegistry,
        query: &str,
        locale: Locale,
        max_results: usize,
        config: SearchConfig,
    ) -> Vec<SettingsSearchHit> {
        Self::search_internal(
            registry,
            None,
            None,
            query,
            locale,
            max_results,
            config,
            None,
        )
    }

    #[must_use]
    pub fn search_for_state(
        registry: &SettingsRegistry,
        state: &SettingsViewState,
        query: &str,
        locale: Locale,
        max_results: usize,
    ) -> Vec<SettingsSearchHit> {
        Self::search_for_state_with_config(
            registry,
            state,
            query,
            locale,
            max_results,
            SearchConfig::new(),
        )
    }

    #[must_use]
    pub fn search_for_state_with_config(
        registry: &SettingsRegistry,
        state: &SettingsViewState,
        query: &str,
        locale: Locale,
        max_results: usize,
        config: SearchConfig,
    ) -> Vec<SettingsSearchHit> {
        Self::search_internal(
            registry,
            None,
            Some(state),
            query,
            locale,
            max_results,
            config,
            None,
        )
    }

    #[must_use]
    pub fn search_with_store(
        registry: &SettingsRegistry,
        store: &SettingsStore,
        state: Option<&SettingsViewState>,
        query: &str,
        locale: Locale,
        max_results: usize,
    ) -> Vec<SettingsSearchHit> {
        let pinyin_cfg = pinyin_config_from_store(store);
        Self::search_with_pinyin_config(
            registry,
            store,
            state,
            query,
            locale,
            max_results,
            pinyin_cfg,
        )
    }

    #[must_use]
    pub fn search_with_pinyin_config(
        registry: &SettingsRegistry,
        store: &SettingsStore,
        state: Option<&SettingsViewState>,
        query: &str,
        locale: Locale,
        max_results: usize,
        pinyin_config: PinyinSearchConfig,
    ) -> Vec<SettingsSearchHit> {
        let text_pinyin = unbound_text::pinyin::PinyinConfig::new()
            .with_scheme(core_shuangpin_to_text(pinyin_config.shuangpin_scheme));
        let cfg = SearchConfig::new().with_pinyin_config(text_pinyin);
        Self::search_internal(
            registry,
            Some(store),
            state,
            query,
            locale,
            max_results,
            cfg,
            Some(pinyin_config),
        )
    }

    #[must_use]
    pub fn search_with_shuangpin_scheme(
        registry: &SettingsRegistry,
        store: &SettingsStore,
        state: Option<&SettingsViewState>,
        query: &str,
        locale: Locale,
        max_results: usize,
        scheme: CoreShuangpinScheme,
    ) -> Vec<SettingsSearchHit> {
        let pinyin_config = PinyinSearchConfig {
            enable_quanpin: true,
            enable_shuangpin: true,
            shuangpin_scheme: scheme,
            enable_initials: true,
        };
        Self::search_with_pinyin_config(
            registry,
            store,
            state,
            query,
            locale,
            max_results,
            pinyin_config,
        )
    }

    #[must_use]
    pub fn search_definitions(
        schema: &SettingSchemaRegistry,
        query: &str,
        locale: Locale,
        max_results: usize,
        pinyin_config: PinyinSearchConfig,
    ) -> Vec<SettingsSearchHit> {
        if max_results == 0 {
            return Vec::new();
        }
        let sanitized = sanitize_search_query(query);
        let trimmed = sanitized.as_ref();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let full_query_lower = trimmed.to_lowercase();
        let matcher = PinyinMatcher::new(pinyin_config);
        let mut scored: Vec<(usize, SettingsSearchHit)> = Vec::new();
        for (idx, def) in schema.iter().enumerate() {
            if let Some(hit) =
                score_definition(def, None, locale, trimmed, &full_query_lower, &matcher)
            {
                scored.push((idx, hit));
            }
        }
        scored.sort_by(|a, b| b.1.score.cmp(&a.1.score).then_with(|| a.0.cmp(&b.0)));
        scored.truncate(max_results);
        scored.into_iter().map(|(_, hit)| hit).collect()
    }

    #[expect(clippy::too_many_arguments)]
    fn search_internal(
        registry: &SettingsRegistry,
        store: Option<&SettingsStore>,
        state: Option<&SettingsViewState>,
        query: &str,
        locale: Locale,
        max_results: usize,
        config: SearchConfig,
        core_pinyin: Option<PinyinSearchConfig>,
    ) -> Vec<SettingsSearchHit> {
        if !registry.search_enabled() || max_results == 0 {
            return Vec::new();
        }
        let sanitized = sanitize_search_query(query);
        let trimmed = sanitized.as_ref();
        if trimmed.is_empty() {
            return Vec::new();
        }

        let core_pinyin_matcher = core_pinyin.map(PinyinMatcher::new);
        let ctx = SearchQueryContext {
            locale,
            trimmed_query: trimmed,
            full_query_lower: trimmed.to_lowercase(),
            primary_matcher: SearchMatcher::with_config(
                config.with_enable_fuzzy_subsequence(false),
            ),
            fuzzy_matcher: config
                .enable_fuzzy_subsequence
                .then(|| SearchMatcher::with_config(config)),
            core_pinyin_matcher,
        };

        let mut scored: Vec<(usize, usize, SettingsSearchHit)> = Vec::new();

        for (module_idx, module) in registry.modules().iter().enumerate() {
            if !SettingsRegistry::is_module_visible(module, state) {
                continue;
            }
            let mod_title_primary = module.title_for(locale);
            let mut next_item_idx = 0usize;

            if let SettingsModuleKind::Composite { builtins } = &module.kind {
                let explicit_ids: BTreeSet<&str> = module
                    .items
                    .iter()
                    .map(|item| item.item_id.as_str())
                    .collect();
                for (builtin_pos, &builtin) in builtins.iter().enumerate() {
                    if builtin.is_conditional()
                        && !state.is_some_and(|s| s.is_builtin_conditional_active(builtin))
                    {
                        continue;
                    }
                    let builtin_desc = builtin_module_descriptor_ref(builtin);
                    let default_subpage = if builtin_pos >= 1 {
                        Some(crate::module::composite_builtin_subpage_id(builtin))
                    } else {
                        None
                    };
                    for item in &builtin_desc.items {
                        if explicit_ids.contains(item.item_id.as_str()) {
                            continue;
                        }
                        let item_idx = next_item_idx;
                        next_item_idx += 1;
                        if let Some(score) =
                            score_item(item, &module.title, Some(&builtin_desc.title), &ctx)
                        {
                            let effective_subpage =
                                item.subpage_id.clone().or_else(|| default_subpage.clone());
                            scored.push((module_idx, item_idx, {
                                let (section_id, surface) = resolve_hit_surface(
                                    store,
                                    &item.item_id,
                                    &module.id,
                                    effective_subpage.as_deref(),
                                );
                                SettingsSearchHit {
                                    module_id: module.id.clone(),
                                    subpage_id: effective_subpage,
                                    section_id,
                                    surface,
                                    item_id: item.item_id.clone(),
                                    title: item.title_for(locale).to_owned(),
                                    description: item.description_for(locale).to_owned(),
                                    module_title: mod_title_primary.to_owned(),
                                    score,
                                }
                            }));
                        }
                    }
                }
            }

            for item in &module.items {
                let item_idx = next_item_idx;
                next_item_idx += 1;
                if let Some(score) = score_item(item, &module.title, None, &ctx) {
                    scored.push((module_idx, item_idx, {
                        let (section_id, surface) = resolve_hit_surface(
                            store,
                            &item.item_id,
                            &module.id,
                            item.subpage_id.as_deref(),
                        );
                        SettingsSearchHit {
                            module_id: module.id.clone(),
                            subpage_id: item.subpage_id.clone(),
                            section_id,
                            surface,
                            item_id: item.item_id.clone(),
                            title: item.title_for(locale).to_owned(),
                            description: item.description_for(locale).to_owned(),
                            module_title: mod_title_primary.to_owned(),
                            score,
                        }
                    }));
                }
            }

            if module
                .kind
                .contains_builtin(BuiltinSettingsModule::PromptsAndBehavior)
            {
                let extra_mod_title = matches!(module.kind, SettingsModuleKind::Composite { .. })
                    .then(|| {
                        &builtin_module_descriptor_ref(BuiltinSettingsModule::PromptsAndBehavior)
                            .title
                    });
                for desc in registry.prompt_decisions().descriptors() {
                    if desc.prompt_id == PROMPT_ID_WINDOW_CLOSE {
                        continue;
                    }
                    let item_idx = next_item_idx;
                    next_item_idx += 1;
                    let meta = prompt_descriptor_to_item_meta(desc, module.id.clone());
                    if let Some(score) = score_item(&meta, &module.title, extra_mod_title, &ctx) {
                        scored.push((module_idx, item_idx, {
                            let (section_id, surface) = resolve_hit_surface(
                                store,
                                &meta.item_id,
                                &meta.module_id,
                                meta.subpage_id.as_deref(),
                            );
                            SettingsSearchHit {
                                module_id: meta.module_id,
                                subpage_id: meta.subpage_id,
                                section_id,
                                surface,
                                item_id: meta.item_id,
                                title: desc.title_for(locale).to_owned(),
                                description: desc.description_for(locale).to_owned(),
                                module_title: mod_title_primary.to_owned(),
                                score,
                            }
                        }));
                    }
                }
            }

            if module
                .kind
                .contains_builtin(BuiltinSettingsModule::Installation)
                && let Some(active_state) = state
                && active_state.install_artifacts.is_available()
            {
                let extra_mod_title = matches!(module.kind, SettingsModuleKind::Composite { .. })
                    .then(|| {
                        &builtin_module_descriptor_ref(BuiltinSettingsModule::Installation).title
                    });
                for artifact in &active_state.install_artifacts.artifacts {
                    let item_idx = next_item_idx;
                    next_item_idx += 1;
                    let meta = install_artifact_to_item_meta(artifact, module.id.clone());
                    if let Some(score) = score_item(&meta, &module.title, extra_mod_title, &ctx) {
                        scored.push((module_idx, item_idx, {
                            let (section_id, surface) = resolve_hit_surface(
                                store,
                                &meta.item_id,
                                &meta.module_id,
                                meta.subpage_id.as_deref(),
                            );
                            SettingsSearchHit {
                                module_id: meta.module_id,
                                subpage_id: meta.subpage_id,
                                section_id,
                                surface,
                                item_id: meta.item_id,
                                title: artifact.resolved_label(locale).to_owned(),
                                description: artifact.resolved_description(locale).to_owned(),
                                module_title: mod_title_primary.to_owned(),
                                score,
                            }
                        }));
                    }
                }
            }
        }

        if let Some(active_store) = store {
            let existing_ids: HashSet<&str> =
                scored.iter().map(|(_, _, h)| h.item_id.as_str()).collect();
            let matcher = ctx
                .core_pinyin_matcher
                .unwrap_or_else(|| PinyinMatcher::new(pinyin_config_from_store(active_store)));
            let builtin_defaults = builtin_schema_defaults();
            let base_module_idx = registry.modules().len();
            let mut extra_hits: Vec<(usize, usize, SettingsSearchHit)> = Vec::new();
            for (def_idx, def) in active_store.schema().iter().enumerate() {
                if existing_ids.contains(def.id.as_str()) {
                    continue;
                }
                if let SettingSurface::SettingsPage { module_id, .. } = &def.surface {
                    let builtin = BuiltinSettingsModule::from_id(module_id);
                    let module_visible = registry.modules().iter().any(|m| {
                        if !SettingsRegistry::is_module_visible(m, state) {
                            return false;
                        }
                        if m.id.id_str() == module_id {
                            return true;
                        }
                        if let Some(b) = builtin {
                            if b.is_conditional()
                                && !state.is_some_and(|st| st.is_builtin_conditional_active(b))
                            {
                                return false;
                            }
                            return m.kind.contains_builtin(b);
                        }
                        false
                    });
                    if !module_visible {
                        continue;
                    }
                    if let Some(b) = builtin
                        && !builtin_module_descriptor_ref(b).items.is_empty()
                        && builtin_defaults.get(&def.id).is_some()
                    {
                        continue;
                    }
                }
                if let Some(hit) = score_definition(
                    def,
                    Some(registry),
                    locale,
                    trimmed,
                    ctx.full_query_lower.as_str(),
                    &matcher,
                ) {
                    extra_hits.push((base_module_idx, def_idx, hit));
                }
            }
            drop(existing_ids);
            scored.extend(extra_hits);
        }

        scored.sort_by(|a, b| {
            b.2.score
                .cmp(&a.2.score)
                .then_with(|| a.0.cmp(&b.0))
                .then_with(|| a.1.cmp(&b.1))
        });
        scored.truncate(max_results);
        scored.into_iter().map(|(_, _, hit)| hit).collect()
    }
}

fn install_artifact_to_item_meta(
    artifact: &InstallArtifactDescriptor,
    module_id: SettingsModuleId,
) -> SettingsItemMeta {
    let mut keywords = Vec::new();
    keywords.push(artifact.id.clone());
    if let Some(key) = &artifact.builtin_i18n_key {
        keywords.push(key.clone());
    }
    for text in artifact.label.all_texts() {
        if !text.is_empty() {
            keywords.push(text.to_owned());
        }
    }
    for text in artifact.description.all_texts() {
        if !text.is_empty() {
            keywords.push(text.to_owned());
        }
    }
    SettingsItemMeta {
        item_id: format!("installation.artifact.{}", artifact.id),
        module_id,
        subpage_id: None,
        title: artifact.effective_localized_label(),
        description: artifact.effective_localized_description(),
        keywords,
    }
}

fn prompt_descriptor_to_item_meta(
    desc: &PromptDescriptor,
    module_id: SettingsModuleId,
) -> SettingsItemMeta {
    let mut keywords = desc.keywords.clone();
    keywords.push(desc.prompt_id.clone());
    for opt in &desc.actions {
        keywords.push(opt.action_id.clone());
        keywords.push(opt.label_en.clone());
        keywords.push(opt.label_zh.clone());
    }
    SettingsItemMeta {
        item_id: format!("prompts_and_behavior.decision.{}", desc.prompt_id),
        module_id,
        subpage_id: None,
        title: LocalizedText::new(desc.title_en.clone())
            .with_translation("zh-CN", desc.title_zh.clone()),
        description: LocalizedText::new(desc.description_en.clone())
            .with_translation("zh-CN", desc.description_zh.clone()),
        keywords,
    }
}

fn score_item(
    item: &SettingsItemMeta,
    module_title: &LocalizedText,
    extra_module_title: Option<&LocalizedText>,
    ctx: &SearchQueryContext<'_>,
) -> Option<u32> {
    let title_primary = item.title_for(ctx.locale);
    let desc_primary = item.description_for(ctx.locale);
    let mod_title_primary = module_title.resolve(ctx.locale);

    let mut fields = Vec::with_capacity(16 + item.keywords.len());
    fields.push(SearchField::new(title_primary, WEIGHT_TITLE_PRIMARY));
    for alt in item.title.all_texts() {
        if alt != title_primary {
            fields.push(SearchField::new(alt, WEIGHT_TITLE_ALT));
        }
    }
    for kw in &item.keywords {
        fields.push(SearchField::new(kw.as_str(), WEIGHT_KEYWORD));
    }
    fields.push(SearchField::new(
        mod_title_primary,
        WEIGHT_MODULE_TITLE_PRIMARY,
    ));
    for alt in module_title.all_texts() {
        if alt != mod_title_primary {
            fields.push(SearchField::new(alt, WEIGHT_MODULE_TITLE_ALT));
        }
    }
    if let Some(extra) = extra_module_title {
        for alt in extra.all_texts() {
            if alt != mod_title_primary {
                fields.push(SearchField::new(alt, WEIGHT_MODULE_TITLE_ALT));
            }
        }
    }
    fields.push(SearchField::new(item.item_id.as_str(), WEIGHT_ITEM_ID));
    let short_fields_len = fields.len();
    fields.push(SearchField::new(desc_primary, WEIGHT_DESC_PRIMARY));
    for alt in item.description.all_texts() {
        if alt != desc_primary {
            fields.push(SearchField::new(alt, WEIGHT_DESC_ALT));
        }
    }

    let base_score = ctx
        .primary_matcher
        .match_fields(&fields, ctx.trimmed_query)
        .or_else(|| {
            ctx.fuzzy_matcher
                .as_ref()?
                .match_fields(&fields[..short_fields_len], ctx.trimmed_query)
        })
        .map(|outcome| outcome.score)
        .or_else(|| {
            let pinyin = ctx.core_pinyin_matcher.as_ref()?;
            score_fields_with_core_pinyin(&fields, ctx.trimmed_query, pinyin)
        })?;

    let mut total_score = base_score;

    let best_title_bonus =
        compute_title_bonus(item.title.all_texts(), ctx.full_query_lower.as_str());
    total_score = total_score.saturating_add(best_title_bonus);

    Some(total_score)
}

fn resolve_hit_surface(
    store: Option<&SettingsStore>,
    item_id: &str,
    module_id: &SettingsModuleId,
    subpage_id: Option<&str>,
) -> (Option<String>, SettingSurface) {
    if let Some(def) = store.and_then(|s| s.schema().get(item_id)) {
        let section_id = match &def.surface {
            SettingSurface::SettingsPage { section_id, .. } => section_id.clone(),
            SettingSurface::ExternalPopup { .. } => None,
        };
        return (section_id, def.surface.clone());
    }
    (
        None,
        SettingSurface::SettingsPage {
            module_id: module_id.id_str().to_owned(),
            section_id: None,
            subpage_id: subpage_id.map(str::to_owned),
        },
    )
}

fn score_fields_with_core_pinyin(
    fields: &[SearchField<'_>],
    query: &str,
    matcher: &PinyinMatcher,
) -> Option<u32> {
    let mut has_token = false;
    let mut sum = 0u32;
    for token in query.split_whitespace().take(MAX_SEARCH_QUERY_TOKENS) {
        has_token = true;
        let mut best_token_score = 0u32;
        for field in fields {
            if let Some(res) = matcher.match_text(field.text, token) {
                let weighted = res.score.saturating_mul(field.weight);
                best_token_score = best_token_score.max(weighted);
            }
        }
        if best_token_score == 0 {
            return None;
        }
        sum = sum.saturating_add(best_token_score);
    }
    has_token.then_some(sum)
}

fn score_definition(
    def: &SettingDefinition,
    registry: Option<&SettingsRegistry>,
    locale: Locale,
    query: &str,
    full_query_lower: &str,
    matcher: &PinyinMatcher,
) -> Option<SettingsSearchHit> {
    let bcp47 = locale_to_bcp47(locale);
    let title_primary = def.title.resolve_tag(bcp47);
    let desc_primary = def.description.resolve_tag(bcp47);

    let module_title_str: &str = match &def.surface {
        SettingSurface::SettingsPage { module_id, .. } => registry
            .and_then(|reg| reg.modules().iter().find(|m| m.id.id_str() == module_id))
            .map(|m| m.title_for(locale))
            .unwrap_or(module_id.as_str()),
        SettingSurface::ExternalPopup { surface_id, label } => {
            let popup_title = label.resolve_tag(bcp47);
            if popup_title.is_empty() {
                surface_id.as_str()
            } else {
                popup_title
            }
        }
    };

    let mut fields = Vec::with_capacity(12 + def.search_aliases.len() * 2);
    fields.push(SearchField::new(title_primary, WEIGHT_TITLE_PRIMARY));
    for alt in def.title.all_texts() {
        if alt != title_primary {
            fields.push(SearchField::new(alt, WEIGHT_TITLE_ALT));
        }
    }
    for alias in &def.search_aliases {
        for text in alias.all_texts() {
            fields.push(SearchField::new(text, WEIGHT_KEYWORD));
        }
    }
    fields.push(SearchField::new(
        module_title_str,
        WEIGHT_MODULE_TITLE_PRIMARY,
    ));
    if let SettingSurface::ExternalPopup { surface_id, label } = &def.surface {
        fields.push(SearchField::new(surface_id.as_str(), WEIGHT_KEYWORD));
        for alt in label.all_texts() {
            if alt != module_title_str {
                fields.push(SearchField::new(alt, WEIGHT_MODULE_TITLE_ALT));
            }
        }
    }
    fields.push(SearchField::new(def.id.as_str(), WEIGHT_ITEM_ID));
    fields.push(SearchField::new(desc_primary, WEIGHT_DESC_PRIMARY));
    for alt in def.description.all_texts() {
        if alt != desc_primary {
            fields.push(SearchField::new(alt, WEIGHT_DESC_ALT));
        }
    }

    let mut total_score = score_fields_with_core_pinyin(&fields, query, matcher)?;
    let best_title_bonus = compute_title_bonus(def.title.all_texts(), full_query_lower);
    total_score = total_score.saturating_add(best_title_bonus);

    let (module_id, subpage_id, section_id) = match &def.surface {
        SettingSurface::SettingsPage {
            module_id,
            section_id,
            subpage_id,
        } => (
            resolve_module_id_from_str(module_id),
            subpage_id.clone(),
            section_id.clone(),
        ),
        SettingSurface::ExternalPopup { surface_id, .. } => {
            (SettingsModuleId::Custom(surface_id.clone()), None, None)
        }
    };

    Some(SettingsSearchHit {
        module_id,
        subpage_id,
        section_id,
        surface: def.surface.clone(),
        item_id: def.id.clone(),
        title: title_primary.to_owned(),
        description: desc_primary.to_owned(),
        module_title: module_title_str.to_owned(),
        score: total_score,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use unbound_app::i18n::Locale;
    use unbound_text::pinyin::{
        PinyinConfig, ShuangpinScheme, global_pinyin_config, global_pinyin_epoch,
        set_global_pinyin_config, set_global_shuangpin_scheme,
    };
    use unbound_text::search::SearchConfig;

    use super::SettingsSearchIndex;
    use crate::i18n::LocalizedText;
    use crate::module::{
        BuiltinSettingsModule, SettingsItemMeta, SettingsModuleId, SettingsRegistry,
    };

    static GLOBAL_PINYIN_LOCK: Mutex<()> = Mutex::new(());

    struct GlobalPinyinGuard {
        prev: PinyinConfig,
    }

    impl GlobalPinyinGuard {
        fn new() -> Self {
            Self {
                prev: global_pinyin_config(),
            }
        }
    }

    impl Drop for GlobalPinyinGuard {
        fn drop(&mut self) {
            set_global_pinyin_config(self.prev);
        }
    }

    #[test]
    fn full_pinyin_initials_and_exact_ranking_match_chinese_settings() {
        let registry = SettingsRegistry::with_default_modules();

        let direct = SettingsSearchIndex::search(&registry, "应用主题", Locale::ZhCn, 10); // lang-ok: 中文拼音检索测试样本
        let full_py = SettingsSearchIndex::search(&registry, "yingyongzhuti", Locale::ZhCn, 10);
        let initials = SettingsSearchIndex::search(&registry, "yyzt", Locale::ZhCn, 10);

        assert!(!direct.is_empty());
        assert!(!full_py.is_empty());
        assert!(!initials.is_empty());
        assert_eq!(direct[0].item_id, "appearance.theme");
        assert_eq!(full_py[0].item_id, "appearance.theme");
        assert_eq!(initials[0].item_id, "appearance.theme");
        assert!(
            direct[0].score > full_py[0].score,
            "exact Chinese match ({}) must rank above full pinyin ({})",
            direct[0].score,
            full_py[0].score
        );
        assert!(
            full_py[0].score > initials[0].score,
            "full pinyin ({}) must rank above pinyin initials ({})",
            full_py[0].score,
            initials[0].score
        );

        let cross_locale =
            SettingsSearchIndex::search(&registry, "biaomiancaizhi", Locale::EnUs, 10);
        assert!(!cross_locale.is_empty());
        assert_eq!(cross_locale[0].item_id, "appearance.surface_style");

        let cross_initials = SettingsSearchIndex::search(&registry, "bmcz", Locale::EnUs, 10);
        assert!(!cross_initials.is_empty());
        assert_eq!(cross_initials[0].item_id, "appearance.surface_style");

        let multi_py = SettingsSearchIndex::search(&registry, "waiguan zhuti", Locale::ZhCn, 10);
        assert!(!multi_py.is_empty());
        assert_eq!(multi_py[0].item_id, "appearance.theme");

        let mixed = SettingsSearchIndex::search(&registry, "chuangkou mica", Locale::ZhCn, 10);
        assert!(!mixed.is_empty());
        assert_eq!(mixed[0].item_id, "appearance.backdrop");
    }

    #[test]
    fn all_six_shuangpin_schemes_match_chinese_settings() {
        let mut registry = SettingsRegistry::with_default_modules();
        registry.register_extra_items(
            BuiltinSettingsModule::Appearance,
            vec![SettingsItemMeta {
                item_id: "appearance.security_policy".to_owned(),
                module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
                subpage_id: None,
                title: LocalizedText::new("Security policy").with_translation("zh-CN", "安全策略"), // lang-ok: 中文拼音检索测试样本
                description: LocalizedText::new("Configure security policy presets")
                    .with_translation("zh-CN", "配置安全策略预设"), // lang-ok: 中文拼音检索测试样本
                keywords: vec!["security".to_owned(), "策略".to_owned()], // lang-ok: 中文拼音检索测试样本
            }],
        );

        for (scheme, code) in [
            (ShuangpinScheme::Xiaohe, "bnmmcdvi"),
            (ShuangpinScheme::Natural, "bcmmclvi"),
            (ShuangpinScheme::Microsoft, "bcmmclvi"),
            (ShuangpinScheme::Sogou, "bcmmclvi"),
            (ShuangpinScheme::Ziguang, "bbmfcpui"),
            (ShuangpinScheme::SmartAbc, "bzmwclai"),
        ] {
            let cfg = SearchConfig::new().with_shuangpin_scheme(scheme);
            let hits =
                SettingsSearchIndex::search_with_config(&registry, code, Locale::ZhCn, 10, cfg);
            assert!(
                hits.first()
                    .is_some_and(|h| h.item_id == "appearance.surface_style"),
                "scheme {scheme:?} code `{code}` must rank appearance.surface_style first, got: {hits:?}"
            );
        }

        for (scheme, code) in [
            (ShuangpinScheme::Xiaohe, "anqrcelt"),
            (ShuangpinScheme::Natural, "anqrcelt"),
            (ShuangpinScheme::Microsoft, "ojqrcelv"),
            (ShuangpinScheme::Sogou, "ojqrcelv"),
            (ShuangpinScheme::Ziguang, "orqlcelt"),
            (ShuangpinScheme::SmartAbc, "ojqpcelt"),
        ] {
            let cfg = SearchConfig::new().with_shuangpin_scheme(scheme);
            let hits =
                SettingsSearchIndex::search_with_config(&registry, code, Locale::ZhCn, 10, cfg);
            assert!(
                hits.first()
                    .is_some_and(|h| h.item_id == "appearance.security_policy"),
                "scheme {scheme:?} code `{code}` must rank appearance.security_policy first, got: {hits:?}"
            );
        }
    }

    #[test]
    fn switching_global_shuangpin_scheme_updates_epoch_and_results_immediately() {
        let _lock = GLOBAL_PINYIN_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _guard = GlobalPinyinGuard::new();
        let registry = SettingsRegistry::with_default_modules();

        set_global_pinyin_config(PinyinConfig::new().with_scheme(ShuangpinScheme::Xiaohe));
        let epoch_xiaohe = global_pinyin_epoch();

        let xiaohe_hits = SettingsSearchIndex::search(&registry, "ykysvuti", Locale::ZhCn, 10);
        assert_eq!(
            xiaohe_hits.first().map(|h| h.item_id.as_str()),
            Some("appearance.theme")
        );
        let stale_ziguang = SettingsSearchIndex::search(&registry, "yyyhuuti", Locale::ZhCn, 10);
        assert!(
            stale_ziguang.is_empty(),
            "Ziguang code must not match under Xiaohe scheme, got: {stale_ziguang:?}"
        );

        set_global_shuangpin_scheme(ShuangpinScheme::Ziguang);
        let epoch_ziguang = global_pinyin_epoch();
        assert!(epoch_ziguang > epoch_xiaohe);

        let ziguang_hits = SettingsSearchIndex::search(&registry, "yyyhuuti", Locale::ZhCn, 10);
        assert_eq!(
            ziguang_hits.first().map(|h| h.item_id.as_str()),
            Some("appearance.theme")
        );
        let stale_xiaohe = SettingsSearchIndex::search(&registry, "ykysvuti", Locale::ZhCn, 10);
        assert!(
            stale_xiaohe.is_empty(),
            "Xiaohe code must not match after switching global scheme to Ziguang, got: {stale_xiaohe:?}"
        );
    }

    #[test]
    fn separator_tolerance_fuzzy_subsequence_and_empty_boundaries() {
        let mut registry = SettingsRegistry::with_default_modules();

        let sep_hits = SettingsSearchIndex::search(&registry, "surfacestyle", Locale::EnUs, 10);
        assert!(
            sep_hits
                .iter()
                .any(|h| h.item_id == "appearance.surface_style"),
            "separator-stripped query should match appearance.surface_style, got: {sep_hits:?}"
        );

        let fuzzy_hits = SettingsSearchIndex::search(&registry, "apptm", Locale::EnUs, 10);
        assert!(
            fuzzy_hits.iter().any(|h| h.item_id == "appearance.theme"),
            "short-field fuzzy subsequence should match appearance.theme, got: {fuzzy_hits:?}"
        );

        assert!(SettingsSearchIndex::search(&registry, "", Locale::ZhCn, 10).is_empty());
        assert!(SettingsSearchIndex::search(&registry, "  \t\n ", Locale::EnUs, 10).is_empty());
        assert!(SettingsSearchIndex::search(&registry, "zhuti", Locale::ZhCn, 0).is_empty());
        registry.set_search_enabled(false);
        assert!(SettingsSearchIndex::search(&registry, "zhuti", Locale::ZhCn, 10).is_empty());
    }

    #[test]
    fn wave22_abnormal_search_queries_sanitized_safely() {
        use super::{MAX_SEARCH_QUERY_CHARS, MAX_SEARCH_QUERY_TOKENS, sanitize_search_query};
        use unbound_settings_core::SettingsStore;

        let registry = SettingsRegistry::with_default_modules();
        let store = SettingsStore::new();

        assert!(
            SettingsSearchIndex::search_with_store(
                &registry,
                &store,
                None,
                "\0\x07\x1b\r\n\t",
                Locale::EnUs,
                10,
            )
            .is_empty()
        );

        let cleaned = sanitize_search_query("theme\0\x1b");
        assert_eq!(cleaned.as_ref(), "theme");
        let hits = SettingsSearchIndex::search_with_store(
            &registry,
            &store,
            None,
            "theme\0\x1b",
            Locale::EnUs,
            10,
        );
        assert!(hits.iter().any(|h| h.item_id == "appearance.theme"));

        let long_utf8 = "a\u{1F600}".repeat(MAX_SEARCH_QUERY_CHARS + 50);
        let truncated = sanitize_search_query(&long_utf8);
        assert!(truncated.chars().count() <= MAX_SEARCH_QUERY_CHARS);
        let _ = SettingsSearchIndex::search_with_store(
            &registry,
            &store,
            None,
            &long_utf8,
            Locale::EnUs,
            10,
        );

        let many_tokens = vec!["theme"; MAX_SEARCH_QUERY_TOKENS * 4].join(" ");
        let capped = sanitize_search_query(&many_tokens);
        assert!(capped.split_whitespace().count() <= MAX_SEARCH_QUERY_TOKENS);
        assert!(capped.chars().count() <= MAX_SEARCH_QUERY_CHARS);
        let _ = SettingsSearchIndex::search_with_store(
            &registry,
            &store,
            None,
            &many_tokens,
            Locale::EnUs,
            10,
        );
    }

    #[test]
    fn wave22_non_finite_and_out_of_range_numeric_inputs_hardened() {
        use crate::event::{SettingsEvent, SettingsViewState, apply_event};
        use crate::state::{
            store_font_settings, store_motion_settings, store_set_font_settings,
            store_set_motion_settings,
        };
        use unbound_settings_core::SettingsStore;
        use unbound_theme::{FontSettings, MotionSettings};

        let mut store = SettingsStore::new();
        let mut view_state = SettingsViewState::default();

        for (bad_scale, expected) in [
            (f32::NAN, 1.0),
            (f32::INFINITY, 1.0),
            (f32::NEG_INFINITY, 1.0),
            (0.01, unbound_theme::MIN_FONT_SCALE),
            (99.0, unbound_theme::MAX_FONT_SCALE),
        ] {
            let font = FontSettings {
                font_scale: bad_scale,
                ..FontSettings::default()
            };
            store_set_font_settings(&mut store, &font);
            let loaded = store_font_settings(&store);
            assert!(loaded.font_scale.is_finite());
            assert!((loaded.font_scale - expected).abs() < 1e-6);
        }

        for (bad_speed, expected) in [
            (f32::NAN, 1.0),
            (f32::INFINITY, 1.0),
            (f32::NEG_INFINITY, 1.0),
            (0.0, 0.25),
            (99.0, unbound_theme::MAX_ANIMATION_SPEED),
        ] {
            let motion = MotionSettings {
                animation_speed: bad_speed,
                ..MotionSettings::default()
            };
            store_set_motion_settings(&mut store, &motion);
            let loaded = store_motion_settings(&store);
            assert!(loaded.animation_speed.is_finite());
            assert!((loaded.animation_speed - expected).abs() < 1e-6);
        }

        for (bad_mult, expected) in [
            (f32::NAN, 1.0),
            (f32::INFINITY, 1.0),
            (f32::NEG_INFINITY, 1.0),
            (-2.0, 0.25),
            (100.0, 5.0),
        ] {
            let mut section = store.builtin().input_and_search.clone();
            section.wheel_scroll_multiplier = bad_mult;
            apply_event(
                &mut store,
                &mut view_state,
                &SettingsEvent::InputAndSearchChanged(section),
            );
            let actual = store.builtin().input_and_search.wheel_scroll_multiplier;
            assert!(actual.is_finite());
            assert!((actual - expected).abs() < 1e-6);
        }

        view_state.highlighted_item_id = Some("appearance.theme".to_owned());
        view_state.arm_focus_pulse("appearance.theme");
        for bad_dt in [f32::NAN, -0.5, f32::NEG_INFINITY, f32::INFINITY] {
            let _ = view_state.tick_focus_pulse(bad_dt);
            assert_eq!(
                view_state.highlighted_item_id.as_deref(),
                Some("appearance.theme")
            );
        }
    }

    #[test]
    fn wave22_concurrent_search_and_cached_descriptors_consistency() {
        use std::sync::Arc;
        use std::thread;
        use unbound_settings_core::SettingsStore;

        let registry = Arc::new(SettingsRegistry::with_default_modules());
        let store = Arc::new(SettingsStore::new());
        let expected: Vec<String> = SettingsSearchIndex::search_with_store(
            &registry,
            &store,
            None,
            "theme",
            Locale::EnUs,
            10,
        )
        .into_iter()
        .map(|h| h.item_id)
        .collect();
        assert!(!expected.is_empty());

        let mut handles = Vec::new();
        for _ in 0..6 {
            let reg = Arc::clone(&registry);
            let st = Arc::clone(&store);
            let exp = expected.clone();
            handles.push(thread::spawn(move || {
                for _ in 0..8 {
                    let ids: Vec<String> = SettingsSearchIndex::search_with_store(
                        &reg,
                        &st,
                        None,
                        "theme",
                        Locale::EnUs,
                        10,
                    )
                    .into_iter()
                    .map(|h| h.item_id)
                    .collect();
                    assert_eq!(ids, exp);
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker thread must not panic");
        }
    }
}
