//! 统一图标渲染管线（ADR-0078）端到端回归测试套件。
//!
//! 覆盖以下五项核心不变量与回归防线：
//! 1. `AddressBar` 刷新图标与导航按钮光学尺寸一致性（杜绝 32px 放大回归）；
//! 2. 多 DPI 缩放比（`1.0 / 1.25 / 1.5 / 1.75 / 2.0`）下物理像素原点与尺寸 1:1 对齐；
//! 3. 主题前景色与强调色切换零重光栅化（`rasterizations` 恒定且 `cache_hits` 递增）；
//! 4. 6 大 WinUI 3 图标控件（`PathIcon`、`BitmapIcon`、`ImageIcon`、`AnimatedIcon`、`SymbolIcon`、`FontIcon`）真实数据源渲染与降级路径；
//! 5. 浮层（`OverlaySurface::icons`）经 `IconEmitContext::resolve_overlay` 解析后的裁剪索引与 Z 序传播。

use std::sync::Arc;

use unbound_gpu::data::{GpuClipNode, GpuPayload, GpuPrimitiveInstance, PrimType};
use unbound_icons::{
    AnimatedIconPreset, AnimatedIconSource, BitmapIconSource, DuotonePreset, FluentIcon,
    FontIconSource, ICON_R8_BASE_LAYER, ICON_R8_MAX_PAGES, ICON_RGBA8_BASE_LAYER,
    ICON_RGBA8_MAX_PAGES, IconAtlas, IconImageData, IconObjectFit, IconRenderOptions, IconSource,
    ImageIconSource, PathIconSource, Symbol, SymbolIconSource, physical_icon_size,
};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_widgets::address_bar::{
    AddressBarDesc, AddressBarState, compute_layout as compute_address_bar_layout, emit_address_bar,
};
use unbound_widgets::animated_icon::{AnimatedIconDesc, emit_animated_icon};
use unbound_widgets::bitmap_icon::{BitmapIconDesc, emit_bitmap_icon};
use unbound_widgets::font_icon::{FontIconDesc, emit_font_icon, emit_font_icon_with_shaper};
use unbound_widgets::image_icon::{ImageIconDesc, emit_image_icon};
use unbound_widgets::path_icon::{PathIconDesc, emit_path_icon};
use unbound_widgets::symbol_icon::{
    SymbolIconDesc, emit_symbol_icon, emit_symbol_icon_with_shaper,
};
use unbound_widgets::{ControlState, IconDrawCommand, IconEmitContext, OverlaySurface};

fn prim_rect(prim: &GpuPrimitiveInstance) -> Rect {
    Rect::new(
        prim.local_pos[0],
        prim.local_pos[1],
        prim.size[0],
        prim.size[1],
    )
}

fn sample_4x4_rgba() -> Arc<[u8]> {
    let mut pixels = vec![0u8; 4 * 4 * 4];
    for y in 0..4usize {
        for x in 0..4usize {
            let i = (y * 4 + x) * 4;
            pixels[i] = 40 + (x as u8) * 50;
            pixels[i + 1] = 80 + (y as u8) * 40;
            pixels[i + 2] = 220;
            pixels[i + 3] = 255;
        }
    }
    Arc::from(pixels)
}

fn sample_shaper_quad(origin: Vec2, font_size: f32) -> GlyphQuad {
    GlyphQuad {
        rect: Rect::new(origin.x, origin.y, font_size, font_size),
        uv: [0.0, 0.0, 1.0, 1.0],
        layer: 0,
        color: false,
        msdf: false,
        phase: 0,
    }
}

