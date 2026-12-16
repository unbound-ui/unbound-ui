//! 内置全局设置搜索引擎。
//!
//! 面向 [`SettingsRegistry`] 中的全部已注册模块（内置单模块、原生复合模块与自定义扩展）及全部设置项，
//! 统一接入 [`unbound_text::search::SearchMatcher`]，提供多字段加权评分、多词空格分词 `AND` 匹配、
//! 全已注册语种兜底、全拼、6 套双拼、全拼/双拼首字母、连接符容错与短字段模糊子序列检索，
//! 并实时跟随全局拼音配置（[`unbound_text::pinyin::global_pinyin_epoch`]）变更，
//! 按相关度得分降序、再按模块注册顺序稳定返回命中结果。

use std::collections::BTreeSet;

use unbound_app::i18n::Locale;
use unbound_app::prompt_decisions::{PROMPT_ID_WINDOW_CLOSE, PromptDescriptor};
use unbound_text::search::{SearchConfig, SearchField, SearchMatcher};

use super::i18n::LocalizedText;
use super::install_artifacts::InstallArtifactDescriptor;
use super::module::{
    BuiltinSettingsModule, SettingsItemMeta, SettingsModuleId, SettingsModuleKind,
    SettingsRegistry, builtin_module_descriptor,
};
use super::state::SettingsState;

/// 标题字段权重（当前界面语种）。
const WEIGHT_TITLE_PRIMARY: u32 = 120;
/// 标题字段权重（其他已注册语种）。
const WEIGHT_TITLE_ALT: u32 = 110;
/// 多语种关键词字段权重。
const WEIGHT_KEYWORD: u32 = 60;
/// 描述字段权重（当前界面语种）。
const WEIGHT_DESC_PRIMARY: u32 = 35;
/// 描述字段权重（其他已注册语种）。
const WEIGHT_DESC_ALT: u32 = 28;
/// 模块标题字段权重（当前界面语种）。
const WEIGHT_MODULE_TITLE_PRIMARY: u32 = 22;
/// 模块标题字段权重（其他已注册语种或复合所含内置模块标题）。
const WEIGHT_MODULE_TITLE_ALT: u32 = 20;
/// 设置项稳定 ID 字段权重。
const WEIGHT_ITEM_ID: u32 = 15;
/// 完整查询短语精确命中标题的额外加分。
const BONUS_FULL_QUERY_TITLE_EXACT: u32 = 80_000;
/// 完整查询短语前缀命中标题的额外加分。
const BONUS_FULL_QUERY_TITLE_PREFIX: u32 = 40_000;
/// 完整查询短语子串命中标题的额外加分。
const BONUS_FULL_QUERY_TITLE_CONTAINS: u32 = 20_000;

/// 全局设置搜索单条命中结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsSearchHit {
    /// 命中项所属模块标识（复合模块聚合命中归属至该复合模块入口）。
    pub module_id: SettingsModuleId,
    /// 可选所属子页面标识（用于钻入跳转）。
    pub subpage_id: Option<String>,
    /// 命中设置项的稳定唯一键。
    pub item_id: String,
    /// 按当前语种解析后的设置项标题。
    pub title: String,
    /// 按当前语种解析后的设置项说明。
    pub description: String,
    /// 按当前语种解析后的所属模块标题。
    pub module_title: String,
    /// 综合相关性得分（越高越靠前）。
    pub score: u32,
}

/// 全局设置搜索引擎无状态入口。
#[derive(Copy, Clone, Debug, Default)]
pub struct SettingsSearchIndex;

/// 单次全局设置检索的查询与匹配器上下文。
struct SearchQueryContext<'a> {
    locale: Locale,
    trimmed_query: &'a str,
    full_query_lower: String,
    primary_matcher: SearchMatcher,
    fuzzy_matcher: Option<SearchMatcher>,
}

impl SettingsSearchIndex {
    /// 在 `registry` 中检索与 `query` 匹配的设置项。
    ///
    /// 规则：
    /// 1. 若 `registry.search_enabled()` 为 `false`、`max_results == 0` 或查询为空白，返回空列表；
    /// 2. 委托 [`SearchMatcher`] 执行多字段加权与空白分词 `AND` 匹配，默认实时跟随全局拼音配置
    ///    （支持中文原文、全拼、6 套双拼、首字母、连接符容错及短标识字段模糊子序列）；
    /// 3. 无论当前 `locale` 为何语种，全部已注册语种的标题、描述、模块标题与关键词均参与检索；
    /// 4. 复合模块自动聚合所含全部内置模块的设置项与动态弹窗决策，并将其命中归属至该复合模块入口；
    /// 5. 结果按 `score` 降序、再按模块注册顺序与模块内项顺序稳定排序，并截断至 `max_results`。
    #[must_use]
    pub fn search(
        registry: &SettingsRegistry,
        query: &str,
        locale: Locale,
        max_results: usize,
    ) -> Vec<SettingsSearchHit> {
        Self::search_with_config(registry, query, locale, max_results, SearchConfig::new())
    }

