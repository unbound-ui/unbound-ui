//! SVG Path 解析器与二次降阶的集成测试（S5.6）。

use unbound_math::Vec2;
use unbound_vector::{SvgPathCache, parse_svg_path};

#[test]
fn parses_all_svg_path_commands_into_quadratic_segments() {
    let d = "M 2 2 L 22 2 H 24 V 10 C 24 16 18 22 12 22 S 2 16 2 10 Q 2 6 6 4 T 14 4 A 4 4 0 0 1 20 8 Z";
    let parsed = parse_svg_path(d, 0.25).expect("valid SVG path");
    assert_eq!(parsed.subpaths.len(), 1);
    assert!(parsed.subpaths[0].closed);
    assert!(
        parsed.segments.len() >= 10,
        "expected >= 10 quadratic segments, got {}",
        parsed.segments.len()
    );
    assert!(parsed.bounds.1.x >= 22.0 && parsed.bounds.1.y >= 20.0);

    let scaled = parsed.scaled_into(Vec2::new(10.0, 20.0), Vec2::new(48.0, 48.0), 24.0);
    assert_eq!(scaled.len(), parsed.segments.len());
}

#[test]
fn svg_path_cache_reuses_parsed_paths() {
    let mut cache = SvgPathCache::default();
    let p1 = cache
        .get_or_parse("M 4 12 L 10 18 L 20 6", 0.25)
        .unwrap()
        .clone();
    let p2 = cache.get_or_parse("M 4 12 L 10 18 L 20 6", 0.25).unwrap();
    assert_eq!(&p1, p2);
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.capacity(), SvgPathCache::DEFAULT_CAPACITY);
}

#[test]
fn svg_path_cache_evicts_least_recently_used_entry_at_capacity() {
    let mut cache = SvgPathCache::with_capacity(2);
    let path_a = "M 0 0 L 10 0";
    let path_b = "M 0 0 L 0 10";
    let path_c = "M 0 0 L 10 10";

    cache.get_or_parse(path_a, 0.25).unwrap();
    cache.get_or_parse(path_b, 0.25).unwrap();
    assert_eq!(cache.len(), 2);

    // 重新访问 path_a，使 path_b 成为最久未使用（LRU）条目。
    cache.get_or_parse(path_a, 0.25).unwrap();

    // 插入 path_c 应淘汰 path_b 并保留 path_a 与 path_c。
    cache.get_or_parse(path_c, 0.25).unwrap();
    assert_eq!(cache.len(), 2);
    assert!(cache.contains(path_a, 0.25));
    assert!(!cache.contains(path_b, 0.25));
    assert!(cache.contains(path_c, 0.25));

    cache.clear();
    assert!(cache.is_empty());
    assert_eq!(cache.len(), 0);
}

#[test]
fn svg_path_cache_clamps_zero_capacity_and_stays_bounded() {
    let mut zero_cache = SvgPathCache::with_capacity(0);
    assert_eq!(zero_cache.capacity(), 1);
    zero_cache.get_or_parse("M 0 0 L 1 1", 0.25).unwrap();
    zero_cache.get_or_parse("M 0 0 L 2 2", 0.25).unwrap();
    assert_eq!(zero_cache.len(), 1);
    assert!(zero_cache.contains("M 0 0 L 2 2", 0.25));

    let mut bounded = SvgPathCache::default();
    let total = SvgPathCache::DEFAULT_CAPACITY + 32;
    for i in 0..total {
        let d = format!("M 0 0 L {i} 1");
        bounded.get_or_parse(&d, 0.25).unwrap();
    }
    assert_eq!(bounded.len(), SvgPathCache::DEFAULT_CAPACITY);
    assert!(!bounded.contains("M 0 0 L 0 1", 0.25));
    assert!(bounded.contains(&format!("M 0 0 L {} 1", total - 1), 0.25));
}

#[test]
fn scaled_into_buf_reuses_caller_buffer_and_matches_scaled_into() {
    let parsed = parse_svg_path("M 2 2 C 8 2 16 10 22 22 Z", 0.25).expect("valid SVG path");
    let expected = parsed.scaled_into(Vec2::new(10.0, 20.0), Vec2::new(48.0, 48.0), 24.0);

    let mut scratch = Vec::with_capacity(64);
    scratch.push(unbound_vector::QuadSegment::line(
        Vec2::ZERO,
        Vec2::new(99.0, 99.0),
    ));
    let cap_before = scratch.capacity();

    parsed.scaled_into_buf(
        Vec2::new(10.0, 20.0),
        Vec2::new(48.0, 48.0),
        24.0,
        &mut scratch,
    );
    assert_eq!(scratch, expected);
    assert_eq!(scratch.capacity(), cap_before);
}

#[test]
fn svg_path_cache_lru_order_holds_across_repeated_promotions() {
    let mut cache = SvgPathCache::with_capacity(3);
    let a = "M 0 0 L 1 0";
    let b = "M 0 0 L 2 0";
    let c = "M 0 0 L 3 0";
    let d = "M 0 0 L 4 0";
    let e = "M 0 0 L 5 0";

    cache.get_or_parse(a, 0.25).unwrap();
    cache.get_or_parse(b, 0.25).unwrap();
    cache.get_or_parse(c, 0.25).unwrap();
    // 提升 a 与 b，使 c 成为最冷条目（LRU 尾）。
    cache.get_or_parse(a, 0.25).unwrap();
    cache.get_or_parse(b, 0.25).unwrap();

    // 插入 d 应淘汰 c。
    cache.get_or_parse(d, 0.25).unwrap();
    assert!(!cache.contains(c, 0.25));
    assert!(cache.contains(a, 0.25));
    assert!(cache.contains(b, 0.25));
    assert!(cache.contains(d, 0.25));

    // 插入 e 应淘汰 a（此时最冷）。
    cache.get_or_parse(e, 0.25).unwrap();
    assert!(!cache.contains(a, 0.25));
    assert!(cache.contains(b, 0.25));
    assert!(cache.contains(d, 0.25));
    assert!(cache.contains(e, 0.25));
}
