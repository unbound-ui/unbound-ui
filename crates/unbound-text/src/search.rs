//! 统一检索匹配器（`SearchMatcher`）、Unicode 安全高亮切片与查询版本缓存。
//!
//! 在 [`crate::pinyin::PinyinMatcher`] 之上提供面向命令面板、全局搜索框与表格过滤的
//! 统一检索能力：
//! * **空文本与空查询边界**：空文本在非空查询下恒返回 `None`；空白查询恒返回 `None`；
//! * **多词 `AND` 与多字段加权**：空白分词后要求每个词至少命中一个字段，取最佳加权字段得分并合并同字段高亮区间；
//! * **严格单调分档**：精确前缀 > 连续子串 > 全拼/双拼 > 简拼 > 离散子序列；
//! * **连接符容错**：可选剥离 `-`/`_`/`/` 并精确映射回原字符串字符区间；
//! * **全 Unicode 标量安全**：所有索引基于 `char` 下标，`char_ranges_to_byte_ranges` 与
//!   `build_highlight_spans` 对中英混排、Emoji 与多字节 UTF-8 零 panic；
//! * **有界安全护栏**：对 `max_query_chars` 与 `max_backtrack_steps` 施加明确上限，防止超长或恶意输入卡死；
//! * **查询版本缓存**：[`SearchCache`] 绑定查询串、[`SearchConfig`] 与全局拼音配置版本号，消除每帧重复全量扫描。

use std::ops::Range;

use unbound_theme::Token;

use crate::pinyin::{
    PinyinConfig, PinyinMatcher, ShuangpinScheme, global_pinyin_config, global_pinyin_epoch,
};
use crate::shaping::{TextSpan, TextStyle};

/// 单字段内部分档基准分（相邻档位间隔 `2000`，保证单字段内严格单调排序）。
const SCORE_EXACT_PREFIX: u32 = 10_000;
const SCORE_CONTIGUOUS_SUBSTR: u32 = 8_000;
const SCORE_PINYIN_FULL_OR_SP: u32 = 6_000;
const SCORE_PINYIN_INITIALS: u32 = 4_000;
const SCORE_FUZZY_SUBSEQ: u32 = 2_000;

/// 统一检索匹配器配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SearchConfig {
    /// 显式指定的拼音/双拼配置；为 `None` 时实时读取 [`global_pinyin_config()`]。
    pub pinyin: Option<PinyinConfig>,
    /// 是否启用拼音与双拼匹配（默认 `true`，路径/代码等纯字面场景可关闭）。
    pub enable_pinyin: bool,
    /// 是否容错忽略 `-`/`_`/`/` 连接符（默认 `true`，如 `searchbox` 命中 `search_box`）。
    pub ignore_separators: bool,
    /// 是否启用英文/通用离散子序列回退（默认 `true`，供命令面板等使用）。
    pub enable_fuzzy_subsequence: bool,
    /// 最大查询字符数上限（默认 `128`，超出部分安全截断并标记 `truncated`）。
    pub max_query_chars: usize,
    /// 拼音递归匹配最大回溯步数上限（默认 `4096`，防止恶意/超长输入触发指数回溯）。
    pub max_backtrack_steps: usize,
    /// `recency` 权重乘数（默认 `100`）。
    pub recency_weight: u32,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchConfig {
    /// 创建默认配置（实时跟随全局拼音配置，开启连接符容错、离散子序列与安全护栏）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pinyin: None,
            enable_pinyin: true,
            ignore_separators: true,
            enable_fuzzy_subsequence: true,
            max_query_chars: 128,
            max_backtrack_steps: 4096,
            recency_weight: 100,
        }
    }

    /// 覆写实例级拼音与双拼配置。
    #[must_use]
    pub const fn with_pinyin_config(mut self, config: PinyinConfig) -> Self {
        self.pinyin = Some(config);
        self
    }

    /// 覆写实例级双拼方案（其余拼音开关保持默认开启）。
    #[must_use]
    pub const fn with_shuangpin_scheme(mut self, scheme: ShuangpinScheme) -> Self {
        self.pinyin = Some(PinyinConfig::new().with_scheme(scheme));
        self
    }

    /// 开关拼音与双拼匹配。
    #[must_use]
    pub const fn with_enable_pinyin(mut self, enabled: bool) -> Self {
        self.enable_pinyin = enabled;
        self
    }

    /// 开关 `-`/`_`/`/` 连接符容错。
    #[must_use]
    pub const fn with_ignore_separators(mut self, enabled: bool) -> Self {
        self.ignore_separators = enabled;
        self
    }

    /// 开关离散子序列模糊回退。
    #[must_use]
    pub const fn with_enable_fuzzy_subsequence(mut self, enabled: bool) -> Self {
        self.enable_fuzzy_subsequence = enabled;
        self
    }

    /// 设置最大查询字符数上限。
    #[must_use]
    pub const fn with_max_query_chars(mut self, max_chars: usize) -> Self {
        self.max_query_chars = max_chars;
        self
    }

    /// 设置拼音回溯步数上限。
    #[must_use]
    pub const fn with_max_backtrack_steps(mut self, max_steps: usize) -> Self {
        self.max_backtrack_steps = max_steps;
        self
    }

    /// 设置最近使用（`recency`）加权系数。
    #[must_use]
    pub const fn with_recency_weight(mut self, weight: u32) -> Self {
        self.recency_weight = weight;
        self
    }

    /// 获取当前生效的拼音配置（未覆写时读取 [`global_pinyin_config()`]）。
    #[must_use]
    pub fn effective_pinyin_config(&self) -> PinyinConfig {
        self.pinyin.unwrap_or_else(global_pinyin_config)
    }
}