    /// 使用指定 [`SearchConfig`] 在 `registry` 中检索与 `query` 匹配的设置项（默认隐藏未激活的条件模块）。
    ///
    /// 当 `config.pinyin` 为 `None` 时，每次检索实时读取全局拼音配置，不残留旧双拼方案缓存。
    #[must_use]
    pub fn search_with_config(
        registry: &SettingsRegistry,
        query: &str,
        locale: Locale,
        max_results: usize,
        config: SearchConfig,
    ) -> Vec<SettingsSearchHit> {
        Self::search_internal(registry, None, query, locale, max_results, config)
    }

    /// 结合运行期 [`SettingsState`] 在 `registry` 中检索与 `query` 匹配的设置项。
    ///
    /// 当 `state.install_artifacts.is_available()` 为 `true` 时，条件内置模块「安装」及其动态产物列表
    /// （含已知内置 7 语种文案与未知扩展产物的协议多语种文案）自动纳入跨语种全局搜索；不可用时完全过滤。
    #[must_use]
    pub fn search_for_state(
        registry: &SettingsRegistry,
        state: &SettingsState,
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

    /// 结合运行期 [`SettingsState`] 与指定 [`SearchConfig`] 在 `registry` 中检索设置项。
    #[must_use]
    pub fn search_for_state_with_config(
        registry: &SettingsRegistry,
        state: &SettingsState,
        query: &str,
        locale: Locale,
        max_results: usize,
        config: SearchConfig,
    ) -> Vec<SettingsSearchHit> {
        Self::search_internal(registry, Some(state), query, locale, max_results, config)
    }

    fn search_internal(
        registry: &SettingsRegistry,
        state: Option<&SettingsState>,
        query: &str,
        locale: Locale,
        max_results: usize,
        config: SearchConfig,
    ) -> Vec<SettingsSearchHit> {
        if !registry.search_enabled() || max_results == 0 {
            return Vec::new();
        }
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }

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
        };

        let mut scored: Vec<(usize, usize, SettingsSearchHit)> = Vec::new();