#[test]
fn address_bar_nav_and_refresh_icons_keep_consistent_16px_optical_size_across_dpis() {
    // 构造大按钮容器（高度 40px -> 导航按钮框约 32x32），验证 4 枚图标严格锁定 16px 光学尺寸。
    let mut desc = AddressBarDesc::new(
        Rect::new(0.0, 0.0, 560.0, 40.0),
        vec!["Users".to_owned(), "Projects".to_owned()],
    )
    .with_nav_buttons(true)
    .with_refresh(true)
    .without_search();
    desc.can_go_back = true;
    desc.can_go_forward = true;
    desc.can_go_up = true;

    let layout = compute_address_bar_layout(&desc);
    let nav_slots = [
        (
            "back",
            layout.back_rect.expect("back button rect must exist"),
            FluentIcon::ArrowLeft,
        ),
        (
            "forward",
            layout.forward_rect.expect("forward button rect must exist"),
            FluentIcon::ArrowRight,
        ),
        (
            "up",
            layout.up_rect.expect("up button rect must exist"),
            FluentIcon::ArrowUp,
        ),
        (
            "refresh",
            layout.refresh_rect.expect("refresh button rect must exist"),
            FluentIcon::Refresh,
        ),
    ];

    // 确认导航按钮外框确实明显大于 16px（否则无法暴露“图标撑满容器”回归）。
    for (name, slot_rect, _) in nav_slots {
        assert!(
            slot_rect.width() >= 28.0 && slot_rect.height() >= 28.0,
            "{name} button container {slot_rect:?} should be a large hit box (>= 28px)"
        );
    }

    let state = AddressBarState::new();
    let initial = emit_address_bar(100, &desc, &state, ControlState::default(), &[]);
    for (name, slot_rect, expected_icon) in nav_slots {
        let cmd = initial
            .icons
            .iter()
            .find(|c| slot_rect.contains_point(c.rect.center()))
            .unwrap_or_else(|| panic!("{name} button must emit a deferred IconDrawCommand"));
        assert_eq!(
            cmd.source,
            IconSource::fluent(expected_icon),
            "{name} button icon source mismatch"
        );
        assert_eq!(
            cmd.options.size,
            Some(16.0),
            "{name} button must explicitly lock options.size == Some(16.0)"
        );
    }

    // 在 1.0 / 1.25 / 1.5 / 2.0 DPI 下解析到真实 IconAtlas，验证 4 枚 Glyph 宽高严格一致且约等于 16px。
    let r8_layers = ICON_R8_BASE_LAYER..(ICON_R8_BASE_LAYER + ICON_R8_MAX_PAGES);
    for scale in [1.0_f32, 1.25, 1.5, 2.0] {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut out = emit_address_bar(100, &desc, &state, ControlState::default(), &[]);
        let prim_start = out.primitives.len();
        IconEmitContext::new(&mut atlas, scale).resolve_widget_output(
            &mut out,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        assert!(out.icons.is_empty());

        let resolved_icons = &out.primitives[prim_start..];
        let mut first_size: Option<[f32; 2]> = None;

        for (name, slot_rect, _) in nav_slots {
            let matching: Vec<_> = resolved_icons
                .iter()
                .filter(|p| slot_rect.contains_point(prim_rect(p).center()))
                .collect();
            assert_eq!(
                matching.len(),
                1,
                "{name} button at scale={scale} must resolve to exactly 1 icon primitive"
            );
            let prim = matching[0];
            assert_eq!(
                prim.prim_type(),
                PrimType::Glyph,
                "{name} icon at scale={scale} must emit PrimType::Glyph"
            );
            assert!(
                r8_layers.contains(&prim.border_token_or_tex),
                "{name} icon at scale={scale} must sample from R8 icon atlas"
            );
            assert!(
                (prim.size[0] - 16.0).abs() <= 0.5 && (prim.size[1] - 16.0).abs() <= 0.5,
                "{name} icon at scale={scale} must stay ~16 logical px (got {:?}, must never expand to 32px)",
                prim.size
            );
            assert!(
                prim.size[0] < 24.0 && prim.size[1] < 24.0,
                "{name} icon at scale={scale} must not double to container size (got {:?})",
                prim.size
            );
            match first_size {
                None => first_size = Some(prim.size),
                Some(expected) => {
                    assert!(
                        (prim.size[0] - expected[0]).abs() < 1e-3
                            && (prim.size[1] - expected[1]).abs() < 1e-3,
                        "{name} icon size {:?} at scale={scale} must strictly match sibling nav icons {expected:?}",
                        prim.size
                    );
                }
            }
        }
    }
}

#[test]
fn static_icon_origin_and_size_align_to_physical_pixels_across_dpis() {
    let source = IconSource::fluent(FluentIcon::Refresh);
    let frac_rect = Rect::new(10.3, 7.7, 16.0, 16.0);

    for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        let mut ctx = IconEmitContext::new(&mut atlas, scale);

        ctx.emit_icon(
            &source,
            frac_rect,
            IconRenderOptions::new(Token::TEXT_PRIMARY).with_size(16.0),
            &mut prims,
            &mut payloads,
        );

        assert_eq!(prims.len(), 1);
        let prim = &prims[0];
        assert_eq!(prim.prim_type(), PrimType::Glyph);

        // 原点在物理像素网格上严格对齐（避免 125%/150%/175% DPI 下的亚像素重采样模糊）。
        let px_x = prim.local_pos[0] * scale;
        let px_y = prim.local_pos[1] * scale;
        assert!(
            (px_x - px_x.round()).abs() < 1e-3,
            "origin.x {} at scale={scale} must snap to physical pixel boundary (px_x={px_x})",
            prim.local_pos[0]
        );
        assert!(
            (px_y - px_y.round()).abs() < 1e-3,
            "origin.y {} at scale={scale} must snap to physical pixel boundary (px_y={px_y})",
            prim.local_pos[1]
        );

        // 逻辑宽高必须严格等于 `phys / scale`。
        let phys = physical_icon_size(16.0, scale);
        let expected_logical = phys as f32 / scale;
        assert!(
            (prim.size[0] - expected_logical).abs() < 1e-4
                && (prim.size[1] - expected_logical).abs() < 1e-4,
            "size {:?} at scale={scale} must equal phys/scale ({expected_logical})",
            prim.size
        );
    }
}

