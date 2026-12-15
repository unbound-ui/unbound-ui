//! `unbound-app` Prelude 统一检索引擎与全局拼音配置公开重导出集成测试。
//! lang-allow: 拼音与双拼检索测试的汉字输入样本

use std::sync::Mutex;

use unbound_app::prelude::{
    FieldMatch, PinyinConfig, PinyinMatch, PinyinMatcher, QueryCache, SearchCache, SearchConfig,
    SearchField, SearchMatcher, SearchOutcome, ShuangpinScheme, SpanColor, TextSpan, TextStyle,
    Token, build_highlight_spans, char_ranges_to_byte_ranges, global_pinyin_config,
    global_pinyin_epoch, global_shuangpin_scheme, set_global_pinyin_config,
    set_global_shuangpin_scheme,
};

static PRELUDE_PINYIN_LOCK: Mutex<()> = Mutex::new(());

/// RAII 恢复守卫：确保测试结束后恢复默认全局拼音配置。
struct PreludePinyinRestoreGuard;

impl Drop for PreludePinyinRestoreGuard {
    fn drop(&mut self) {
        set_global_pinyin_config(PinyinConfig::new());
    }
}

#[test]
fn prelude_reexports_search_engine_and_highlight_spans() {
    let config = SearchConfig::new().with_pinyin_config(PinyinConfig::new());
    let matcher = SearchMatcher::with_config(config);

    // 验证通过 Prelude 直接执行多字段检索、字符区间转换与 TextSpan 高亮构建。
    let fields = [
        SearchField::new("微软雅黑", 100),
        SearchField::new("font_family", 50),
    ];
    let outcome: SearchOutcome = matcher
        .match_fields(&fields, "wwrr")
        .expect("prelude SearchMatcher should match Xiaohe shuangpin");
    assert!(outcome.score > 0);

    let field_match: &FieldMatch = &outcome.field_matches[0];
    assert_eq!(field_match.field_index, 0);
    assert_eq!(field_match.char_ranges, vec![(0, 2)]);

    let byte_ranges = char_ranges_to_byte_ranges("微软雅黑", &field_match.char_ranges);
    assert_eq!(byte_ranges.len(), 1);
    assert_eq!("微软雅黑".get(byte_ranges[0].clone()), Some("微软"));

    let spans: Vec<TextSpan> = build_highlight_spans(
        "微软雅黑",
        &field_match.char_ranges,
        TextStyle::default(),
        Token::ON_SURFACE,
        Token::ACCENT,
        Some(Token::PRIMARY_SOFT),
    );
    assert_eq!(spans.len(), 2);
    assert_eq!(spans[0].color, SpanColor::Token(Token::ACCENT));
    assert_eq!(
        spans[0].background,
        Some(SpanColor::Token(Token::PRIMARY_SOFT))
    );
    assert_eq!("微软雅黑".get(spans[0].range.clone()), Some("微软"));
    assert_eq!(spans[1].color, SpanColor::Token(Token::ON_SURFACE));
    assert_eq!("微软雅黑".get(spans[1].range.clone()), Some("雅黑"));

    // 同步核验底层 PinyinMatcher / PinyinMatch 与 QueryCache 别名。
    let py_matcher = PinyinMatcher::with_config(PinyinConfig::new());
    let py_match: PinyinMatch = py_matcher
        .match_text("材质", "cdvi")
        .expect("prelude PinyinMatcher should match Xiaohe shuangpin");
    assert!(py_match.score > 0);

    let mut alias_cache: QueryCache<usize> = QueryCache::new();
    alias_cache.update("wwrr", config, vec![(0, outcome)]);
    assert!(alias_cache.get("wwrr", &config).is_some());
}

#[test]
fn prelude_global_pinyin_switch_bumps_epoch_and_invalidates_search_cache() {
    let _lock = match PRELUDE_PINYIN_LOCK.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let _restore = PreludePinyinRestoreGuard;

    // 1. 以默认小鹤双拼初始化并填充 SearchCache。
    set_global_pinyin_config(PinyinConfig::new());
    assert_eq!(
        global_pinyin_config().shuangpin_scheme,
        ShuangpinScheme::Xiaohe
    );
    assert_eq!(global_shuangpin_scheme(), ShuangpinScheme::Xiaohe);

    let cfg = SearchConfig::new();
    let matcher = SearchMatcher::new();
    let xiaohe_hit = matcher
        .match_text("微软", "wwrr")
        .expect("Xiaohe query should match under default global config");
    assert!(matcher.match_text("安全", "ojqr").is_none());

    let mut cache: SearchCache<usize> = SearchCache::new();
    cache.update("wwrr", cfg, vec![(1, xiaohe_hit)]);
    assert!(cache.is_valid("wwrr", &cfg));

    // 2. 通过 Prelude 切换为微软双拼：epoch 递增、缓存立即失效、匹配行为一致切换。
    let epoch_before = global_pinyin_epoch();
    set_global_pinyin_config(PinyinConfig::new().with_scheme(ShuangpinScheme::Microsoft));
    let epoch_after = global_pinyin_epoch();

    assert!(epoch_after > epoch_before);
    assert_eq!(
        global_pinyin_config().shuangpin_scheme,
        ShuangpinScheme::Microsoft
    );
    assert!(!cache.is_valid("wwrr", &cfg));
    assert!(cache.get("wwrr", &cfg).is_none());

    assert!(matcher.match_text("微软", "wwrr").is_none());
    let ms_hit = matcher
        .match_text("安全", "ojqr")
        .expect("Microsoft query should match after global scheme switch");

    cache.update("ojqr", cfg, vec![(2, ms_hit)]);
    assert!(cache.is_valid("ojqr", &cfg));

    // 3. 切换为自然码双拼：零声母键位从 ojqr 切换为 anqr，且 epoch 继续递增。
    set_global_shuangpin_scheme(ShuangpinScheme::Natural);
    assert!(global_pinyin_epoch() > epoch_after);
    assert!(!cache.is_valid("ojqr", &cfg));
    assert!(matcher.match_text("安全", "anqr").is_some());
    assert!(matcher.match_text("安全", "ojqr").is_none());
}
