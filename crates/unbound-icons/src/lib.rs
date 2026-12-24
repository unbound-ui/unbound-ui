//! `unbound-icons`：统一图标数据模型、物理像素矢量光栅化管线与隔离 LRU 图标图集（ADR-0078）。
//!
//! 本 crate 保持纯 CPU、零 GPU 依赖，可跨平台无头单测，供 `unbound-widgets`、
//! `unbound-app` 与 `unbound-ui` 共同消费。

pub mod atlas;
pub mod duotone;
pub mod fluent;
pub mod fluent_color;
pub mod raster;
pub mod rig;
pub mod types;

pub use atlas::{
    ICON_ATLAS_PAGE_SIZE, ICON_R8_BASE_LAYER, ICON_R8_MAX_PAGES, ICON_RGBA8_BASE_LAYER,
    ICON_RGBA8_MAX_PAGES, IconAtlas, IconAtlasFormat, IconAtlasPackingItem, IconAtlasSlot,
    IconAtlasStats, IconAtlasUpload, IconCacheKey, IconContentKey, IconRasterMode,
    hash_icon_content_128,
};
pub use duotone::{DuotonePreset, DuotonePresetCategory};
pub use fluent::{FluentGlyphSpec, FluentIcon, FluentIconCategory};
pub use fluent_color::{FluentColorCategory, FluentColorIcon};
pub use raster::{
    MAX_ICON_ATLAS_DIM, SemanticSvgLayers, apply_alpha_bleeding_1pass, decode_png_rgba8,
    hash_bytes_fnv1a64, hash_extend_fnv1a64, pack_r8_with_padding, pack_rgba_alpha_mask_padded,
    pack_rgba_straight_padded_bleed, path_source_to_svg, physical_icon_size, rasterize_path_r8,
    rasterize_svg_r8, rasterize_svg_rgba8, resize_rgba8_bilinear, split_semantic_svg_layers,
    unpremultiply_rgba8,
};
pub use rig::{
    CustomIconRig, CustomIconRigLayer, IconMotionRig, LayeredRigSpec, MAX_KEYFRAMES, RIG_BELL,
    RIG_CUT, RIG_DELETE, RIG_DOWNLOAD, RIG_FILTER, RIG_FIT_TO_SCREEN, RIG_FULLSCREEN, RIG_GROUP,
    RIG_LAYERS, RIG_LOCK, RIG_PIN, RIG_SEARCH, RIG_SETTINGS, RIG_SHIELD, RIG_SLIDERS, RIG_SORT,
    RIG_SORT_ASC, RIG_SORT_DESC, RIG_SPARKLES, RIG_SUN, RIG_UNLOCK, RIG_UPLOAD, RIG_VIEW_BOX_20,
    RIG_VOLUME, RIG_VOLUME_MUTE, RIG_ZOOM_IN, RIG_ZOOM_OUT, RigKeyframe, RigLayerMotion,
    RigLayerPathSpec, RigLayerSample, RigLayerSpec, RigWaveform,
};
pub use types::{
    AnimatedIconPreset, AnimatedIconSource, BitmapIconSource, FillRule, FontIconFamily,
    FontIconLayer, FontIconSource, IconFilterMode, IconImageData, IconLayer, IconLayerColor,
    IconLayerSource, IconLayerTransform, IconObjectFit, IconRenderOptions, IconSource, IconVariant,
    ImageIconSource, LayeredIconSource, LineCap, LineJoin, PathIconSource, PathPaint, StockIconId,
    SvgColorMode, SvgData, SvgIconSource, Symbol, SymbolIconSource, SystemIconKind,
    SystemIconSource,
};

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use unbound_theme::Token;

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
    fn all_47_duotone_presets_use_icon_semantic_tokens_and_rasterize_non_empty() {
        assert_eq!(DuotonePreset::ALL.len(), 47);
        let mut names = HashSet::new();
        for &preset in DuotonePreset::ALL {
            assert!(
                names.insert(preset.name()),
                "duplicate DuotonePreset name: {}",
                preset.name()
            );
            let layered = preset.to_layered_source();
            assert_eq!(layered.layers.len(), 2, "{preset:?} must have 2 layers");
            for (idx, layer) in layered.layers.iter().enumerate() {
                assert!(
                    matches!(
                        layer.color,
                        IconLayerColor::Token(Token::ICON_PRIMARY)
                            | IconLayerColor::Token(Token::ICON_ACCENT)
                            | IconLayerColor::Secondary
                            | IconLayerColor::AccentSoft
                    ),
                    "{preset:?} layer {idx} must consume dedicated icon semantic tokens, got {:?}",
                    layer.color
                );
                let IconLayerSource::Path(ref path) = layer.source else {
                    panic!("{preset:?} layer {idx} expected Path");
                };
                let buf = rasterize_path_r8(path, 20, 20).expect("duotone layer raster");
                let non_zero = buf.iter().filter(|&&a| a > 0).count();
                assert!(non_zero > 0, "{preset:?} layer {idx} produced empty mask");
            }
        }

        // 专项校验 DuotonePreset::Star 双层语义着色（Secondary 外框 + ICON_ACCENT 星心，零硬编码色）
        let star = DuotonePreset::Star.to_layered_source();
        assert_eq!(star.layers.len(), 2);
        assert_eq!(star.layers[0].color, IconLayerColor::Secondary);
        assert_eq!(
            star.layers[1].color,
            IconLayerColor::Token(Token::ICON_ACCENT)
        );
        assert_eq!(DuotonePreset::Star.name(), "Star");
        assert_eq!(
            DuotonePreset::Star.category(),
            DuotonePresetCategory::ViewerAndMedia
        );
    }

    #[test]
    fn all_44_fluent_color_icons_meet_svg_budget_rasterize_and_bind_fallback() {
        assert_eq!(FluentColorIcon::ALL.len(), 44);
        let mut names = HashSet::new();
        let mut settings_count = 0usize;
        let mut files_count = 0usize;

        for &icon in FluentColorIcon::ALL {
            assert!(
                names.insert(icon.name()),
                "duplicate FluentColorIcon name: {}",
                icon.name()
            );
            match icon.category() {
                FluentColorCategory::Settings => settings_count += 1,
                FluentColorCategory::FilesAndWorkspace => files_count += 1,
            }

            let svg = icon.svg();
            assert!(
                svg.contains(r#"viewBox="0 0 20 20""#),
                "{icon:?} must use canonical 20x20 viewBox"
            );

            // 预算守卫：每项 <= 6 个图形元素、1..=2 个渐变。
            let shape_count = ["<path", "<rect", "<circle", "<ellipse", "<polygon", "<line"]
                .iter()
                .map(|tag| svg.matches(tag).count())
                .sum::<usize>();
            let gradient_count =
                svg.matches("<linearGradient").count() + svg.matches("<radialGradient").count();
            assert!(
                (1..=6).contains(&shape_count),
                "{icon:?} shape count {shape_count} must be in 1..=6"
            );
            assert!(
                (1..=2).contains(&gradient_count),
                "{icon:?} gradient count {gradient_count} must be in 1..=2"
            );

            // 全量 RGBA8 光栅化非空 Alpha 像素验证。
            for dim in [20u32, 32u32] {
                let rgba = rasterize_svg_rgba8(svg, dim, dim)
                    .unwrap_or_else(|| panic!("{icon:?} failed RGBA8 rasterization at {dim}px"));
                assert_eq!(rgba.len(), ((dim + 2) * (dim + 2) * 4) as usize);
                let non_zero_alpha = rgba.chunks_exact(4).filter(|px| px[3] > 0).count();
                assert!(
                    non_zero_alpha > 0,
                    "{icon:?} at {dim}px produced empty alpha channel"
                );
            }

            // 编译期穷举绑定的 fallback_fluent() 也必须可无损光栅化。
            let fb_svg = icon.fallback_fluent().to_svg(IconVariant::Regular);
            let fb_mask = rasterize_svg_r8(&fb_svg, 20, 20)
                .unwrap_or_else(|| panic!("{icon:?} fallback {:?} failed", icon.fallback_fluent()));
            assert!(
                fb_mask.iter().any(|&a| a > 0),
                "{icon:?} fallback {:?} produced empty mask",
                icon.fallback_fluent()
            );
        }

        assert_eq!(settings_count, 21);
        assert_eq!(files_count, 23);
    }

    #[test]
    fn icon_render_options_default_keeps_text_primary_and_auto_filter() {
        let opts = IconRenderOptions::default();
        assert_eq!(opts.color, Token::TEXT_PRIMARY);
        assert_eq!(opts.filter, IconFilterMode::Auto);
        assert_eq!(
            opts.with_filter(IconFilterMode::Bilinear).filter,
            IconFilterMode::Bilinear
        );

        assert_eq!(
            IconLayerColor::Secondary.resolve(opts),
            Token::ICON_SECONDARY
        );
        assert_eq!(
            IconLayerColor::AccentSoft.resolve(opts),
            Token::ICON_ACCENT_SOFT
        );
        let disabled = opts.with_disabled(true);
        assert_eq!(
            IconLayerColor::Secondary.resolve(disabled),
            Token::TEXT_DISABLED
        );
        assert_eq!(
            IconLayerColor::AccentSoft.resolve(disabled),
            Token::TEXT_DISABLED
        );

        assert_eq!(
            IconSource::from(FluentColorIcon::Home),
            IconSource::FluentColor(FluentColorIcon::Home)
        );
        assert_eq!(
            IconSource::from(DuotonePreset::NewFolder),
            IconSource::duotone(DuotonePreset::NewFolder)
        );
    }

    #[test]
    fn node_level_split_semantic_svg_handles_group_inheritance_and_three_slots() {
        // 1. `<g fill="currentColor">` 祖先继承：左侧矩形继承 primary，右侧矩形显式覆写 accent。
        let inherited_svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g fill="currentColor"><rect x="2" y="2" width="6" height="16"/><rect x="12" y="2" width="6" height="16" fill="var(--accent-color)"/></g></svg>"#;
        let layers = split_semantic_svg_layers(inherited_svg);
        assert!(layers.secondary.is_none());

        let p_mask = rasterize_svg_r8(&layers.primary, 20, 20).expect("primary raster");
        let a_mask = rasterize_svg_r8(&layers.accent, 20, 20).expect("accent raster");
        let px_at = |mask: &[u8], x: usize, y: usize| mask[(y + 1) * 22 + (x + 1)];

        // 左侧中心 (5, 10) 只出现在 primary；右侧中心 (15, 10) 只出现在 accent（不得被祖先 <g> 误删）。
        assert!(px_at(&p_mask, 5, 10) > 200);
        assert_eq!(px_at(&p_mask, 15, 10), 0);
        assert!(px_at(&a_mask, 15, 10) > 200);
        assert_eq!(px_at(&a_mask, 5, 10), 0);

        // 2. 3 语义槽（primary / accent / secondary）+ 祖先描边继承，映射到 DuotoneLayer(0..=2)。
        let tri_slot_svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g fill="none" stroke="currentColor" stroke-width="2"><line x1="2" y1="4" x2="18" y2="4"/><line x1="2" y1="10" x2="18" y2="10" stroke="var(--accent-color)"/><line x1="2" y1="16" x2="18" y2="16" stroke="var(--secondary-color)"/></g></svg>"#;
        let tri = split_semantic_svg_layers(tri_slot_svg);
        let secondary_svg = tri
            .secondary
            .as_deref()
            .expect("3-slot SVG must emit secondary layer");

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let hash = hash_bytes_fnv1a64(tri_slot_svg.as_bytes());
        for (slot_idx, layer_svg) in [tri.primary.as_str(), tri.accent.as_str(), secondary_svg]
            .into_iter()
            .enumerate()
        {
            let mask = rasterize_svg_r8(layer_svg, 20, 20).expect("tri-slot raster");
            let y_row = match slot_idx {
                0 => 4,
                1 => 10,
                _ => 16,
            };
            assert!(
                px_at(&mask, 10, y_row) > 200,
                "slot {slot_idx} must keep its stroke at y={y_row}"
            );
            let key = IconCacheKey {
                source_hash: hash,
                phys_w: 20,
                phys_h: 20,
                mode: IconRasterMode::DuotoneLayer(slot_idx as u8),
            };
            assert!(atlas.get_or_insert_r8(key, || Some(mask)).is_some());
        }
        assert_eq!(atlas.stats().r8_entries, 3);

        // 3. 内联 style 同时包含主色填充与强调色描边。
        let style_svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><rect x="4" y="4" width="12" height="12" style="fill: currentColor; stroke: var(--accent-color); stroke-width: 2"/></svg>"#;
        let styled = split_semantic_svg_layers(style_svg);
        let sp = rasterize_svg_r8(&styled.primary, 20, 20).expect("style primary");
        let sa = rasterize_svg_r8(&styled.accent, 20, 20).expect("style accent");
        assert!(px_at(&sp, 10, 10) > 200);
        assert_eq!(px_at(&sa, 10, 10), 0);
        assert!(px_at(&sa, 4, 10) > 200);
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

    #[test]
    fn desktop_extension_fluent_icons_roundtrip_name_category_and_rasterize() {
        let cases = [
            (
                FluentIcon::RotateCcw,
                "RotateCcw",
                FluentIconCategory::Actions,
            ),
            (
                FluentIcon::FlipHorizontal,
                "FlipHorizontal",
                FluentIconCategory::Editing,
            ),
            (
                FluentIcon::FlipVertical,
                "FlipVertical",
                FluentIconCategory::Editing,
            ),
            (FluentIcon::SaveAs, "SaveAs", FluentIconCategory::Actions),
            (
                FluentIcon::Duplicate,
                "Duplicate",
                FluentIconCategory::Actions,
            ),
            (
                FluentIcon::SelectAll,
                "SelectAll",
                FluentIconCategory::Actions,
            ),
            (
                FluentIcon::SelectInvert,
                "SelectInvert",
                FluentIconCategory::Actions,
            ),
            (
                FluentIcon::AlignLeft,
                "AlignLeft",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::AlignCenterH,
                "AlignCenterH",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::AlignRight,
                "AlignRight",
                FluentIconCategory::Layout,
            ),
            (FluentIcon::AlignTop, "AlignTop", FluentIconCategory::Layout),
            (
                FluentIcon::AlignCenterV,
                "AlignCenterV",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::AlignBottom,
                "AlignBottom",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::DistributeH,
                "DistributeH",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::DistributeV,
                "DistributeV",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::BringToFront,
                "BringToFront",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::SendToBack,
                "SendToBack",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::BringForward,
                "BringForward",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::SendBackward,
                "SendBackward",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::FitToScreen,
                "FitToScreen",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::ActualSize,
                "ActualSize",
                FluentIconCategory::Layout,
            ),
            (FluentIcon::FitWidth, "FitWidth", FluentIconCategory::Layout),
            (
                FluentIcon::FitHeight,
                "FitHeight",
                FluentIconCategory::Layout,
            ),
            (FluentIcon::DotGrid, "DotGrid", FluentIconCategory::Layout),
            (FluentIcon::Minimap, "Minimap", FluentIconCategory::Layout),
            (FluentIcon::Extract, "Extract", FluentIconCategory::Files),
            (FluentIcon::Masonry, "Masonry", FluentIconCategory::Layout),
            (
                FluentIcon::LayoutRow,
                "LayoutRow",
                FluentIconCategory::Layout,
            ),
            (
                FluentIcon::LayoutColumn,
                "LayoutColumn",
                FluentIconCategory::Layout,
            ),
        ];

        assert_eq!(FluentIcon::from_name("NonExistentIcon"), None);
        for (icon, expected_name, expected_cat) in cases {
            assert!(FluentIcon::ALL.contains(&icon));
            assert_eq!(icon.name(), expected_name);
            assert_eq!(FluentIcon::from_name(expected_name), Some(icon));
            assert_eq!(icon.category(), expected_cat);
            let svg = icon.to_svg(IconVariant::Regular);
            let mask = rasterize_svg_r8(&svg, 20, 20)
                .unwrap_or_else(|| panic!("{expected_name} failed to rasterize"));
            assert!(
                mask.iter().any(|&a| a > 0),
                "{expected_name} produced empty raster mask"
            );
        }
    }

    #[test]
    fn fluent_name_and_extension_lookup_reject_malformed_and_control_inputs() {
        for &icon in FluentIcon::ALL {
            assert_eq!(FluentIcon::from_name(icon.name()), Some(icon));
        }
        assert_eq!(FluentIcon::from_name("  Home  "), Some(FluentIcon::Home));
        for bad in [
            "",
            "   ",
            "Home\0",
            "Ho\x07me",
            "\x1b[31mHome",
            "Home/../../etc",
            "\u{4E3B}\u{9875}",
            &"A".repeat(64),
        ] {
            assert_eq!(FluentIcon::from_name(bad), None, "bad name={bad:?}");
        }

        assert_eq!(FluentIcon::from_extension(".PNG"), FluentIcon::Image);
        assert_eq!(FluentIcon::from_extension("  ..rs  "), FluentIcon::FileCode);
        assert_eq!(FluentIcon::from_extension("DOCX"), FluentIcon::FileText);
        for bad_ext in [
            "",
            "   ",
            "png\0",
            ".rs\x01",
            "p/ng",
            "\u{56FE}\u{7247}",
            &"x".repeat(64),
        ] {
            assert_eq!(
                FluentIcon::from_extension(bad_ext),
                FluentIcon::File,
                "bad ext={bad_ext:?}"
            );
        }
    }

    #[test]
    fn raster_and_svg_parsers_harden_malformed_inputs_and_overflow_bounds() {
        // Malformed tags with stray `/` must not trigger an infinite loop in attribute parsing.
        let stray_slash_svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><path / d="M2 2H18V18H2Z" /=1 fill="currentColor" / /></svg>"#;
        let split = split_semantic_svg_layers(stray_slash_svg);
        assert!(split.primary.contains("M2 2H18V18H2Z"));
        assert!(split.secondary.is_none());

        // SVGs with NUL bytes or out-of-range dimensions safely return None.
        assert!(rasterize_svg_r8("<svg>\0</svg>", 20, 20).is_none());
        assert!(rasterize_svg_r8(r#"<svg viewBox="0 0 20 20"/>"#, 0, 20).is_none());
        assert!(
            rasterize_svg_r8(r#"<svg viewBox="0 0 20 20"/>"#, MAX_ICON_ATLAS_DIM + 1, 20).is_none()
        );

        // PathIconSource sanitizes non-finite viewBox, non-finite stroke width, and control/XML-unsafe chars.
        let bad_path = PathIconSource {
            data: std::borrow::Cow::Borrowed("M0 0\"<script>\x01Z"),
            view_box: unbound_math::Rect::new(f32::NAN, f32::INFINITY, f32::NAN, -5.0),
            paint: PathPaint::Stroke {
                width: f32::NAN,
                cap: LineCap::Round,
                join: LineJoin::Round,
            },
        };
        let svg = path_source_to_svg(&bad_path);
        assert!(!svg.contains("NaN") && !svg.contains("inf"));
        assert!(!svg.contains("<script>") && !svg.contains('\x01'));
        assert!(svg.contains(r#"viewBox="0 0 1 1""#));

        // Extreme dimensions and truncated pixel buffers return empty without panicking.
        assert!(pack_r8_with_padding(&[], u32::MAX, 1).is_empty());
        assert!(pack_rgba_alpha_mask_padded(&[], u32::MAX, 1).is_empty());
        assert!(pack_rgba_straight_padded_bleed(&[], u32::MAX, 1).is_empty());
        let mut empty_buf = [0u8; 4];
        apply_alpha_bleeding_1pass(&mut empty_buf, u32::MAX, 4);
        assert!(resize_rgba8_bilinear(&[255u8; 4], 4, 4, 2, 2).is_empty());
        assert!(resize_rgba8_bilinear(&[255u8; 4], 4, 4, 4, 4).is_empty());

        // Opacity and animation progress guard against NaN propagation.
        let opts = IconRenderOptions::default().with_opacity(f32::NAN);
        assert_eq!(opts.opacity, 1.0);
        let layer = IconLayer::new(
            IconLayerSource::Fluent {
                icon: FluentIcon::Home,
                variant: IconVariant::Regular,
            },
            IconLayerColor::Foreground,
        )
        .with_opacity(f32::NAN);
        assert_eq!(layer.opacity, 1.0);
        let anim = AnimatedIconSource::new(
            AnimatedIconPreset::EyeBlink {
                slash_progress: f32::NAN,
            },
            f32::NAN,
        );
        assert_eq!(anim.effective_progress(false), 0.0);
        assert_eq!(anim.preset.effective_slash_progress(false), Some(0.0));
    }
}
