//! 多语义 SVG 节点级拆层与异常回退契约测试（公开 API）。
//!
//! 覆盖：
//! 1. 多层嵌套 `<g>` 属性继承、内联 `style` 优先级覆写、`fill="inherit"`/`fill="none"` 边界；
//! 2. 3 语义槽（`primary` / `accent` / `secondary`）的全部等价别名与单/双引号属性；
//! 3. 空字符串、空白、截断 XML、非法标记、仅 `<defs>` 与零尺寸 SVG 的无 panic 安全回退。

use unbound_icons::{
    FluentColorIcon, IconAtlas, IconCacheKey, IconRasterMode, IconVariant, hash_bytes_fnv1a64,
    rasterize_svg_r8, rasterize_svg_rgba8, split_semantic_svg_layers,
};

fn alpha_at(mask: &[u8], phys_w: usize, x: usize, y: usize) -> u8 {
    mask[(y + 1) * (phys_w + 2) + (x + 1)]
}

#[test]
fn nested_group_inheritance_and_inline_style_precedence_split_cleanly_into_three_slots() {
    // 外层 <g> 指定 primary，中层 <g> 覆盖为 secondary，子图形分别测试：
    // - 显式 fill="inherit" 继承 secondary；
    // - 同元素 presentation fill="currentColor" 被内联 style="fill: var(--icon-accent)" 覆写为 accent；
    // - 显式 fill="none" 搭配内联 stroke="var(--primary-color)" 仅落入 primary 描边槽。
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
        <g fill="currentColor">
            <rect x="1" y="2" width="5" height="20"/>
            <g fill='var(--icon-secondary)'>
                <rect x="8" y="2" width="5" height="20" fill="inherit"/>
                <rect x="15" y="2" width="5" height="20" fill="currentColor" style="fill: var(--icon-accent); opacity: 1"/>
            </g>
            <line x1="22" y1="2" x2="22" y2="22" fill="none" style="stroke: var(--primary-color); stroke-width: 2"/>
        </g>
    </svg>"#;

    let layers = split_semantic_svg_layers(svg);
    let secondary = layers
        .secondary
        .as_deref()
        .expect("3-slot SVG with nested secondary group must produce secondary layer");

    let primary_mask = rasterize_svg_r8(&layers.primary, 24, 24).expect("primary mask");
    let accent_mask = rasterize_svg_r8(&layers.accent, 24, 24).expect("accent mask");
    let secondary_mask = rasterize_svg_r8(secondary, 24, 24).expect("secondary mask");

    // 左侧矩形 (3, 12) 仅属于 primary。
    assert!(alpha_at(&primary_mask, 24, 3, 12) > 200);
    assert_eq!(alpha_at(&accent_mask, 24, 3, 12), 0);
    assert_eq!(alpha_at(&secondary_mask, 24, 3, 12), 0);

    // 中间矩形 (10, 12) 通过 fill="inherit" 继承 secondary，仅属于 secondary。
    assert_eq!(alpha_at(&primary_mask, 24, 10, 12), 0);
    assert_eq!(alpha_at(&accent_mask, 24, 10, 12), 0);
    assert!(alpha_at(&secondary_mask, 24, 10, 12) > 200);

    // 右侧矩形 (17, 12) 内联 style 优先级高于 presentation fill，仅属于 accent。
    assert_eq!(alpha_at(&primary_mask, 24, 17, 12), 0);
    assert!(alpha_at(&accent_mask, 24, 17, 12) > 200);
    assert_eq!(alpha_at(&secondary_mask, 24, 17, 12), 0);

    // 最右竖线 (22, 12) 仅属于 primary 描边槽。
    assert!(alpha_at(&primary_mask, 24, 22, 12) > 200);
    assert_eq!(alpha_at(&accent_mask, 24, 22, 12), 0);
    assert_eq!(alpha_at(&secondary_mask, 24, 22, 12), 0);
}

