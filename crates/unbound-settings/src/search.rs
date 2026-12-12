//! 内置全局设置搜索引擎。
//!
//! 面向 [`SettingsRegistry`] 中的全部已注册模块（内置与自定义扩展）及全部设置项，
//! 提供大小写不敏感子串匹配、多词空格分词 AND 匹配以及跨语种中英关键词兜底检索，
//! 按相关度得分降序、再按模块注册顺序稳定返回命中结果。

use unbound_app::i18n::Locale;
use unbound_app::prompt_decisions::{PROMPT_ID_WINDOW_CLOSE, PromptDescriptor};

use super::module::{BuiltinSettingsModule, SettingsItemMeta, SettingsModuleId, SettingsRegistry};

/// 标题完全匹配单 token 得分（当前界面语种）。
const SCORE_TITLE_EXACT_PRIMARY: u32 = 120;
/// 标题完全匹配单 token 得分（另一语种）。
const SCORE_TITLE_EXACT_ALT: u32 = 110;
/// 标题前缀匹配单 token 得分（当前界面语种）。
const SCORE_TITLE_PREFIX_PRIMARY: u32 = 90;
/// 标题前缀匹配单 token 得分（另一语种）。
const SCORE_TITLE_PREFIX_ALT: u32 = 80;
/// 标题子串匹配单 token 得分（当前界面语种）。
const SCORE_TITLE_CONTAINS_PRIMARY: u32 = 70;
/// 标题子串匹配单 token 得分（另一语种）。
const SCORE_TITLE_CONTAINS_ALT: u32 = 62;
/// 关键词完全匹配单 token 得分。
const SCORE_KEYWORD_EXACT: u32 = 60;
/// 关键词前缀匹配单 token 得分。
const SCORE_KEYWORD_PREFIX: u32 = 50;
/// 关键词子串匹配单 token 得分。
const SCORE_KEYWORD_CONTAINS: u32 = 42;
/// 描述子串匹配单 token 得分（当前界面语种）。
const SCORE_DESC_PRIMARY: u32 = 35;
/// 描述子串匹配单 token 得分（另一语种）。
const SCORE_DESC_ALT: u32 = 28;
/// 模块标题子串匹配单 token 得分。
const SCORE_MODULE_TITLE: u32 = 20;
/// 设置项 ID 子串匹配单 token 得分。
const SCORE_ITEM_ID: u32 = 15;
/// 完整查询短语精确命中标题的额外加分。
const BONUS_FULL_QUERY_TITLE_EXACT: u32 = 80;
/// 完整查询短语前缀命中标题的额外加分。
const BONUS_FULL_QUERY_TITLE_PREFIX: u32 = 40;
/// 完整查询短语子串命中标题的额外加分。
const BONUS_FULL_QUERY_TITLE_CONTAINS: u32 = 20;

/// 全局设置搜索单条命中结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsSearchHit {
    /// 命中项所属模块标识。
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

impl SettingsSearchIndex {
    /// 在 `registry` 中检索与 `query` 匹配的设置项。
    ///
    /// 规则：
    /// 1. 若 `registry.search_enabled()` 为 `false`、`max_results == 0` 或查询为空白，返回空列表；
    /// 2. 按空白字符分词执行大小写不敏感 AND 匹配（每个词都必须至少命中标题、描述、模块标题、双语关键词或 `item_id` 之一）；
    /// 3. 无论当前 `locale` 是中文还是英文，中英双语标题、描述与关键词均参与检索；
    /// 4. 结果按 `score` 降序、再按模块注册顺序与模块内项顺序稳定排序，并截断至 `max_results`。
    #[must_use]
    pub fn search(
        registry: &SettingsRegistry,
        query: &str,
        locale: Locale,
        max_results: usize,
    ) -> Vec<SettingsSearchHit> {
        if !registry.search_enabled() || max_results == 0 {
            return Vec::new();
        }
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }

        let full_query = trimmed.to_lowercase();
        let tokens: Vec<String> = trimmed.split_whitespace().map(str::to_lowercase).collect();
        if tokens.is_empty() {
            return Vec::new();
        }

        let mut scored: Vec<(usize, usize, SettingsSearchHit)> = Vec::new();