#[test]
fn theme_and_accent_color_switches_trigger_zero_rerasterization() {
    let mut atlas = IconAtlas::new();
    atlas.begin_frame(1);

    let refresh = IconSource::fluent(FluentIcon::Refresh);
    let nav_pane = IconSource::duotone(DuotonePreset::NavigationPane);
    let rect = Rect::new(8.0, 8.0, 20.0, 20.0);

    let mut prims: Vec<GpuPrimitiveInstance> = Vec::new();
    let mut payloads: Vec<GpuPayload> = Vec::new();
    {
        let mut ctx = IconEmitContext::new(&mut atlas, 1.5);
        ctx.emit_icon(
            &refresh,
            rect,
            IconRenderOptions::new(Token::TEXT_PRIMARY).with_size(16.0),
            &mut prims,
            &mut payloads,
        );
        ctx.emit_icon(
            &nav_pane,
            rect,
            IconRenderOptions::new(Token::TEXT_PRIMARY)
                .with_accent(Token::ACCENT)
                .with_size(16.0),
            &mut prims,
            &mut payloads,
        );
    }

    let warm_stats = atlas.stats();
    assert_eq!(
        warm_stats.rasterizations, 3,
        "1 Refresh layer + 2 NavigationPane layers must rasterize exactly 3 times on cold cache"
    );

    let color_pairs = [
        (Token::ON_SURFACE, Token::PRIMARY),
        (Token::TEXT_SECONDARY, Token::PRIMARY_HOVER),
        (Token::ON_PRIMARY, Token::PRIMARY_PRESSED),
    ];
    let mut prev_hits = warm_stats.cache_hits;

    for (frame, (fg, accent)) in color_pairs.into_iter().enumerate() {
        atlas.begin_frame(frame as u64 + 2);
        prims.clear();
        payloads.clear();
        {
            let mut ctx = IconEmitContext::new(&mut atlas, 1.5);
            ctx.emit_icon(
                &refresh,
                rect,
                IconRenderOptions::new(fg).with_size(16.0),
                &mut prims,
                &mut payloads,
            );
            ctx.emit_icon(
                &nav_pane,
                rect,
                IconRenderOptions::new(fg)
                    .with_accent(accent)
                    .with_size(16.0),
                &mut prims,
                &mut payloads,
            );
        }

        // 验证 GPU 图元携带新主题色与强调色，但光栅化计数严格不变且缓存命中递增。
        assert_eq!(prims.len(), 3);
        assert_eq!(prims[0].fill_token_or_uv, u32::from(fg.raw()));
        assert_eq!(
            prims[1].fill_token_or_uv,
            u32::from(Token::ICON_PRIMARY.raw())
        );
        assert_eq!(
            prims[2].fill_token_or_uv,
            u32::from(Token::ICON_ACCENT.raw())
        );

        let stats = atlas.stats();
        assert_eq!(
            stats.rasterizations, warm_stats.rasterizations,
            "switching theme/accent must never re-rasterize cached R8 icons"
        );
        assert_eq!(
            stats.cache_hits,
            prev_hits + 3,
            "each theme/accent redraw must hit all 3 cached R8 slots"
        );
        prev_hits = stats.cache_hits;
    }
}

