//! `unbound-ui` 顶层统一检索引擎与全局拼音配置公开重导出集成测试。
//! lang-allow: 拼音与双拼检索测试的汉字输入样本

use std::sync::Mutex;

use unbound_ui::text::{
    FieldMatch, PinyinConfig, PinyinMatch, PinyinMatcher, QueryCache, SearchCache, SearchConfig,
    SearchField, SearchMatcher, SearchOutcome, ShuangpinScheme, SpanColor, TextSpan, TextStyle,
    build_highlight_spans, char_ranges_to_byte_ranges, global_pinyin_config, global_pinyin_epoch,
    global_shuangpin_scheme, set_global_pinyin_config, set_global_shuangpin_scheme,
};
use unbound_ui::theme::Token;

static GLOBAL_PINYIN_LOCK: Mutex<()> = Mutex::new(());

/// RAII 恢复守卫：确保测试结束后恢复默认全局拼音配置，避免污染同进程其他用例。
struct GlobalPinyinRestoreGuard;

impl Drop for GlobalPinyinRestoreGuard {
    fn drop(&mut self) {
        set_global_pinyin_config(PinyinConfig::new());
    }
}

#[test]
fn facade_reexports_search_engine_and_highlight_spans() {
    let config = SearchConfig::new().with_pinyin_config(PinyinConfig::new());
    let matcher = SearchMatcher::with_config(config);

    // 验证通过 Facade 根路径直接使用多字段加权检索、全拼/小鹤双拼与高亮切片。
    let fields = [
        SearchField::new("材质球渲染", 100),
        SearchField::new("material_shader", 60),
    ];
    let outcome: SearchOutcome = matcher
        .match_fields(&fields, "cdvi")
        .expect("facade SearchMatcher should match Xiaohe shuangpin");
    assert!(outcome.score > 0);
    assert!(!outcome.truncated);

    let field_match: &FieldMatch = &outcome.field_matches[0];
    assert_eq!(field_match.field_index, 0);
    assert_eq!(field_match.char_ranges, vec![(0, 2)]);

    let byte_ranges = char_ranges_to_byte_ranges("材质球渲染", &field_match.char_ranges);
    assert_eq!(byte_ranges.len(), 1);
    assert_eq!("材质球渲染".get(byte_ranges[0].clone()), Some("材质"));

    let spans: Vec<TextSpan> = build_highlight_spans(
        "材质球渲染",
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
    assert_eq!("材质球渲染".get(spans[0].range.clone()), Some("材质"));
    assert_eq!(spans[1].color, SpanColor::Token(Token::ON_SURFACE));
    assert_eq!("材质球渲染".get(spans[1].range.clone()), Some("球渲染"));

    // 同步核验配套底层拼音匹配类型与 QueryCache 别名可见性。
    let py_matcher = PinyinMatcher::with_config(PinyinConfig::new());
    let py_match: PinyinMatch = py_matcher
        .match_text("微软", "wwrr")
        .expect("facade PinyinMatcher should match Xiaohe shuangpin");
    assert!(py_match.score > 0);

    let mut alias_cache: QueryCache<usize> = QueryCache::new();
    alias_cache.update("cdvi", config, vec![(0, outcome)]);
    assert!(alias_cache.get("cdvi", &config).is_some());
}

#[test]
fn facade_global_pinyin_switch_bumps_epoch_and_invalidates_search_cache() {
    let _lock = match GLOBAL_PINYIN_LOCK.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let _restore = GlobalPinyinRestoreGuard;

    // 1. 显式初始化为小鹤双拼默认配置并写入跟随全局配置的 SearchCache。
    set_global_pinyin_config(PinyinConfig::new());
    assert_eq!(
        global_pinyin_config().shuangpin_scheme,
        ShuangpinScheme::Xiaohe
    );
    assert_eq!(global_shuangpin_scheme(), ShuangpinScheme::Xiaohe);

    let cfg = SearchConfig::new();
    let matcher = SearchMatcher::new();
    let xiaohe_hit = matcher
        .match_text("材质", "cdvi")
        .expect("Xiaohe query should match under default global config");
    assert!(matcher.match_text("材质", "cpui").is_none());

    let mut cache: SearchCache<usize> = SearchCache::new();
    cache.update("cdvi", cfg, vec![(1, xiaohe_hit)]);
    assert!(cache.is_valid("cdvi", &cfg));
    assert!(cache.get("cdvi", &cfg).is_some());

    // 2. 切换全局双拼方案为紫光双拼：epoch 递增、缓存自动失效、默认 SearchMatcher 行为同步切换。
    let epoch_before = global_pinyin_epoch();
    set_global_pinyin_config(PinyinConfig::new().with_scheme(ShuangpinScheme::Ziguang));
    let epoch_after = global_pinyin_epoch();

    assert!(epoch_after > epoch_before);
    assert_eq!(
        global_pinyin_config().shuangpin_scheme,
        ShuangpinScheme::Ziguang
    );
    assert!(!cache.is_valid("cdvi", &cfg));
    assert!(cache.get("cdvi", &cfg).is_none());

    assert!(matcher.match_text("材质", "cdvi").is_none());
    let ziguang_hit = matcher
        .match_text("材质", "cpui")
        .expect("Ziguang query should match after global scheme switch");

    cache.update("cpui", cfg, vec![(2, ziguang_hit)]);
    assert!(cache.is_valid("cpui", &cfg));

    // 3. 通过快捷函数切换至智能 ABC，再次校验 epoch 单调递增与缓存失效。
    set_global_shuangpin_scheme(ShuangpinScheme::SmartAbc);
    assert!(global_pinyin_epoch() > epoch_after);
    assert!(!cache.is_valid("cpui", &cfg));
    assert!(matcher.match_text("材质", "clai").is_some());
    assert!(matcher.match_text("材质", "cpui").is_none());
}