/// 待检索的单个加权字段。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SearchField<'a> {
    /// 字段文本内容。
    pub text: &'a str,
    /// 字段权重（如标题 `100` > 副标题 `60` > 关键词 `40`）。
    pub weight: u32,
}

impl<'a> SearchField<'a> {
    /// 构造一个带权重的检索字段。
    #[must_use]
    pub const fn new(text: &'a str, weight: u32) -> Self {
        Self { text, weight }
    }
}

/// 单个字段的命中详情。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldMatch {
    /// 命中字段在输入切片中的下标。
    pub field_index: usize,
    /// 该字段累计加权得分。
    pub score: u32,
    /// 合并排序去重后的字符索引半开区间 `[start_char, end_char)` 列表。
    pub char_ranges: Vec<(usize, usize)>,
}

/// 统一检索匹配结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchOutcome {
    /// 综合得分（所有词最佳加权字段得分之和，加上可选 `recency` 权重）。
    pub score: u32,
    /// 各命中字段的高亮与得分明细（按 `field_index` 升序排列）。
    pub field_matches: Vec<FieldMatch>,
    /// 是否触发了 `max_query_chars` 截断或 `max_backtrack_steps` 回溯上限保护。
    pub truncated: bool,
}

/// 统一检索匹配器。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchMatcher {
    config: SearchConfig,
}