        for (module_idx, module) in registry.modules().iter().enumerate() {
            if !SettingsRegistry::is_module_visible(module, state) {
                continue;
            }
            let mod_title_primary = module.title_for(locale);
            let mut next_item_idx = 0usize;

            // 复合模块：按声明顺序聚合所含内置模块的全部设置项，并归属至当前复合模块入口。
            if let SettingsModuleKind::Composite { builtins } = &module.kind {
                let explicit_ids: BTreeSet<&str> = module
                    .items
                    .iter()
                    .map(|item| item.item_id.as_str())
                    .collect();
                for &builtin in builtins {
                    if builtin == BuiltinSettingsModule::Installation
                        && !state.is_some_and(|s| s.install_artifacts.is_available())
                    {
                        continue;
                    }
                    let builtin_desc = builtin_module_descriptor(builtin);
                    for item in &builtin_desc.items {
                        if explicit_ids.contains(item.item_id.as_str()) {
                            continue;
                        }
                        let item_idx = next_item_idx;
                        next_item_idx += 1;
                        if let Some(score) =
                            score_item(item, &module.title, Some(&builtin_desc.title), &ctx)
                        {
                            scored.push((
                                module_idx,
                                item_idx,
                                SettingsSearchHit {
                                    module_id: module.id.clone(),
                                    subpage_id: item.subpage_id.clone(),
                                    item_id: item.item_id.clone(),
                                    title: item.title_for(locale).to_owned(),
                                    description: item.description_for(locale).to_owned(),
                                    module_title: mod_title_primary.to_owned(),
                                    score,
                                },
                            ));
                        }
                    }
                }
            }

            // 当前模块自身注册的设置项（单内置模块内置项、自定义模块项或复合模块额外扩展项）。
            for item in &module.items {
                let item_idx = next_item_idx;
                next_item_idx += 1;
                if let Some(score) = score_item(item, &module.title, None, &ctx) {
                    scored.push((
                        module_idx,
                        item_idx,
                        SettingsSearchHit {
                            module_id: module.id.clone(),
                            subpage_id: item.subpage_id.clone(),
                            item_id: item.item_id.clone(),
                            title: item.title_for(locale).to_owned(),
                            description: item.description_for(locale).to_owned(),
                            module_title: mod_title_primary.to_owned(),
                            score,
                        },
                    ));
                }
            }

            // 「提示与行为」模块存在（含被聚合进复合模块）时，动态将宿主已注册的 PromptDescriptor 纳入全局搜索。
            if module
                .kind
                .contains_builtin(BuiltinSettingsModule::PromptsAndBehavior)
            {
                let extra_mod_title = matches!(module.kind, SettingsModuleKind::Composite { .. })
                    .then(|| {
                        builtin_module_descriptor(BuiltinSettingsModule::PromptsAndBehavior).title
                    });
                for desc in registry.prompt_decisions().descriptors() {
                    if desc.prompt_id == PROMPT_ID_WINDOW_CLOSE {
                        continue;
                    }
                    let item_idx = next_item_idx;
                    next_item_idx += 1;
                    let meta = prompt_descriptor_to_item_meta(desc, module.id.clone());
                    if let Some(score) =
                        score_item(&meta, &module.title, extra_mod_title.as_ref(), &ctx)
                    {
                        scored.push((
                            module_idx,
                            item_idx,
                            SettingsSearchHit {
                                module_id: meta.module_id,
                                subpage_id: meta.subpage_id,
                                item_id: meta.item_id,
                                title: desc.title_for(locale).to_owned(),
                                description: desc.description_for(locale).to_owned(),
                                module_title: mod_title_primary.to_owned(),
                                score,
                            },
                        ));
                    }
                }
            }

            // 「安装」条件内置模块激活时，动态将全部安装产物描述符（含未来未知扩展产物）纳入跨语种全局搜索。
            if module
                .kind
                .contains_builtin(BuiltinSettingsModule::Installation)
                && let Some(active_state) = state
                && active_state.install_artifacts.is_available()
            {
                let extra_mod_title = matches!(module.kind, SettingsModuleKind::Composite { .. })
                    .then(|| builtin_module_descriptor(BuiltinSettingsModule::Installation).title);
                for artifact in &active_state.install_artifacts.artifacts {
                    let item_idx = next_item_idx;
                    next_item_idx += 1;
                    let meta = install_artifact_to_item_meta(artifact, module.id.clone());
                    if let Some(score) =
                        score_item(&meta, &module.title, extra_mod_title.as_ref(), &ctx)
                    {
                        scored.push((
                            module_idx,
                            item_idx,
                            SettingsSearchHit {
                                module_id: meta.module_id,
                                subpage_id: meta.subpage_id,
                                item_id: meta.item_id,
                                title: artifact.resolved_label(locale).to_owned(),
                                description: artifact.resolved_description(locale).to_owned(),
                                module_title: mod_title_primary.to_owned(),
                                score,
                            },
                        ));
                    }
                }
            }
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

/// 将运行期探测到的 [`InstallArtifactDescriptor`] 投影为可搜索的 [`SettingsItemMeta`]。
///
/// 已知内置产物优先复用 7 语种原生文案，未来未知扩展产物直接索引协议下发的多语种 `LocalizedText`
/// 及 `id`，确保任意界面语种下均可跨语种检索。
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

/// 将已注册 [`PromptDescriptor`] 投影为可搜索的 [`SettingsItemMeta`]。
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
        title: LocalizedText::bilingual(desc.title_en.clone(), desc.title_zh.clone()),
        description: LocalizedText::bilingual(
            desc.description_en.clone(),
            desc.description_zh.clone(),
        ),
        keywords,
    }
}