        for (module_idx, module) in registry.modules().iter().enumerate() {
            let module_title_display = module.title_for(locale);
            let mod_title_primary = module_title_display.to_lowercase();
            let mod_title_alt = locale
                .pick(&module.title_zh, &module.title_en)
                .to_lowercase();

            for (item_idx, item) in module.items.iter().enumerate() {
                if let Some(score) = score_item(
                    item,
                    locale,
                    &full_query,
                    &tokens,
                    &mod_title_primary,
                    &mod_title_alt,
                ) {
                    scored.push((
                        module_idx,
                        item_idx,
                        SettingsSearchHit {
                            module_id: item.module_id.clone(),
                            subpage_id: item.subpage_id.clone(),
                            item_id: item.item_id.clone(),
                            title: item.title_for(locale).to_owned(),
                            description: item.description_for(locale).to_owned(),
                            module_title: module_title_display.to_owned(),
                            score,
                        },
                    ));
                }
            }

            // 「提示与行为」模块存在时，动态将宿主已注册的 PromptDescriptor 纳入双语全局搜索。
            if module.id == SettingsModuleId::Builtin(BuiltinSettingsModule::PromptsAndBehavior) {
                let base_idx = module.items.len();
                for (desc_idx, desc) in registry.prompt_decisions().descriptors().iter().enumerate()
                {
                    if desc.prompt_id == PROMPT_ID_WINDOW_CLOSE {
                        continue;
                    }
                    let meta = prompt_descriptor_to_item_meta(desc);
                    if let Some(score) = score_item(
                        &meta,
                        locale,
                        &full_query,
                        &tokens,
                        &mod_title_primary,
                        &mod_title_alt,
                    ) {
                        scored.push((
                            module_idx,
                            base_idx + desc_idx,
                            SettingsSearchHit {
                                module_id: meta.module_id,
                                subpage_id: meta.subpage_id,
                                item_id: meta.item_id,
                                title: desc.title_for(locale).to_owned(),
                                description: desc.description_for(locale).to_owned(),
                                module_title: module_title_display.to_owned(),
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

/// 将已注册 [`PromptDescriptor`] 投影为可搜索的 [`SettingsItemMeta`]。
fn prompt_descriptor_to_item_meta(desc: &PromptDescriptor) -> SettingsItemMeta {
    let mut keywords = desc.keywords.clone();
    keywords.push(desc.prompt_id.clone());
    for opt in &desc.actions {
        keywords.push(opt.action_id.clone());
        keywords.push(opt.label_en.clone());
        keywords.push(opt.label_zh.clone());
    }
    SettingsItemMeta {
        item_id: format!("prompts_and_behavior.decision.{}", desc.prompt_id),
        module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::PromptsAndBehavior),
        subpage_id: None,
        title_en: desc.title_en.clone(),
        title_zh: desc.title_zh.clone(),
        description_en: desc.description_en.clone(),
        description_zh: desc.description_zh.clone(),
        keywords,
    }
}

/// 计算单个设置项对分词查询的相关度得分；任一 token 未命中则返回 `None`。
fn score_item(
    item: &SettingsItemMeta,
    locale: Locale,
    full_query: &str,
    tokens: &[String],
    mod_title_primary: &str,
    mod_title_alt: &str,
) -> Option<u32> {
    let title_primary = item.title_for(locale).to_lowercase();
    let title_alt = locale.pick(&item.title_zh, &item.title_en).to_lowercase();
    let desc_primary = item.description_for(locale).to_lowercase();
    let desc_alt = locale
        .pick(&item.description_zh, &item.description_en)
        .to_lowercase();
    let item_id_lower = item.item_id.to_lowercase();
    let keywords_lower: Vec<String> = item.keywords.iter().map(|kw| kw.to_lowercase()).collect();

    let mut total_score: u32 = 0;

    for token in tokens {
        let mut best_token_score: u32 = 0;

        // 标题匹配（当前语种优先级略高于另一语种）。
        best_token_score = best_token_score.max(score_title(&title_primary, token, true));
        best_token_score = best_token_score.max(score_title(&title_alt, token, false));

        // 中英双语关键词兜底匹配。
        for kw in &keywords_lower {
            if kw == token {
                best_token_score = best_token_score.max(SCORE_KEYWORD_EXACT);
            } else if kw.starts_with(token.as_str()) {
                best_token_score = best_token_score.max(SCORE_KEYWORD_PREFIX);
            } else if kw.contains(token.as_str()) {
                best_token_score = best_token_score.max(SCORE_KEYWORD_CONTAINS);
            }
        }

        // 描述文本匹配。
        if desc_primary.contains(token.as_str()) {
            best_token_score = best_token_score.max(SCORE_DESC_PRIMARY);
        }
        if desc_alt.contains(token.as_str()) {
            best_token_score = best_token_score.max(SCORE_DESC_ALT);
        }

        // 所属模块标题与稳定 ID 匹配。
        if mod_title_primary.contains(token.as_str()) || mod_title_alt.contains(token.as_str()) {
            best_token_score = best_token_score.max(SCORE_MODULE_TITLE);
        }
        if item_id_lower.contains(token.as_str()) {
            best_token_score = best_token_score.max(SCORE_ITEM_ID);
        }

        // 多词 AND 语义：任意词未命中即淘汰该设置项。
        if best_token_score == 0 {
            return None;
        }
        total_score = total_score.saturating_add(best_token_score);
    }

    // 整句短语直接命中标题时给予额外排序加权。
    if title_primary == full_query || title_alt == full_query {
        total_score = total_score.saturating_add(BONUS_FULL_QUERY_TITLE_EXACT);
    } else if title_primary.starts_with(full_query) || title_alt.starts_with(full_query) {
        total_score = total_score.saturating_add(BONUS_FULL_QUERY_TITLE_PREFIX);
    } else if title_primary.contains(full_query) || title_alt.contains(full_query) {
        total_score = total_score.saturating_add(BONUS_FULL_QUERY_TITLE_CONTAINS);
    }

    Some(total_score)
}

/// 计算单个 token 对标题字段的匹配分。
fn score_title(title: &str, token: &str, is_primary: bool) -> u32 {
    if title == token {
        if is_primary {
            SCORE_TITLE_EXACT_PRIMARY
        } else {
            SCORE_TITLE_EXACT_ALT
        }
    } else if title.starts_with(token) {
        if is_primary {
            SCORE_TITLE_PREFIX_PRIMARY
        } else {
            SCORE_TITLE_PREFIX_ALT
        }
    } else if title.contains(token) {
        if is_primary {
            SCORE_TITLE_CONTAINS_PRIMARY
        } else {
            SCORE_TITLE_CONTAINS_ALT
        }
    } else {
        0
    }
}