impl SearchMatcher {
    /// 使用默认配置创建匹配器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            config: SearchConfig::new(),
        }
    }

    /// 使用指定配置创建匹配器。
    #[must_use]
    pub const fn with_config(config: SearchConfig) -> Self {
        Self { config }
    }

    /// 获取当前匹配器配置。
    #[must_use]
    pub const fn config(&self) -> &SearchConfig {
        &self.config
    }

    /// 运行时更新匹配器配置。
    pub fn set_config(&mut self, config: SearchConfig) {
        self.config = config;
    }

    /// 对单段文本执行匹配（默认字段权重为 `100`）。
    ///
    /// * 当 `text.is_empty()` 或 `query.trim().is_empty()` 时返回 `None`。
    #[must_use]
    pub fn match_text(&self, text: &str, query: &str) -> Option<SearchOutcome> {
        if text.is_empty() {
            return None;
        }
        let fields = [SearchField::new(text, 100)];
        self.match_fields_with_recency(&fields, query, None)
    }

    /// 对多字段候选执行多词 `AND` 匹配。
    ///
    /// * 当 `query.trim().is_empty()` 或所有字段均为空时返回 `None`。
    #[must_use]
    pub fn match_fields(&self, fields: &[SearchField<'_>], query: &str) -> Option<SearchOutcome> {
        self.match_fields_with_recency(fields, query, None)
    }

    /// 对多字段候选执行多词 `AND` 匹配，并叠加可选 `recency` 权重。
    #[must_use]
    pub fn match_fields_with_recency(
        &self,
        fields: &[SearchField<'_>],
        query: &str,
        recency: Option<u32>,
    ) -> Option<SearchOutcome> {
        let trimmed = query.trim();
        if trimmed.is_empty() || self.config.max_query_chars == 0 || fields.is_empty() {
            return None;
        }

        // 1. 按 Unicode 标量截断超长查询，绝不在非字符边界切片
        let (active_query, query_truncated) = truncate_chars(trimmed, self.config.max_query_chars);
        let active_query = active_query.trim();
        if active_query.is_empty() {
            return None;
        }

        let tokens: Vec<&str> = active_query.split_whitespace().collect();
        if tokens.is_empty() {
            return None;
        }

        // 2. 预构建每个非空字段的字符视图，避免多词重复扫描 UTF-8
        let prepared_fields: Vec<Option<PreparedField>> = fields
            .iter()
            .map(|f| {
                if f.text.is_empty() {
                    None
                } else {
                    Some(PreparedField::new(f.text, self.config.ignore_separators))
                }
            })
            .collect();

        if prepared_fields.iter().all(Option::is_none) {
            return None;
        }

        let pinyin_cfg = self.config.effective_pinyin_config();
        let mut budget = BacktrackBudget {
            steps: 0,
            max_steps: self.config.max_backtrack_steps,
            exhausted: false,
        };

        type FieldAccum = (u64, Vec<(usize, usize)>);
        let mut field_acc: Vec<Option<FieldAccum>> = vec![None; fields.len()];
        let mut total_score: u64 = 0;

        // 3. 多词空白分隔按 AND 求值：每个词必须在至少一个字段命中，取最佳加权字段
        for token in tokens {
            let mut best_for_token: Option<(usize, FieldAccum)> = None;

            for (idx, field_opt) in prepared_fields.iter().enumerate() {
                let Some(prepared) = field_opt else {
                    continue;
                };
                if let Some(m) =
                    match_token_on_field(prepared, token, &self.config, pinyin_cfg, &mut budget)
                {
                    let weighted =
                        u64::from(m.base_score).saturating_mul(u64::from(fields[idx].weight));
                    let is_better = match &best_for_token {
                        None => true,
                        Some((_, (best_w, _))) => weighted > *best_w,
                    };
                    if is_better {
                        best_for_token = Some((idx, (weighted, m.char_ranges)));
                    }
                }
            }

            let (best_idx, (best_weighted, ranges)) = best_for_token?;
            total_score = total_score.saturating_add(best_weighted);

            match &mut field_acc[best_idx] {
                Some((acc_score, acc_ranges)) => {
                    *acc_score = acc_score.saturating_add(best_weighted);
                    acc_ranges.extend(ranges);
                }
                slot @ None => {
                    *slot = Some((best_weighted, ranges));
                }
            }
        }

        // 4. 叠加可选 recency 权重
        if let Some(r) = recency {
            let bonus = u64::from(r).saturating_mul(u64::from(self.config.recency_weight));
            total_score = total_score.saturating_add(bonus);
        }

        // 5. 整理每个命中字段的 char_ranges（合并排序去重，绝不交叉或越界）
        let mut field_matches = Vec::new();
        for (idx, acc) in field_acc.into_iter().enumerate() {
            if let Some((f_score, mut ranges)) = acc {
                if let Some(prepared) = &prepared_fields[idx] {
                    merge_char_ranges(&mut ranges, prepared.chars.len());
                }
                field_matches.push(FieldMatch {
                    field_index: idx,
                    score: saturate_u64_to_u32(f_score),
                    char_ranges: ranges,
                });
            }
        }

        Some(SearchOutcome {
            score: saturate_u64_to_u32(total_score),
            field_matches,
            truncated: query_truncated || budget.exhausted,
        })
    }
}

/// 轻量通用的查询结果缓存（绑定 `query`、[`SearchConfig`] 与全局拼音配置快照版本号）。
///
/// 避免 UI 层（如顶栏搜索框、下拉候选列表）在输入与配置未变化时每帧重复全量扫描。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchCache<K, V = SearchOutcome> {
    query: String,
    config: SearchConfig,
    global_pinyin: PinyinConfig,
    global_epoch: u64,
    valid: bool,
    results: Vec<(K, V)>,
}