/// 计算单个设置项对查询的相关度得分；任一分词未命中则返回 `None`。
///
/// 第一阶段使用关闭离散子序列回退的 [`SearchMatcher`] 在全部字段（全语种标题、关键词、全语种模块标题、
/// ID、全语种描述）上执行精确、连续子串、连接符容错、全拼、6 套双拼与首字母匹配；
/// 仅当第一阶段未命中且配置启用了模糊子序列时，在短标识字段（标题、关键词、模块标题、ID）上执行
/// 模糊子序列回退，避免长描述句子产生跨词噪声误命中。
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

    let outcome = ctx
        .primary_matcher
        .match_fields(&fields, ctx.trimmed_query)
        .or_else(|| {
            ctx.fuzzy_matcher
                .as_ref()?
                .match_fields(&fields[..short_fields_len], ctx.trimmed_query)
        })?;

    let mut total_score = outcome.score;

    // 整句短语直接命中任一已注册语种标题时给予额外排序加权，确保精确标题短语稳定排在多词分散命中之上。
    let full = ctx.full_query_lower.as_str();
    let mut best_title_bonus = 0u32;
    for candidate in item.title.all_texts() {
        let lower = candidate.to_lowercase();
        if lower == full {
            best_title_bonus = BONUS_FULL_QUERY_TITLE_EXACT;
            break;
        } else if lower.starts_with(full) {
            best_title_bonus = best_title_bonus.max(BONUS_FULL_QUERY_TITLE_PREFIX);
        } else if lower.contains(full) {
            best_title_bonus = best_title_bonus.max(BONUS_FULL_QUERY_TITLE_CONTAINS);
        }
    }
    total_score = total_score.saturating_add(best_title_bonus);

    Some(total_score)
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

    /// 串行化修改全局拼音配置的测试互斥锁，防止并发测试互相干扰。
    static GLOBAL_PINYIN_LOCK: Mutex<()> = Mutex::new(());

    /// RAII 守卫：确保测试退出（含 panic）后恢复原全局拼音配置。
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

        // 精确中文标题 > 全拼 > 简拼首字母，得分严格单调递减。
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

        // 英文界面下同样支持中文全拼与简拼首字母兜底检索。
        let cross_locale =
            SettingsSearchIndex::search(&registry, "biaomiancaizhi", Locale::EnUs, 10);
        assert!(!cross_locale.is_empty());
        assert_eq!(cross_locale[0].item_id, "appearance.surface_style");

        let cross_initials = SettingsSearchIndex::search(&registry, "bmcz", Locale::EnUs, 10);
        assert!(!cross_initials.is_empty());
        assert_eq!(cross_initials[0].item_id, "appearance.surface_style");

        // 多词组合 AND 检索：模块分类全拼 + 设置项标题全拼、中文全拼 + 英文关键词混排。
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
        // 注入含零声母与 üe 韵母的自定义设置项，完整区分微软/搜狗与其他 4 套双拼方案。
        registry.register_extra_items(
            BuiltinSettingsModule::Appearance,
            vec![SettingsItemMeta {
                item_id: "appearance.security_policy".to_owned(),
                module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
                subpage_id: None,
                title: LocalizedText::bilingual("Security policy", "安全策略"), // lang-ok: 中文拼音检索测试样本
                description: LocalizedText::bilingual(
                    "Configure security policy presets",
                    "配置安全策略预设", // lang-ok: 中文拼音检索测试样本
                ),
                keywords: vec!["security".to_owned(), "策略".to_owned()], // lang-ok: 中文拼音检索测试样本
            }],
        );

        // 1. 内置设置项「表面材质」（biao mian cai zhi）覆盖 6 套双拼方案。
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

        // 2. 自定义设置项「安全策略」（an quan ce lve）区分零声母与 üe 键位。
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

        // 切到小鹤双拼：「应用主题」小鹤编码为 ykysvuti，紫光编码 yyyhuuti 不应命中。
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

        // 运行时切换全局双拼方案为紫光双拼：epoch 递增，紫光编码立即命中且旧小鹤编码立刻失效。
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

        // 连接符容错：省略下划线仍可命中 `appearance.surface_style`。
        let sep_hits = SettingsSearchIndex::search(&registry, "surfacestyle", Locale::EnUs, 10);
        assert!(
            sep_hits
                .iter()
                .any(|h| h.item_id == "appearance.surface_style"),
            "separator-stripped query should match appearance.surface_style, got: {sep_hits:?}"
        );

        // 短标识字段模糊子序列：`apptm` 命中 `App theme`。
        let fuzzy_hits = SettingsSearchIndex::search(&registry, "apptm", Locale::EnUs, 10);
        assert!(
            fuzzy_hits.iter().any(|h| h.item_id == "appearance.theme"),
            "short-field fuzzy subsequence should match appearance.theme, got: {fuzzy_hits:?}"
        );

        // 空查询、纯空白、max_results == 0 与禁用搜索边界均返回空集。
        assert!(SettingsSearchIndex::search(&registry, "", Locale::ZhCn, 10).is_empty());
        assert!(SettingsSearchIndex::search(&registry, "  \t\n ", Locale::EnUs, 10).is_empty());
        assert!(SettingsSearchIndex::search(&registry, "zhuti", Locale::ZhCn, 0).is_empty());
        registry.set_search_enabled(false);
        assert!(SettingsSearchIndex::search(&registry, "zhuti", Locale::ZhCn, 10).is_empty());
    }
}