#[test]
fn semantic_svg_aliases_and_case_insensitivity_route_to_expected_slots() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
        <rect x="2" y="2" width="5" height="20" FILL="var(--icon-primary)"/>
        <rect x="9" y="2" width="5" height="20" fill="accentColor"/>
        <rect x="16" y="2" width="5" height="20" fill="secondaryColor"/>
    </svg>"#;

    let layers = split_semantic_svg_layers(svg);
    let secondary = layers
        .secondary
        .as_deref()
        .expect("secondaryColor alias must activate secondary layer");

    let primary_mask = rasterize_svg_r8(&layers.primary, 24, 24).expect("primary mask");
    let accent_mask = rasterize_svg_r8(&layers.accent, 24, 24).expect("accent mask");
    let secondary_mask = rasterize_svg_r8(secondary, 24, 24).expect("secondary mask");

    assert!(alpha_at(&primary_mask, 24, 4, 12) > 200);
    assert_eq!(alpha_at(&accent_mask, 24, 4, 12), 0);
    assert_eq!(alpha_at(&secondary_mask, 24, 4, 12), 0);

    assert!(alpha_at(&accent_mask, 24, 11, 12) > 200);
    assert_eq!(alpha_at(&primary_mask, 24, 11, 12), 0);
    assert_eq!(alpha_at(&secondary_mask, 24, 11, 12), 0);

    assert!(alpha_at(&secondary_mask, 24, 18, 12) > 200);
    assert_eq!(alpha_at(&primary_mask, 24, 18, 12), 0);
    assert_eq!(alpha_at(&accent_mask, 24, 18, 12), 0);
}

#[test]
fn malformed_empty_and_zero_sized_svgs_fallback_without_panic() {
    let invalid_inputs = [
        "",
        "   \n\t  ",
        "<<<not-valid-xml>>>",
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g fill="currentColor"><rect x="1" y="1""#,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="0" height="0"><rect width="10" height="10" fill="currentColor"/></svg>"#,
        r#"<!-- unclosed comment <svg><rect/></svg>"#,
    ];

    for raw in invalid_inputs {
        let layers = split_semantic_svg_layers(raw);
        assert!(
            rasterize_svg_r8(&layers.primary, 20, 20).is_none(),
            "malformed primary layer must safely return None for input: {raw:?}"
        );
        assert!(
            rasterize_svg_r8(&layers.accent, 20, 20).is_none(),
            "malformed accent layer must safely return None for input: {raw:?}"
        );
        if let Some(sec) = &layers.secondary {
            assert!(
                rasterize_svg_r8(sec, 20, 20).is_none(),
                "malformed secondary layer must safely return None for input: {raw:?}"
            );
        }
        assert!(
            rasterize_svg_rgba8(raw, 20, 20).is_none(),
            "malformed multicolor SVG must safely return None for input: {raw:?}"
        );
    }

    // 仅含 <defs> 的合法空 SVG：拆层不 panic、无 secondary 槽，光栅化返回全透明掩码。
    let defs_only = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><defs><linearGradient id="g"><stop offset="0" stop-color="#fff"/></linearGradient></defs></svg>"##;
    let defs_layers = split_semantic_svg_layers(defs_only);
    assert!(defs_layers.secondary.is_none());
    let defs_mask = rasterize_svg_r8(&defs_layers.primary, 20, 20).expect("defs-only svg is valid");
    assert!(
        defs_mask.iter().all(|&a| a == 0),
        "defs-only SVG must not draw any non-zero alpha pixels"
    );
}

#[test]
fn fluent_color_r8_and_rgba8_atlas_keys_remain_isolated() {
    let mut atlas = IconAtlas::new();
    atlas.begin_frame(1);

    let icon = FluentColorIcon::Settings;
    let rgba_hash = hash_bytes_fnv1a64(icon.svg().as_bytes());
    let fallback_svg = icon.fallback_fluent().to_svg(IconVariant::Regular);
    let r8_hash = hash_bytes_fnv1a64(fallback_svg.as_bytes());

    let rgba_key = IconCacheKey {
        source_hash: rgba_hash,
        phys_w: 20,
        phys_h: 20,
        mode: IconRasterMode::Multicolor,
    };
    let r8_key = IconCacheKey {
        source_hash: r8_hash,
        phys_w: 20,
        phys_h: 20,
        mode: IconRasterMode::Monochrome,
    };

    let rgba_slot = atlas
        .get_or_insert_rgba8(rgba_key, || rasterize_svg_rgba8(icon.svg(), 20, 20))
        .expect("rgba8 slot");
    let r8_slot = atlas
        .get_or_insert_r8(r8_key, || rasterize_svg_r8(&fallback_svg, 20, 20))
        .expect("r8 slot");

    assert_ne!(rgba_slot.layer, r8_slot.layer);
    assert_eq!(atlas.stats().rgba8_entries, 1);
    assert_eq!(atlas.stats().r8_entries, 1);
}