/// [`SearchCache`] 的兼容别名。
pub type QueryCache<K, V = SearchOutcome> = SearchCache<K, V>;

impl<K, V> Default for SearchCache<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K, V> SearchCache<K, V> {
    /// 创建一个空的未命中缓存。
    #[must_use]
    pub fn new() -> Self {
        Self {
            query: String::new(),
            config: SearchConfig::new(),
            global_pinyin: global_pinyin_config(),
            global_epoch: global_pinyin_epoch(),
            valid: false,
            results: Vec::new(),
        }
    }

    /// 判断当前缓存是否仍然有效（查询串、实例配置及全局拼音版本号均一致）。
    #[must_use]
    pub fn is_valid(&self, query: &str, config: &SearchConfig) -> bool {
        if !self.valid || self.query != query || self.config != *config {
            return false;
        }
        if config.pinyin.is_none() {
            return self.global_pinyin == global_pinyin_config()
                && self.global_epoch == global_pinyin_epoch();
        }
        true
    }

    /// 若缓存有效则返回缓存的结果切片，否则返回 `None`。
    #[must_use]
    pub fn get(&self, query: &str, config: &SearchConfig) -> Option<&[(K, V)]> {
        if self.is_valid(query, config) {
            Some(&self.results)
        } else {
            None
        }
    }

    /// 写入新一轮检索结果并刷新版本快照。
    pub fn update(&mut self, query: impl Into<String>, config: SearchConfig, results: Vec<(K, V)>) {
        self.query = query.into();
        self.config = config;
        self.global_pinyin = global_pinyin_config();
        self.global_epoch = global_pinyin_epoch();
        self.results = results;
        self.valid = true;
    }

    /// 主动使缓存失效并清空内部结果。
    pub fn invalidate(&mut self) {
        self.valid = false;
        self.results.clear();
    }

    /// 返回最近一次缓存的查询字符串。
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// 返回当前缓存的结果切片（不检查有效性）。
    #[must_use]
    pub fn results(&self) -> &[(K, V)] {
        &self.results
    }

    /// 当前缓存条目数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.results.len()
    }

    /// 当前缓存是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.results.is_empty()
    }
}

/// 将半开字符索引区间 `[start_char, end_char)` 列表安全转换为 UTF-8 字节区间 `Range<usize>`。
///
/// * 自动过滤空区间与反转区间，并将越界索引安全钳位到 `text` 末尾；
/// * 自动排序并合并重叠或相邻区间；
/// * 所有返回值均严格对齐 UTF-8 字符边界，对中英混排与 Emoji 零 panic。
#[must_use]
pub fn char_ranges_to_byte_ranges(text: &str, char_ranges: &[(usize, usize)]) -> Vec<Range<usize>> {
    if text.is_empty() || char_ranges.is_empty() {
        return Vec::new();
    }

    let mut char_to_byte: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    let total_chars = char_to_byte.len();
    char_to_byte.push(text.len());

    let mut normalized: Vec<(usize, usize)> = char_ranges.to_vec();
    merge_char_ranges(&mut normalized, total_chars);

    normalized
        .into_iter()
        .map(|(s, e)| char_to_byte[s]..char_to_byte[e])
        .collect()
}

/// 根据字符高亮区间将 `text` 切分为连续覆盖全文的 [`TextSpan`] 列表。
///
/// * 非高亮段使用 `base_color` 与 `background: None`；
/// * 高亮段使用 `highlight_color` 与 `highlight_bg`；
/// * 所有 `span.range` 严格对齐 UTF-8 字符边界且无缝覆盖 `0..text.len()`。
#[must_use]
pub fn build_highlight_spans(
    text: &str,
    char_ranges: &[(usize, usize)],
    base_style: TextStyle,
    base_color: Token,
    highlight_color: Token,
    highlight_bg: Option<Token>,
) -> Vec<TextSpan> {
    if text.is_empty() {
        return Vec::new();
    }

    let byte_ranges = char_ranges_to_byte_ranges(text, char_ranges);
    if byte_ranges.is_empty() {
        return vec![TextSpan::new(0..text.len(), base_style, base_color)];
    }

    let mut spans = Vec::with_capacity(byte_ranges.len() * 2 + 1);
    let mut cursor = 0usize;

    for hl in byte_ranges {
        if cursor < hl.start {
            spans.push(TextSpan::new(
                cursor..hl.start,
                base_style.clone(),
                base_color,
            ));
        }
        let mut hl_span = TextSpan::new(hl.start..hl.end, base_style.clone(), highlight_color);
        if let Some(bg) = highlight_bg {
            hl_span = hl_span.with_background(bg);
        }
        spans.push(hl_span);
        cursor = hl.end;
    }

    if cursor < text.len() {
        spans.push(TextSpan::new(cursor..text.len(), base_style, base_color));
    }

    spans
}

