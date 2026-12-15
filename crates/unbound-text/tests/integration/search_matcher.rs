//! `SearchMatcher`、`SearchConfig`、`SearchCache` 与高亮切片公开 API 验收测试套件。
//! lang-allow: 拼音检索测试的汉字输入样本

use std::sync::Mutex;

use unbound_text::{
    PinyinConfig, SearchCache, SearchConfig, SearchField, SearchMatcher, SearchOutcome,
    ShuangpinScheme, SpanColor, TextStyle, build_highlight_spans, char_ranges_to_byte_ranges,
    global_pinyin_epoch, set_global_pinyin_config, set_global_shuangpin_scheme,
};
use unbound_theme::Token;

static GLOBAL_PINYIN_MUTEX: Mutex<()> = Mutex::new(());

/// 断言单文本匹配必须命中，失败时给出明确上下文。
fn must_match(matcher: &SearchMatcher, text: &str, query: &str) -> SearchOutcome {
    let Some(outcome) = matcher.match_text(text, query) else {
        panic!("expected match for query '{query}' on text '{text}'");
    };
    outcome
}

/// 断言多字段匹配必须命中，失败时给出明确上下文。
fn must_match_fields(
    matcher: &SearchMatcher,
    fields: &[SearchField<'_>],
    query: &str,
    recency: Option<u32>,
) -> SearchOutcome {
    let Some(outcome) = matcher.match_fields_with_recency(fields, query, recency) else {
        panic!("expected field match for query '{query}'");
    };
    outcome
}

/// 校验字符区间列表满足非空、严格递增、互不重叠且不越界。
fn assert_char_ranges_valid(text: &str, ranges: &[(usize, usize)]) {
    let char_count = text.chars().count();
    assert!(!ranges.is_empty(), "char_ranges must not be empty");
    let mut prev_end = 0usize;
    for &(start, end) in ranges {
        assert!(start < end, "invalid char range ({start}, {end})");
        assert!(
            end <= char_count,
            "char range ({start}, {end}) exceeds char count {char_count}"
        );
        assert!(
            start >= prev_end,
            "char ranges must be ordered and non-overlapping: prev_end={prev_end}, start={start}"
        );
        prev_end = end;
    }
}

/// 按字符半开区间提取对应子串，用于验证映射后的字符下标精确性。
fn collect_chars_by_ranges(text: &str, ranges: &[(usize, usize)]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    for &(start, end) in ranges {
        for &ch in &chars[start..end] {
            out.push(ch);
        }
    }
    out
}

/// 构造独立于全局配置的小鹤双拼默认 `SearchMatcher`。
fn isolated_xiaohe_matcher() -> SearchMatcher {
    SearchMatcher::with_config(SearchConfig::new().with_pinyin_config(PinyinConfig::new()))
}

// ============================================================================
// 维度 1：空输入与边界安全（Q4, Q16）
// ============================================================================

#[test]
fn empty_text_never_matches_non_empty_query() {
    let matcher = isolated_xiaohe_matcher();

    assert!(matcher.match_text("", "a").is_none());
    assert!(matcher.match_text("", "hello").is_none());
    assert!(matcher.match_text("", "pinyin").is_none());
    assert!(
        matcher
            .match_fields(&[SearchField::new("", 100)], "a")
            .is_none()
    );
    assert!(matcher.match_fields(&[], "a").is_none());
}

#[test]
fn empty_or_whitespace_query_returns_none() {
    let matcher = isolated_xiaohe_matcher();

    assert!(matcher.match_text("hello world", "").is_none());
    assert!(matcher.match_text("hello world", "   ").is_none());
    assert!(matcher.match_text("hello world", "\t\n  ").is_none());
    assert!(matcher.match_text("", "").is_none());
    assert!(
        matcher
            .match_fields(&[SearchField::new("hello", 100)], "   ")
            .is_none()
    );
}

#[test]
fn overlong_query_and_backtrack_guard_terminate_safely() {
    let cfg = SearchConfig::new()
        .with_pinyin_config(PinyinConfig::new())
        .with_max_query_chars(8)
        .with_max_backtrack_steps(24);
    let matcher = SearchMatcher::with_config(cfg);

    // 正常长度查询不应触发截断标记。
    let normal = must_match(&matcher, "abcdefghijkl", "abcd");
    assert!(!normal.truncated);

    // 超过 max_query_chars 的长查询必须安全截断并置位 truncated。
    let long_query = "a".repeat(20);
    let long_text = "a".repeat(30);
    let truncated_outcome = must_match(&matcher, &long_text, &long_query);
    assert!(truncated_outcome.truncated);
    assert_char_ranges_valid(&long_text, &truncated_outcome.field_matches[0].char_ranges);

    // 高频多音字重复串配合受限回溯步数，必须有界终止且不发生 panic。
    let polyphone_text = "行长重调乐".repeat(8);
    let polyphone_query = "cztl".repeat(4);
    if let Some(outcome) = matcher.match_text(&polyphone_text, &polyphone_query) {
        assert_char_ranges_valid(&polyphone_text, &outcome.field_matches[0].char_ranges);
    }
}

// ============================================================================
// 维度 2：严格排序梯度（Q4）
// ============================================================================

#[test]
fn ranking_gradient_within_same_field() {
    let matcher = isolated_xiaohe_matcher();

    // 1. 精确前缀 > 连续子串 > 离散子序列（ASCII 同字段对比）
    let exact_prefix = must_match(&matcher, "render_target", "render");
    let contiguous_sub = must_match(&matcher, "deferred_render", "render");
    let fuzzy_sub = must_match(&matcher, "r_e_n_d_e_r", "render");

    assert!(
        exact_prefix.score > contiguous_sub.score,
        "exact prefix ({}) must outrank contiguous substring ({})",
        exact_prefix.score,
        contiguous_sub.score
    );
    assert!(
        contiguous_sub.score > fuzzy_sub.score,
        "contiguous substring ({}) must outrank fuzzy subsequence ({})",
        contiguous_sub.score,
        fuzzy_sub.score
    );

    // 2. 连续子串 > 全拼 / 双拼 > 简拼 > 离散子序列
    let ascii_sub = must_match(&matcher, "my_caizhi_node", "caizhi");
    let full_pinyin = must_match(&matcher, "材质节点", "caizhi");
    let shuangpin = must_match(&matcher, "材质节点", "cdvi");
    let initials = must_match(&matcher, "材质节点", "cz");
    let fuzzy_cz = must_match(&matcher, "c123z", "cz");

    assert!(
        ascii_sub.score > full_pinyin.score,
        "contiguous substring ({}) must outrank full pinyin ({})",
        ascii_sub.score,
        full_pinyin.score
    );
    assert!(
        full_pinyin.score > initials.score,
        "full pinyin ({}) must outrank initials ({})",
        full_pinyin.score,
        initials.score
    );
    assert!(
        shuangpin.score > initials.score,
        "shuangpin ({}) must outrank initials ({})",
        shuangpin.score,
        initials.score
    );
    assert!(
        initials.score > fuzzy_cz.score,
        "pinyin initials ({}) must outrank fuzzy subsequence ({})",
        initials.score,
        fuzzy_cz.score
    );
}

#[test]
fn disabling_pinyin_and_fuzzy_subsequence() {
    let no_pinyin = SearchMatcher::with_config(
        SearchConfig::new()
            .with_pinyin_config(PinyinConfig::new())
            .with_enable_pinyin(false),
    );
    assert!(no_pinyin.match_text("材质球", "caizhi").is_none());
    assert!(no_pinyin.match_text("材质球", "cdvi").is_none());
    assert!(no_pinyin.match_text("材质球", "czq").is_none());
    assert!(no_pinyin.match_text("材质球", "材质").is_some());

    let no_fuzzy = SearchMatcher::with_config(
        SearchConfig::new()
            .with_pinyin_config(PinyinConfig::new())
            .with_enable_fuzzy_subsequence(false),
    );
    assert!(no_fuzzy.match_text("rxexnxdxexr", "render").is_none());
    assert!(no_fuzzy.match_text("render_target", "render").is_some());
    assert!(no_fuzzy.match_text("my_render", "render").is_some());
}

// ============================================================================
// 维度 3：6 套双拼与多音字（Q12）
// ============================================================================

#[test]
fn all_six_shuangpin_schemes_match_and_isolate() {
    // 1. Xiaohe：微软 -> wwrr，材质 -> cdvi；不命中自然码/微软键位 wzrr、ojqr
    let xiaohe = SearchMatcher::with_config(
        SearchConfig::new().with_shuangpin_scheme(ShuangpinScheme::Xiaohe),
    );
    assert!(xiaohe.match_text("微软", "wwrr").is_some());
    assert!(xiaohe.match_text("材质", "cdvi").is_some());
    assert!(xiaohe.match_text("微软", "wzrr").is_none());
    assert!(xiaohe.match_text("安全", "ojqr").is_none());

    // 2. Natural：微软 -> wzrr，安全 -> anqr；不命中微软零声母 ojqr 与小鹤 wwrr
    let natural = SearchMatcher::with_config(
        SearchConfig::new().with_shuangpin_scheme(ShuangpinScheme::Natural),
    );
    assert!(natural.match_text("微软", "wzrr").is_some());
    assert!(natural.match_text("安全", "anqr").is_some());
    assert!(natural.match_text("安全", "ojqr").is_none());
    assert!(natural.match_text("微软", "wwrr").is_none());

    // 3. Microsoft：安全 -> ojqr，微软 -> wzrr；不命中小鹤 wwrr、cdvi
    let microsoft = SearchMatcher::with_config(
        SearchConfig::new().with_shuangpin_scheme(ShuangpinScheme::Microsoft),
    );
    assert!(microsoft.match_text("安全", "ojqr").is_some());
    assert!(microsoft.match_text("微软", "wzrr").is_some());
    assert!(microsoft.match_text("微软", "wwrr").is_none());
    assert!(microsoft.match_text("材质", "cdvi").is_none());

    // 4. Sogou：安全 -> ojqr，微软 -> wzrr；不命中紫光 wkrl 与小鹤 cdvi
    let sogou = SearchMatcher::with_config(
        SearchConfig::new().with_shuangpin_scheme(ShuangpinScheme::Sogou),
    );
    assert!(sogou.match_text("安全", "ojqr").is_some());
    assert!(sogou.match_text("微软", "wzrr").is_some());
    assert!(sogou.match_text("微软", "wkrl").is_none());
    assert!(sogou.match_text("材质", "cdvi").is_none());

    // 5. Ziguang：微软 -> wkrl，材质 -> cpui；不命中小鹤 cdvi 与智能 ABC clai
    let ziguang = SearchMatcher::with_config(
        SearchConfig::new().with_shuangpin_scheme(ShuangpinScheme::Ziguang),
    );
    assert!(ziguang.match_text("微软", "wkrl").is_some());
    assert!(ziguang.match_text("材质", "cpui").is_some());
    assert!(ziguang.match_text("材质", "cdvi").is_none());
    assert!(ziguang.match_text("材质", "clai").is_none());

    // 6. SmartAbc：微软 -> wqrp，材质 -> clai；不命中紫光 cpui 与小鹤 wwrr
    let smart_abc = SearchMatcher::with_config(
        SearchConfig::new().with_shuangpin_scheme(ShuangpinScheme::SmartAbc),
    );
    assert!(smart_abc.match_text("微软", "wqrp").is_some());
    assert!(smart_abc.match_text("材质", "clai").is_some());
    assert!(smart_abc.match_text("材质", "cpui").is_none());
    assert!(smart_abc.match_text("微软", "wwrr").is_none());
}

#[test]
fn polyphone_readings_across_contexts() {
    let matcher = isolated_xiaohe_matcher();

    // “行”在不同词组中的多音读法
    assert!(matcher.match_text("银行", "yinhang").is_some());
    assert!(matcher.match_text("行走", "xingzou").is_some());

    // “重”在不同词组中的多音读法（全拼 + 小鹤双拼）
    assert!(matcher.match_text("重命名", "chongmingming").is_some());
    assert!(matcher.match_text("重量", "zhongliang").is_some());
    assert!(matcher.match_text("重命名", "ismkmk").is_some());
    assert!(matcher.match_text("重量", "vsll").is_some());

    // 负向校验：不相关查询不能误中
    assert!(matcher.match_text("重命名", "zhongliang").is_none());
    assert!(matcher.match_text("银行", "abc").is_none());
}

// ============================================================================
// 维度 4：多词 AND、多字段加权、recency 与连接符容错（Q4, Q12）
// ============================================================================

#[test]
fn multi_term_and_semantics_and_ordered_ranges() {
    let matcher = isolated_xiaohe_matcher();

    // 同字段多词必须全部命中，且无论查询词顺序如何，char_ranges 均有序、不重叠、不越界。
    let text = "alpha beta gamma";
    let outcome = must_match(&matcher, text, "gamma alpha");
    assert_eq!(outcome.field_matches.len(), 1);
    assert_char_ranges_valid(text, &outcome.field_matches[0].char_ranges);
    let matched_text = collect_chars_by_ranges(text, &outcome.field_matches[0].char_ranges);
    assert_eq!(matched_text, "alphagamma");

    // 缺少任意一个词必须返回 None。
    assert!(matcher.match_text(text, "alpha missing").is_none());

    // 跨字段多词 AND 匹配应命中，缺一词则返回 None。
    let fields = [
        SearchField::new("Alpha Title", 100),
        SearchField::new("beta keyword", 40),
    ];
    assert!(matcher.match_fields(&fields, "alpha beta").is_some());
    assert!(matcher.match_fields(&fields, "alpha missing").is_none());
}

#[test]
fn multi_field_weighting_prefers_higher_weight() {
    let matcher = isolated_xiaohe_matcher();

    let title_fields = [
        SearchField::new("shader", 100),
        SearchField::new("unrelated", 40),
    ];
    let keyword_fields = [
        SearchField::new("unrelated", 100),
        SearchField::new("shader", 40),
    ];

    let title_hit = must_match_fields(&matcher, &title_fields, "shader", None);
    let keyword_hit = must_match_fields(&matcher, &keyword_fields, "shader", None);

    assert!(
        title_hit.score > keyword_hit.score,
        "high-weight field ({}) must score higher than low-weight field ({})",
        title_hit.score,
        keyword_hit.score
    );
    assert_eq!(title_hit.field_matches[0].field_index, 0);
    assert_eq!(keyword_hit.field_matches[0].field_index, 1);
}

#[test]
fn recency_boosts_score_strictly() {
    let matcher = SearchMatcher::with_config(
        SearchConfig::new()
            .with_pinyin_config(PinyinConfig::new())
            .with_recency_weight(10),
    );
    let fields = [SearchField::new("command_palette", 100)];

    let none_hit = must_match_fields(&matcher, &fields, "command", None);
    let low_hit = must_match_fields(&matcher, &fields, "command", Some(1));
    let high_hit = must_match_fields(&matcher, &fields, "command", Some(10));

    assert!(
        high_hit.score > low_hit.score,
        "recency=10 ({}) must outscore recency=1 ({})",
        high_hit.score,
        low_hit.score
    );
    assert!(
        low_hit.score > none_hit.score,
        "recency=1 ({}) must outscore recency=None ({})",
        low_hit.score,
        none_hit.score
    );
}

#[test]
fn ignore_separators_maps_exact_original_char_ranges() {
    let matcher = SearchMatcher::with_config(
        SearchConfig::new()
            .with_pinyin_config(PinyinConfig::new())
            .with_ignore_separators(true),
    );

    let underscore_outcome = must_match(&matcher, "search_box", "searchbox");
    assert_char_ranges_valid(
        "search_box",
        &underscore_outcome.field_matches[0].char_ranges,
    );
    assert_eq!(
        collect_chars_by_ranges(
            "search_box",
            &underscore_outcome.field_matches[0].char_ranges
        ),
        "searchbox"
    );

    let hyphen_outcome = must_match(&matcher, "search-box", "searchbox");
    assert_char_ranges_valid("search-box", &hyphen_outcome.field_matches[0].char_ranges);
    assert_eq!(
        collect_chars_by_ranges("search-box", &hyphen_outcome.field_matches[0].char_ranges),
        "searchbox"
    );

    let slash_outcome = must_match(&matcher, "a/b/c", "abc");
    assert_char_ranges_valid("a/b/c", &slash_outcome.field_matches[0].char_ranges);
    assert_eq!(
        slash_outcome.field_matches[0].char_ranges,
        vec![(0, 1), (2, 3), (4, 5)]
    );

    // 关闭 ignore_separators 与模糊子序列后，不能越过分隔符命中。
    let strict_matcher = SearchMatcher::with_config(
        SearchConfig::new()
            .with_pinyin_config(PinyinConfig::new())
            .with_ignore_separators(false)
            .with_enable_fuzzy_subsequence(false),
    );
    assert!(
        strict_matcher
            .match_text("search_box", "searchbox")
            .is_none()
    );
}

// ============================================================================
// 维度 5：UTF-8 / Emoji `TextSpan` 高亮切片（Q12, Q16）
// ============================================================================

#[test]
fn utf8_and_emoji_highlight_spans_are_char_boundary_safe() {
    let matcher = SearchMatcher::with_config(
        SearchConfig::new()
            .with_pinyin_config(PinyinConfig::new())
            .with_ignore_separators(true),
    );
    let text = "🎨渲染search_box🚀";

    // 通过全拼命中中文部分，再通过去分隔符命中英文部分，验证字符到字节切片边界安全。
    let zh_outcome = must_match(&matcher, text, "xuanran");
    let en_outcome = must_match(&matcher, text, "searchbox");
    let mut combined_ranges = zh_outcome.field_matches[0].char_ranges.clone();
    combined_ranges.extend(en_outcome.field_matches[0].char_ranges.iter().copied());
    assert_char_ranges_valid(text, &combined_ranges);

    let byte_ranges = char_ranges_to_byte_ranges(text, &combined_ranges);
    assert!(!byte_ranges.is_empty());
    for range in &byte_ranges {
        assert!(text.is_char_boundary(range.start));
        assert!(text.is_char_boundary(range.end));
        assert!(range.start < range.end);
    }

    let spans = build_highlight_spans(
        text,
        &combined_ranges,
        TextStyle::default(),
        Token::ON_SURFACE,
        Token::ACCENT,
        Some(Token::PRIMARY_SOFT),
    );
    assert!(!spans.is_empty());

    let mut reconstructed = String::new();
    let mut cursor = 0usize;
    let mut saw_highlight = false;
    let mut saw_base = false;

    for span in &spans {
        assert!(text.is_char_boundary(span.range.start));
        assert!(text.is_char_boundary(span.range.end));
        assert_eq!(span.range.start, cursor, "spans must be contiguous");
        cursor = span.range.end;
        reconstructed.push_str(text.get(span.range.clone()).expect("valid span range"));

        if span.color == SpanColor::Token(Token::ACCENT) {
            saw_highlight = true;
            assert_eq!(span.background, Some(SpanColor::Token(Token::PRIMARY_SOFT)));
        } else {
            saw_base = true;
            assert_eq!(span.color, SpanColor::Token(Token::ON_SURFACE));
            assert_eq!(span.background, None);
        }
    }

    assert_eq!(cursor, text.len());
    assert_eq!(reconstructed, text);
    assert!(saw_highlight, "must contain at least one highlighted span");
    assert!(saw_base, "must contain at least one non-highlighted span");
}

// ============================================================================
// 维度 6：查询版本缓存失效（Q4）
// ============================================================================

#[test]
fn search_cache_lifecycle_and_invalidation() {
    let cfg = SearchConfig::new().with_pinyin_config(PinyinConfig::new());
    let matcher = SearchMatcher::with_config(cfg);
    let outcome = must_match(&matcher, "render_pipeline", "render");

    let mut cache: SearchCache<u32> = SearchCache::new();
    assert!(cache.is_empty());
    assert_eq!(cache.len(), 0);
    assert!(!cache.is_valid("render", &cfg));
    assert!(cache.get("render", &cfg).is_none());

    // 写入后同查询 + 同配置应命中缓存。
    cache.update("render", cfg, vec![(42, outcome)]);
    assert!(!cache.is_empty());
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.query(), "render");
    assert_eq!(cache.results().len(), 1);
    assert!(cache.is_valid("render", &cfg));
    let Some(cached) = cache.get("render", &cfg) else {
        panic!("expected cache hit for identical query and config");
    };
    assert_eq!(cached.len(), 1);
    assert_eq!(cached[0].0, 42);

    // 查询字符串变化必须失效。
    assert!(!cache.is_valid("shader", &cfg));
    assert!(cache.get("shader", &cfg).is_none());

    // SearchConfig 参数变化必须失效。
    let cfg_no_pinyin = cfg.with_enable_pinyin(false);
    assert!(!cache.is_valid("render", &cfg_no_pinyin));
    assert!(cache.get("render", &cfg_no_pinyin).is_none());

    let cfg_microsoft = cfg.with_shuangpin_scheme(ShuangpinScheme::Microsoft);
    assert!(!cache.is_valid("render", &cfg_microsoft));
    assert!(cache.get("render", &cfg_microsoft).is_none());

    // 显式 invalidate() 必须失效。
    cache.invalidate();
    assert!(!cache.is_valid("render", &cfg));
    assert!(cache.get("render", &cfg).is_none());
}

#[test]
fn global_pinyin_epoch_and_config_sync() {
    let _guard = match GLOBAL_PINYIN_MUTEX.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };

    let epoch_before = global_pinyin_epoch();
    set_global_shuangpin_scheme(ShuangpinScheme::Ziguang);
    let epoch_after = global_pinyin_epoch();

    assert!(epoch_after > epoch_before);
    let mut matcher = SearchMatcher::new();
    assert_eq!(
        matcher.config().effective_pinyin_config().shuangpin_scheme,
        ShuangpinScheme::Ziguang
    );

    // 切换实例配置应覆盖全局配置，随后恢复默认全局配置避免污染其他测试。
    matcher.set_config(SearchConfig::new().with_shuangpin_scheme(ShuangpinScheme::Xiaohe));
    assert_eq!(
        matcher.config().effective_pinyin_config().shuangpin_scheme,
        ShuangpinScheme::Xiaohe
    );

    set_global_pinyin_config(PinyinConfig::new());
    assert!(global_pinyin_epoch() > epoch_after);
}