#[test]
fn six_winui3_icon_controls_render_real_data_sources_and_fallbacks() {
    let rect = Rect::new(12.0, 12.0, 32.0, 32.0);
    let r8_layers = ICON_R8_BASE_LAYER..(ICON_R8_BASE_LAYER + ICON_R8_MAX_PAGES);
    let rgba8_layers = ICON_RGBA8_BASE_LAYER..(ICON_RGBA8_BASE_LAYER + ICON_RGBA8_MAX_PAGES);

    let mut atlas = IconAtlas::new();
    atlas.begin_frame(1);

    // 1. PathIconDesc::from_source -> 消耗自定义路径并产出 R8 PrimType::Glyph。
    let custom_path = PathIconSource::new("M4 4L20 4L20 20L4 20Z", Rect::new(0.0, 0.0, 24.0, 24.0))
        .with_stroke(2.0);
    let path_desc = PathIconDesc::from_source(rect, custom_path.clone());
    let mut path_out = emit_path_icon(1, &path_desc, ControlState::default());
    assert_eq!(path_out.icons.len(), 1);
    assert_eq!(path_out.icons[0].source, IconSource::Path(custom_path));
    let path_start = path_out.primitives.len();
    IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
        &mut path_out,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
    );
    assert!(path_out.icons.is_empty());
    let path_resolved = &path_out.primitives[path_start..];
    assert_eq!(path_resolved.len(), 1);
    assert_eq!(path_resolved[0].prim_type(), PrimType::Glyph);
    assert!(r8_layers.contains(&path_resolved[0].border_token_or_tex));

    // 2. BitmapIconDesc::from_source -> 单色模式 R8 Glyph，非单色模式 RGBA8 Image (Token::NONE)。
    let mono_bmp = BitmapIconSource {
        data: IconImageData::InlineRgba {
            width: 4,
            height: 4,
            pixels: sample_4x4_rgba(),
        },
        show_as_monochrome: true,
    };
    let mut mono_out = emit_bitmap_icon(
        2,
        &BitmapIconDesc::from_source(rect, mono_bmp),
        ControlState::default(),
    );
    let mono_start = mono_out.primitives.len();
    IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
        &mut mono_out,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
    );
    let mono_resolved = &mono_out.primitives[mono_start..];
    assert_eq!(mono_resolved.len(), 1);
    assert_eq!(mono_resolved[0].prim_type(), PrimType::Glyph);
    assert!(r8_layers.contains(&mono_resolved[0].border_token_or_tex));

    let color_bmp = BitmapIconSource {
        data: IconImageData::InlineRgba {
            width: 4,
            height: 4,
            pixels: sample_4x4_rgba(),
        },
        show_as_monochrome: false,
    };
    let mut color_out = emit_bitmap_icon(
        3,
        &BitmapIconDesc::from_source(rect, color_bmp),
        ControlState::default(),
    );
    let color_start = color_out.primitives.len();
    IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
        &mut color_out,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
    );
    let color_resolved = &color_out.primitives[color_start..];
    assert_eq!(color_resolved.len(), 1);
    assert_eq!(color_resolved[0].prim_type(), PrimType::Image);
    assert_eq!(
        color_resolved[0].fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );
    assert!(rgba8_layers.contains(&color_resolved[0].border_token_or_tex));

    // 3. ImageIconDesc::from_source -> RGBA8 PrimType::Image (Token::NONE)。
    let img_source = ImageIconSource {
        data: IconImageData::InlineRgba {
            width: 4,
            height: 4,
            pixels: sample_4x4_rgba(),
        },
        fit: IconObjectFit::Contain,
    };
    let mut img_out = emit_image_icon(
        4,
        &ImageIconDesc::from_source(rect, img_source),
        ControlState::default(),
    );
    let img_start = img_out.primitives.len();
    IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
        &mut img_out,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
    );
    let img_resolved = &img_out.primitives[img_start..];
    assert_eq!(img_resolved.len(), 1);
    assert_eq!(img_resolved[0].prim_type(), PrimType::Image);
    assert_eq!(
        img_resolved[0].fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );
    assert!(rgba8_layers.contains(&img_resolved[0].border_token_or_tex));

    // 4. AnimatedIconDesc（RefreshSpin 与 MenuToClose）在 reduced_motion=true/false 下产出解析曲线并遵守降级策略。
    let resolve_anim = |atlas: &mut IconAtlas,
                        preset: AnimatedIconPreset,
                        progress: f32,
                        reduced: bool|
     -> (Vec<GpuPrimitiveInstance>, Vec<GpuPayload>) {
        let src = AnimatedIconSource {
            preset,
            progress,
            reduced_motion: reduced,
        };
        let desc = AnimatedIconDesc::from_source(rect, src);
        let mut out = emit_animated_icon(5, &desc, ControlState::default());
        let start = out.primitives.len();
        let payload_start = out.payloads.len();
        IconEmitContext::new(atlas, 1.0).resolve_widget_output(
            &mut out,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        assert!(out.icons.is_empty());
        let curves = out.primitives[start..].to_vec();
        assert!(
            !curves.is_empty()
                && curves
                    .iter()
                    .all(|p| matches!(p.prim_type(), PrimType::Curve | PrimType::Arc)),
            "AnimatedIcon({preset:?}) must resolve to analytic PrimType::Curve / PrimType::Arc primitives"
        );
        (curves, out.payloads[payload_start..].to_vec())
    };

    let (spin_0, spin_0_p) = resolve_anim(&mut atlas, AnimatedIconPreset::RefreshSpin, 0.0, false);
    let (spin_mid, spin_mid_p) =
        resolve_anim(&mut atlas, AnimatedIconPreset::RefreshSpin, 0.5, false);
    let (spin_red, spin_red_p) =
        resolve_anim(&mut atlas, AnimatedIconPreset::RefreshSpin, 0.5, true);
    assert_eq!(
        spin_red_p
            .iter()
            .map(|p| (p.p0, p.p1, p.p2))
            .collect::<Vec<_>>(),
        spin_0_p
            .iter()
            .map(|p| (p.p0, p.p1, p.p2))
            .collect::<Vec<_>>(),
        "RefreshSpin with reduced_motion=true must snap to progress=0.0 keyframe"
    );
    assert_ne!(
        spin_mid_p
            .iter()
            .map(|p| (p.p0, p.p1, p.p2))
            .collect::<Vec<_>>(),
        spin_0_p
            .iter()
            .map(|p| (p.p0, p.p1, p.p2))
            .collect::<Vec<_>>(),
        "RefreshSpin with reduced_motion=false at progress=0.5 must rotate away from 0.0"
    );
    assert_eq!(spin_0.len(), spin_mid.len());
    assert_eq!(spin_0.len(), spin_red.len());

    let (close_1, close_1_p) =
        resolve_anim(&mut atlas, AnimatedIconPreset::MenuToClose, 1.0, false);
    let (close_mid, close_mid_p) =
        resolve_anim(&mut atlas, AnimatedIconPreset::MenuToClose, 0.7, false);
    let (close_red, close_red_p) =
        resolve_anim(&mut atlas, AnimatedIconPreset::MenuToClose, 0.7, true);
    assert_eq!(
        close_red_p.iter().map(|p| (p.p0, p.p1)).collect::<Vec<_>>(),
        close_1_p.iter().map(|p| (p.p0, p.p1)).collect::<Vec<_>>(),
        "MenuToClose with reduced_motion=true at progress=0.7 must snap to progress=1.0 keyframe"
    );
    assert_ne!(
        close_mid_p.iter().map(|p| (p.p0, p.p1)).collect::<Vec<_>>(),
        close_1_p.iter().map(|p| (p.p0, p.p1)).collect::<Vec<_>>(),
        "MenuToClose with reduced_motion=false at progress=0.7 must stay in mid-transition"
    );
    // MenuToClose 遵循 Stable Shape：恒定发射 3 条曲线，终态中线退化为透明占位。
    assert_eq!(close_1.len(), 3);
    assert!(
        close_1[1].opacity() < 1e-4,
        "MenuToClose middle bar must be transparent placeholder at progress=1.0"
    );
    assert_eq!(close_mid.len(), 3);
    assert!(close_mid[1].opacity() > 0.9);
    assert_eq!(close_1.len(), close_red.len());

    // 5. SymbolIconDesc：有 shaper 时走符号字形，无 shaper 时确定性回退至内置 FluentIcon R8 光栅。
    let sym_desc = SymbolIconDesc::from_source(rect, SymbolIconSource::new(Symbol::Settings));
    let sym_shaped =
        emit_symbol_icon_with_shaper(6, &sym_desc, ControlState::default(), |_, origin, sz| {
            vec![sample_shaper_quad(origin, sz)]
        });
    assert!(
        sym_shaped.icons.is_empty(),
        "SymbolIcon with active shaper should emit symbol glyph directly without fallback command"
    );
    assert!(
        sym_shaped
            .primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::Glyph),
        "SymbolIcon with active shaper must emit PrimType::Glyph"
    );

    let mut sym_fallback = emit_symbol_icon(7, &sym_desc, ControlState::default());
    assert_eq!(sym_fallback.icons.len(), 1);
    let sym_start = sym_fallback.primitives.len();
    IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(
        &mut sym_fallback,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
    );
    assert!(sym_fallback.icons.is_empty());
    let sym_resolved = &sym_fallback.primitives[sym_start..];
    assert_eq!(sym_resolved.len(), 1);
    assert_eq!(sym_resolved[0].prim_type(), PrimType::Glyph);
    assert!(r8_layers.contains(&sym_resolved[0].border_token_or_tex));

    // 6. FontIconDesc：有 shaper 时走符号字形，无 shaper/空结果时确定性回退至内置 FluentIcon R8 光栅。
    let font_desc = FontIconDesc::from_source(
        rect,
        FontIconSource::system("\u{E71D}").with_fallback(FluentIcon::AllApps),
    );
    let font_shaped =
        emit_font_icon_with_shaper(8, &font_desc, ControlState::default(), |_, origin, sz| {
            vec![sample_shaper_quad(origin, sz)]
        });
    assert!(font_shaped.icons.is_empty());
    assert!(
        font_shaped
            .primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::Glyph)
    );

    let mut font_fallback = emit_font_icon(9, &font_desc, ControlState::default());
    assert_eq!(font_fallback.icons.len(), 1);
    let font_start = font_fallback.primitives.len();
    let mut empty_shaper = |_: &str, _: Rect, _: f32| -> Option<Vec<GlyphQuad>> { None };
    IconEmitContext::new(&mut atlas, 1.0)
        .with_symbol_shaper(&mut empty_shaper)
        .resolve_widget_output(
            &mut font_fallback,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
    assert!(font_fallback.icons.is_empty());
    let font_resolved = &font_fallback.primitives[font_start..];
    assert_eq!(font_resolved.len(), 1);
    assert_eq!(font_resolved[0].prim_type(), PrimType::Glyph);
    assert!(r8_layers.contains(&font_resolved[0].border_token_or_tex));
}

