//! `unbound-icons`：统一图标数据模型、物理像素矢量光栅化管线与隔离 LRU 图标图集（ADR-0078）。
//!
//! 本 crate 保持纯 CPU、零 GPU 依赖，可跨平台无头单测，供 `unbound-widgets`、
//! `unbound-app` 与 `unbound-ui` 共同消费。

pub mod atlas;
pub mod duotone;
pub mod fluent;
pub mod raster;
pub mod types;

pub use atlas::{
    ICON_ATLAS_PAGE_SIZE, ICON_R8_BASE_LAYER, ICON_R8_MAX_PAGES, ICON_RGBA8_BASE_LAYER,
    ICON_RGBA8_MAX_PAGES, IconAtlas, IconAtlasFormat, IconAtlasPackingItem, IconAtlasSlot,
    IconAtlasStats, IconAtlasUpload, IconCacheKey, IconRasterMode,
};
pub use duotone::DuotonePreset;
pub use fluent::{FluentGlyphSpec, FluentIcon, FluentIconCategory};
pub use raster::{
    MAX_ICON_ATLAS_DIM, apply_alpha_bleeding_1pass, decode_png_rgba8, hash_bytes_fnv1a64,
    hash_extend_fnv1a64, pack_r8_with_padding, pack_rgba_alpha_mask_padded,
    pack_rgba_straight_padded_bleed, path_source_to_svg, physical_icon_size, rasterize_path_r8,
    rasterize_svg_r8, rasterize_svg_rgba8, resize_rgba8_bilinear, split_semantic_svg_layers,
    unpremultiply_rgba8,
};
pub use types::{
    AnimatedIconPreset, AnimatedIconSource, BitmapIconSource, FillRule, FontIconFamily,
    FontIconLayer, FontIconSource, IconImageData, IconLayer, IconLayerColor, IconLayerSource,
    IconObjectFit, IconRenderOptions, IconSource, IconVariant, ImageIconSource, LayeredIconSource,
    LineCap, LineJoin, PathIconSource, PathPaint, StockIconId, SvgColorMode, SvgData,
    SvgIconSource, Symbol, SymbolIconSource, SystemIconKind, SystemIconSource,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_fluent_icons_rasterize_non_empty_at_16_and_24() {
        for &icon in FluentIcon::ALL {
            for variant in [IconVariant::Regular, IconVariant::Filled] {
                let svg = icon.to_svg(variant);
                for dim in [16u32, 24u32] {
                    let buf = rasterize_svg_r8(&svg, dim, dim).unwrap_or_else(|| {
                        panic!("icon {:?} ({:?}) failed to rasterize", icon, variant)
                    });
                    assert_eq!(buf.len(), ((dim + 2) * (dim + 2)) as usize);
                    let non_zero = buf.iter().filter(|&&a| a > 0).count();
                    assert!(
                        non_zero > 0,
                        "icon {:?} ({:?}) at {dim}px produced empty mask",
                        icon,
                        variant
                    );
                }
            }
        }
    }

    #[test]
    fn refresh_icon_scales_cleanly_across_dpis() {
        let svg = FluentIcon::Refresh.to_svg(IconVariant::Regular);
        for dim in [16u32, 20, 24, 32] {
            let buf = rasterize_svg_r8(&svg, dim, dim).expect("refresh rasterization");
            let solid = buf.iter().filter(|&&a| a >= 180).count();
            assert!(
                solid >= (dim as usize),
                "refresh at {dim}px should have crisp solid stroke pixels, got {solid}"
            );
        }
    }

    #[test]
    fn all_duotone_presets_produce_two_non_empty_layers() {
        for &preset in DuotonePreset::ALL {
            let layered = preset.to_layered_source();
            assert_eq!(layered.layers.len(), 2, "{preset:?} must have 2 layers");
            for (idx, layer) in layered.layers.iter().enumerate() {
                let IconLayerSource::Path(ref path) = layer.source else {
                    panic!("{preset:?} layer {idx} expected Path");
                };
                let buf = rasterize_path_r8(path, 20, 20).expect("duotone layer raster");
                let non_zero = buf.iter().filter(|&&a| a > 0).count();
                assert!(non_zero > 0, "{preset:?} layer {idx} produced empty mask");
            }
        }
    }

    #[test]
    fn unpremultiply_and_alpha_bleeding_preserve_zero_alpha_halo_free() {
        // 3x3 图像：中心像素为纯白预乘，周围全透明。
        let mut straight = vec![0u8; 3 * 3 * 4];
        let pm = [200u8, 100, 50, 200];
        let mut center = [0u8; 4];
        unpremultiply_rgba8(&pm, &mut center);
        assert_eq!(center[0], 255);
        assert_eq!(center[3], 200);
        straight[4 * 4..4 * 4 + 4].copy_from_slice(&center);

        apply_alpha_bleeding_1pass(&mut straight, 3, 3);
        // 邻接透明像素应继承中心 RGB 且保持 alpha == 0。
        assert_eq!(straight[0], 255);
        assert_eq!(straight[3], 0);
    }

    #[test]
    fn icon_atlas_isolates_layers_and_zero_reraster_on_cache_hit() {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let key_r8 = IconCacheKey {
            source_hash: 42,
            phys_w: 20,
            phys_h: 20,
            mode: IconRasterMode::Monochrome,
        };
        let slot1 = atlas
            .get_or_insert_r8(key_r8, || Some(vec![255u8; 22 * 22]))
            .expect("insert r8");
        assert!(
            (ICON_R8_BASE_LAYER..ICON_R8_BASE_LAYER + ICON_R8_MAX_PAGES).contains(&slot1.layer)
        );
        assert_eq!(atlas.stats().rasterizations, 1);

        // 再次命中（模拟切换主题/Accent）不得触发重光栅化。
        atlas.begin_frame(2);
        let slot2 = atlas
            .get_or_insert_r8(key_r8, || panic!("should not reraster on cache hit"))
            .expect("hit r8");
        assert_eq!(slot1, slot2);
        assert_eq!(atlas.stats().rasterizations, 1);
        assert_eq!(atlas.stats().cache_hits, 1);

        let key_rgba = IconCacheKey {
            source_hash: 99,
            phys_w: 20,
            phys_h: 20,
            mode: IconRasterMode::Multicolor,
        };
        let slot_rgba = atlas
            .get_or_insert_rgba8(key_rgba, || Some(vec![255u8; 22 * 22 * 4]))
            .expect("insert rgba");
        assert!(
            (ICON_RGBA8_BASE_LAYER..ICON_RGBA8_BASE_LAYER + ICON_RGBA8_MAX_PAGES)
                .contains(&slot_rgba.layer)
        );
        assert_eq!(atlas.take_pending_uploads().len(), 2);
        assert!(!atlas.has_pending_uploads());

        atlas.clear();
        assert_eq!(atlas.stats().r8_entries, 0);
        assert_eq!(atlas.stats().rgba8_entries, 0);
    }

    #[test]
    fn inspect_and_panel_bottom_icons_fulfill_metadata_and_raster_contract() {
        let cases = [
            (FluentIcon::Inspect, "Inspect", FluentIconCategory::System),
            (
                FluentIcon::PanelBottom,
                "PanelBottom",
                FluentIconCategory::Layout,
            ),
        ];

        for (icon, expected_name, expected_category) in cases {
            assert!(
                FluentIcon::ALL.contains(&icon),
                "{expected_name} must be registered in FluentIcon::ALL"
            );
            assert_eq!(icon.name(), expected_name);
            assert_eq!(icon.category(), expected_category);

            let spec = icon.spec();
            assert!(
                spec.view_box > 0.0,
                "{expected_name} view_box must be positive"
            );
            assert!(
                !spec.regular_d.trim().is_empty(),
                "{expected_name} must declare a non-empty vector path"
            );

            for variant in [IconVariant::Regular, IconVariant::Filled] {
                let svg = icon.to_svg(variant);
                assert!(
                    svg.contains("<svg") && svg.contains(spec.regular_d),
                    "{expected_name} ({variant:?}) SVG must embed its path spec"
                );
                for dim in [16u32, 20u32] {
                    let mask = rasterize_svg_r8(&svg, dim, dim).unwrap_or_else(|| {
                        panic!("{expected_name} ({variant:?}) failed to rasterize at {dim}px")
                    });
                    assert!(
                        mask.iter().any(|&a| a > 0),
                        "{expected_name} ({variant:?}) at {dim}px produced an empty mask"
                    );
                }
            }
        }
    }
}