// ---------------------------------------------------------------------------
// 内部实现：字段预处理、分级匹配、连接符映射与有界回溯
// ---------------------------------------------------------------------------

struct PreparedField {
    chars: Vec<char>,
    lower: Vec<char>,
    has_pinyin: bool,
    stripped_chars: Vec<char>,
    stripped_lower: Vec<char>,
    stripped_to_orig: Vec<usize>,
}

impl PreparedField {
    fn new(text: &str, build_stripped: bool) -> Self {
        let chars: Vec<char> = text.chars().collect();
        let lower: Vec<char> = chars.iter().map(|&c| fold_char(c)).collect();
        let has_pinyin = chars
            .iter()
            .any(|&c| !PinyinMatcher::readings(c).is_empty());

        let (stripped_chars, stripped_lower, stripped_to_orig) = if build_stripped {
            let mut sc = Vec::with_capacity(chars.len());
            let mut sl = Vec::with_capacity(chars.len());
            let mut map = Vec::with_capacity(chars.len());
            for (i, (&c, &lc)) in chars.iter().zip(lower.iter()).enumerate() {
                if !is_separator(c) {
                    sc.push(c);
                    sl.push(lc);
                    map.push(i);
                }
            }
            (sc, sl, map)
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };

        Self {
            chars,
            lower,
            has_pinyin,
            stripped_chars,
            stripped_lower,
            stripped_to_orig,
        }
    }
}

struct TokenMatch {
    base_score: u32,
    char_ranges: Vec<(usize, usize)>,
}

struct BacktrackBudget {
    steps: usize,
    max_steps: usize,
    exhausted: bool,
}

impl BacktrackBudget {
    fn tick(&mut self) -> bool {
        if self.steps >= self.max_steps {
            self.exhausted = true;
            return false;
        }
        self.steps += 1;
        true
    }
}

fn match_token_on_field(
    field: &PreparedField,
    token: &str,
    config: &SearchConfig,
    pinyin_cfg: PinyinConfig,
    budget: &mut BacktrackBudget,
) -> Option<TokenMatch> {
    let q_chars: Vec<char> = token.chars().map(fold_char).collect();
    if q_chars.is_empty() {
        return None;
    }

    // 1. 原文精确前缀 / 连续子串匹配（最高两档）
    if let Some(m) = match_direct(&field.lower, &q_chars, 0) {
        return Some(m);
    }

    // 2. 连接符容错：剥离 `-`/`_`/`/` 后匹配精确前缀 / 连续子串，并映射回原字符索引
    let q_stripped: Vec<char> = if config.ignore_separators {
        q_chars
            .iter()
            .copied()
            .filter(|&c| !is_separator(c))
            .collect()
    } else {
        Vec::new()
    };
    let use_stripped = config.ignore_separators
        && !q_stripped.is_empty()
        && !field.stripped_lower.is_empty()
        && (q_stripped.len() != q_chars.len() || field.stripped_lower.len() != field.lower.len());

    if use_stripped {
        if let Some(m) = match_direct(&field.stripped_lower, &q_stripped, 3200) {
            return Some(TokenMatch {
                base_score: m.base_score,
                char_ranges: map_ranges_to_orig(&m.char_ranges, &field.stripped_to_orig),
            });
        }
    }

    // 3. 拼音 / 双拼 / 简拼匹配（仅当字段含可查拼音的汉字时触发）
    if config.enable_pinyin && field.has_pinyin {
        if let Some(m) = match_pinyin_on_slice(&field.chars, &q_chars, pinyin_cfg, budget) {
            return Some(m);
        }
        if use_stripped {
            if let Some(m) =
                match_pinyin_on_slice(&field.stripped_chars, &q_stripped, pinyin_cfg, budget)
            {
                return Some(TokenMatch {
                    base_score: m.base_score.saturating_sub(50),
                    char_ranges: map_ranges_to_orig(&m.char_ranges, &field.stripped_to_orig),
                });
            }
        }
    }

    // 4. 可选离散子序列模糊回退（最低档）
    if config.enable_fuzzy_subsequence {
        if let Some(m) = match_fuzzy_subsequence(&field.chars, &field.lower, &q_chars) {
            return Some(m);
        }
        if use_stripped {
            if let Some(m) =
                match_fuzzy_subsequence(&field.stripped_chars, &field.stripped_lower, &q_stripped)
            {
                return Some(TokenMatch {
                    base_score: m.base_score.saturating_sub(50),
                    char_ranges: map_ranges_to_orig(&m.char_ranges, &field.stripped_to_orig),
                });
            }
        }
    }

    None
}