#[test]
fn overlay_deferred_icons_preserve_clip_index_and_z_order_on_resolve() {
    let mut atlas = IconAtlas::new();
    atlas.begin_frame(1);

    // 1. AddressBar 历史下拉浮层：验证 `OverlaySurface::icons` 经 `resolve_overlay` 解析并保持合理 Z 序。
    let desc = AddressBarDesc::new(
        Rect::new(0.0, 0.0, 480.0, 36.0),
        vec!["Users".to_owned(), "Docs".to_owned()],
    )
    .with_history_paths(vec![
        "C:\\Users\\Docs".to_owned(),
        "C:\\Users\\Downloads".to_owned(),
    ]);
    let mut state = AddressBarState::new();
    assert!(
        state.open_history_dropdown(&desc),
        "history dropdown must open when history_paths is non-empty"
    );
    let mut ab_out = emit_address_bar(200, &desc, &state, ControlState::default(), &[]);
    assert!(
        !ab_out.overlays.is_empty(),
        "open history dropdown must emit an OverlaySurface"
    );
    let overlay = &mut ab_out.overlays[0];
    assert!(
        !overlay.icons.is_empty(),
        "AddressBar history overlay must emit deferred delete icons in overlay.icons"
    );
    let expected_overlay_icon_count = overlay.icons.len();
    let expected_z = overlay.icons[0].options.z;
    let prim_before = overlay.primitives.len();

    IconEmitContext::new(&mut atlas, 1.25).resolve_overlay(
        overlay,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
    );
    assert!(overlay.icons.is_empty());
    let resolved_ab = &overlay.primitives[prim_before..];
    assert_eq!(resolved_ab.len(), expected_overlay_icon_count);
    for prim in resolved_ab {
        assert_eq!(prim.prim_type(), PrimType::Glyph);
        assert_eq!(prim.depth_u16(), expected_z);
        assert!(
            prim.depth_u16() > 0,
            "overlay icon z-order must sit strictly above overlay background"
        );
    }

    // 2. Menu 浮层：显式绑定局部裁剪节点 `clip_idx`，验证 `resolve_overlay` 严格保留裁剪索引与 Z 序。
    let mut menu_overlay = OverlaySurface::menu(300, Rect::new(40.0, 60.0, 220.0, 140.0));
    menu_overlay
        .clips
        .push(GpuClipNode::from_aabb([44.0, 64.0, 256.0, 196.0]));
    let menu_clip_idx = 0_u32;
    menu_overlay.icons.push(
        IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::ChevronRight),
            Rect::new(228.0, 72.0, 20.0, 20.0),
            12.0,
            IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(6),
        )
        .with_clip(menu_clip_idx),
    );
    menu_overlay.icons.push(
        IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::Settings),
            Rect::new(52.0, 72.0, 20.0, 20.0),
            14.0,
            IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(7),
        )
        .with_clip(menu_clip_idx),
    );

    IconEmitContext::new(&mut atlas, 1.5).resolve_overlay(
        &mut menu_overlay,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
    );
    assert!(menu_overlay.icons.is_empty());
    assert_eq!(menu_overlay.primitives.len(), 2);
    assert_eq!(menu_overlay.primitives[0].clip_idx, menu_clip_idx);
    assert_eq!(menu_overlay.primitives[0].depth_u16(), 6);
    assert_eq!(menu_overlay.primitives[1].clip_idx, menu_clip_idx);
    assert_eq!(menu_overlay.primitives[1].depth_u16(), 7);
}