fn match_direct(text_lower: &[char], q_lower: &[char], penalty: u32) -> Option<TokenMatch> {
    if q_lower.is_empty() || q_lower.len() > text_lower.len() {
        return None;
    }
    let max_start = text_lower.len() - q_lower.len();
    for start in 0..=max_start {
        if text_lower[start..start + q_lower.len()] == q_lower[..] {
            let base_score = if start == 0 {
                let exact_bonus = if q_lower.len() == text_lower.len() {
                    500
                } else {
                    250
                };
                (SCORE_EXACT_PREFIX + exact_bonus).saturating_sub(penalty)
            } else {
                let pos_penalty = saturate_usize_to_u32(start).min(400);
                (SCORE_CONTIGUOUS_SUBSTR + 900 - pos_penalty).saturating_sub(penalty)
            };
            return Some(TokenMatch {
                base_score,
                char_ranges: vec![(start, start + q_lower.len())],
            });
        }
    }
    None
}

fn match_pinyin_on_slice(
    chars: &[char],
    q_chars: &[char],
    cfg: PinyinConfig,
    budget: &mut BacktrackBudget,
) -> Option<TokenMatch> {
    if !(cfg.enable_full_pinyin
        || cfg.enable_shuangpin
        || cfg.enable_full_initials
        || cfg.enable_shuangpin_initials)
    {
        return None;
    }

    let q_lower: String = q_chars.iter().collect();
    if q_lower.is_empty() {
        return None;
    }

    // 3a. 连续拼音/双拼/首字母递归匹配（受 max_backtrack_steps 保护）
    for start in 0..chars.len() {
        if budget.exhausted {
            break;
        }
        if let Some((end, used_full_or_sp)) =
            match_from_bounded(chars, start, &q_lower, cfg, budget)
        {
            let pos_penalty = saturate_usize_to_u32(start).min(150);
            let base_score = if used_full_or_sp {
                let prefix_bonus = if start == 0 { 800 } else { 450 };
                SCORE_PINYIN_FULL_OR_SP + prefix_bonus - pos_penalty
            } else {
                let prefix_bonus = if start == 0 { 800 } else { 500 };
                SCORE_PINYIN_INITIALS + prefix_bonus - pos_penalty
            };
            return Some(TokenMatch {
                base_score,
                char_ranges: vec![(start, end)],
            });
        }
    }

    // 3b. 离散首字母缩写线性扫描（O(N) 无回溯，要求至少命中 1 个汉字读音且英文仅词首命中）
    if cfg.enable_full_initials || cfg.enable_shuangpin_initials {
        let mut matched_indices = Vec::new();
        let mut q_idx = 0usize;
        let mut pinyin_initial_hits = 0usize;

        for (c_idx, &ch) in chars.iter().enumerate() {
            if q_idx >= q_chars.len() {
                break;
            }
            let target_q = q_chars[q_idx];
            let target_byte = target_q.is_ascii().then_some(target_q as u8);
            let readings = PinyinMatcher::readings(ch);
            let full_hit = cfg.enable_full_initials
                && readings
                    .iter()
                    .any(|py| py.as_bytes().first().copied() == target_byte);
            let sp_hit = cfg.enable_shuangpin_initials
                && readings
                    .iter()
                    .any(|py| cfg.shuangpin_scheme.initial_key(py) == Some(target_q));
            let pinyin_hit = full_hit || sp_hit;
            let at_word_start = c_idx == 0 || !chars[c_idx - 1].is_ascii_alphanumeric();
            let direct_hit = at_word_start && fold_char(ch) == target_q;

            if pinyin_hit || direct_hit {
                matched_indices.push(c_idx);
                q_idx += 1;
                if pinyin_hit {
                    pinyin_initial_hits += 1;
                }
            }
        }

        if q_idx == q_chars.len() && pinyin_initial_hits > 0 {
            return Some(TokenMatch {
                base_score: SCORE_PINYIN_INITIALS + 100,
                char_ranges: coalesce_indices(&matched_indices),
            });
        }
    }

    None
}

fn match_from_bounded(
    chars: &[char],
    char_idx: usize,
    remaining_query: &str,
    cfg: PinyinConfig,
    budget: &mut BacktrackBudget,
) -> Option<(usize, bool)> {
    if remaining_query.is_empty() {
        return Some((char_idx, false));
    }
    if char_idx >= chars.len() || !budget.tick() {
        return None;
    }

    let ch = chars[char_idx];

    // A. 原字符直接匹配（支持中英混输，如 "pbrczq"）
    let mut buf = [0u8; 4];
    let ch_str: &str = fold_char(ch).encode_utf8(&mut buf);
    if let Some(rest) = remaining_query.strip_prefix(ch_str) {
        if let Some((end, used_full)) = match_from_bounded(chars, char_idx + 1, rest, cfg, budget) {
            return Some((end, used_full));
        }
    }

    let readings = PinyinMatcher::readings(ch);
    if readings.is_empty() {
        return None;
    }

    // B. 汉字全拼或末尾不完整音节前缀匹配
    if cfg.enable_full_pinyin {
        for &py in readings {
            if budget.exhausted {
                return None;
            }
            if let Some(rest) = remaining_query.strip_prefix(py) {
                if let Some((end, _)) = match_from_bounded(chars, char_idx + 1, rest, cfg, budget) {
                    return Some((end, true));
                }
            }
            if py.starts_with(remaining_query) {
                let used_full = remaining_query.len() > 1 || py.len() == 1;
                return Some((char_idx + 1, used_full));
            }
        }
    }

    // C. 汉字双拼（2 键）或双拼末尾单键前缀匹配
    if cfg.enable_shuangpin {
        for &py in readings {
            if budget.exhausted {
                return None;
            }
            if let Some(pair) = cfg.shuangpin_scheme.encode_syllable(py) {
                if let Ok(sp_str) = core::str::from_utf8(&pair) {
                    if let Some(rest) = remaining_query.strip_prefix(sp_str) {
                        if let Some((end, _)) =
                            match_from_bounded(chars, char_idx + 1, rest, cfg, budget)
                        {
                            return Some((end, true));
                        }
                    }
                    if sp_str.starts_with(remaining_query) {
                        return Some((char_idx + 1, remaining_query.len() > 1));
                    }
                }
                // 微软/搜狗/紫光双拼中 `ing` 韵母支持分号键 `;`
                if matches!(
                    cfg.shuangpin_scheme,
                    ShuangpinScheme::Microsoft | ShuangpinScheme::Sogou | ShuangpinScheme::Ziguang
                ) && py.ends_with("ing")
                {
                    let alt_pair = [pair[0], b';'];
                    if let Ok(alt_str) = core::str::from_utf8(&alt_pair) {
                        if let Some(rest) = remaining_query.strip_prefix(alt_str) {
                            if let Some((end, _)) =
                                match_from_bounded(chars, char_idx + 1, rest, cfg, budget)
                            {
                                return Some((end, true));
                            }
                        }
                    }
                }
            }
        }
    }

    // D. 全拼首字母匹配
    if cfg.enable_full_initials {
        for &py in readings {
            if budget.exhausted {
                return None;
            }
            if let Some(&first_byte) = py.as_bytes().first() {
                let first_char = first_byte as char;
                if let Some(rest) = remaining_query.strip_prefix(first_char) {
                    if let Some((end, used_full)) =
                        match_from_bounded(chars, char_idx + 1, rest, cfg, budget)
                    {
                        return Some((end, used_full));
                    }
                }
            }
        }
    }

    // E. 双拼首字母匹配
    if cfg.enable_shuangpin_initials {
        for &py in readings {
            if budget.exhausted {
                return None;
            }
            if let Some(ini_char) = cfg.shuangpin_scheme.initial_key(py) {
                if let Some(rest) = remaining_query.strip_prefix(ini_char) {
                    if let Some((end, used_full)) =
                        match_from_bounded(chars, char_idx + 1, rest, cfg, budget)
                    {
                        return Some((end, used_full));
                    }
                }
            }
        }
    }

    None
}

fn match_fuzzy_subsequence(
    orig_chars: &[char],
    text_lower: &[char],
    q_lower: &[char],
) -> Option<TokenMatch> {
    if q_lower.is_empty()
        || q_lower.len() > text_lower.len()
        || !q_lower.iter().any(|c| c.is_alphanumeric())
    {
        return None;
    }

    let mut matched_indices = Vec::with_capacity(q_lower.len());
    let mut q_idx = 0usize;
    let mut boundary_hits = 0u32;

    for (c_idx, &lc) in text_lower.iter().enumerate() {
        if q_idx >= q_lower.len() {
            break;
        }
        if lc == q_lower[q_idx] {
            let is_boundary = c_idx == 0
                || !orig_chars[c_idx - 1].is_alphanumeric()
                || (orig_chars[c_idx - 1].is_lowercase() && orig_chars[c_idx].is_uppercase());
            if is_boundary {
                boundary_hits = boundary_hits.saturating_add(1);
            }
            matched_indices.push(c_idx);
            q_idx += 1;
        }
    }

    if q_idx != q_lower.len() {
        return None;
    }

    let first = matched_indices.first().copied().unwrap_or(0);
    let last = matched_indices.last().copied().unwrap_or(first);
    let span_len = last.saturating_sub(first).saturating_add(1);
    let span_gap = span_len.saturating_sub(q_lower.len());

    let boundary_bonus = boundary_hits.saturating_mul(50).min(400);
    let gap_penalty = saturate_usize_to_u32(span_gap).min(190);
    let base_score = SCORE_FUZZY_SUBSEQ + 200 + boundary_bonus - gap_penalty;

    Some(TokenMatch {
        base_score,
        char_ranges: coalesce_indices(&matched_indices),
    })
}

#[inline]
fn fold_char(ch: char) -> char {
    ch.to_lowercase().next().unwrap_or(ch)
}

#[inline]
const fn is_separator(ch: char) -> bool {
    matches!(ch, '-' | '_' | '/')
}

fn truncate_chars(s: &str, max_chars: usize) -> (&str, bool) {
    match s.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => (s.get(..byte_idx).unwrap_or(s), true),
        None => (s, false),
    }
}

fn map_ranges_to_orig(
    ranges: &[(usize, usize)],
    stripped_to_orig: &[usize],
) -> Vec<(usize, usize)> {
    let mut indices = Vec::new();
    for &(start, end) in ranges {
        let clamped_end = end.min(stripped_to_orig.len());
        for &orig_idx in &stripped_to_orig[start.min(clamped_end)..clamped_end] {
            indices.push(orig_idx);
        }
    }
    coalesce_indices(&indices)
}

fn coalesce_indices(indices: &[usize]) -> Vec<(usize, usize)> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for &idx in indices {
        if let Some(last) = ranges.last_mut() {
            if last.1 == idx {
                last.1 = idx + 1;
                continue;
            }
        }
        ranges.push((idx, idx + 1));
    }
    ranges
}

fn merge_char_ranges(ranges: &mut Vec<(usize, usize)>, max_chars: usize) {
    ranges.retain_mut(|(s, e)| {
        *s = (*s).min(max_chars);
        *e = (*e).min(max_chars);
        *s < *e
    });
    ranges.sort_unstable_by_key(|&(s, e)| (s, e));

    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for &(s, e) in ranges.iter() {
        if let Some(last) = merged.last_mut() {
            if s <= last.1 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged.push((s, e));
    }
    *ranges = merged;
}

#[inline]
fn saturate_usize_to_u32(val: usize) -> u32 {
    u32::try_from(val).unwrap_or(u32::MAX)
}

#[inline]
fn saturate_u64_to_u32(val: u64) -> u32 {
    u32::try_from(val).unwrap_or(u32::MAX)
}
