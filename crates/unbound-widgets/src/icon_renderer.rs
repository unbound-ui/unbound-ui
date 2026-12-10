//! 统一图标渲染管线：覆盖全部 8 大主流图标形态（ADR-0078）。
//!
//! 本模块将 `unbound_icons::IconSource` 统一发射为现有 `uber_normal` GPU 图元，
//! 实现零着色器修改的物理像素光栅化闭环：
//! - 单色 / 双色图层 → `u_atlas_r8[56..64]` + `PrimType::Glyph`（切换主题/Accent 零重光栅化）
//! - 多色 SVG / 全彩位图 / 系统图标 → `u_atlas_rgba[40..48]` + `PrimType::Image`（`Token::NONE` + `Nearest`）
//! - 动态矢量图标 → 解析曲线图元（零图集抖动，支持 `reduced_motion` 静态关键帧降级）
//! - 延迟图标指令（[`IconDrawCommand`]）与统一上下文（[`IconEmitContext`]）确保全部控件与宿主共享单一 `IconAtlas` 并满足 1:1 物理像素对齐。

use unbound_gpu::data::{
    CLIP_NONE, ExternalTextureFilter, GpuPayload, GpuPrimitiveInstance, ImageChannelMask,
    PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_icons::{
    AnimatedIconPreset, AnimatedIconSource, BitmapIconSource, FluentIcon, FontIconSource,
    IconAtlas, IconCacheKey, IconImageData, IconLayerSource, IconObjectFit, IconRasterMode,
    IconRenderOptions, IconSource, IconVariant, ImageIconSource, LayeredIconSource, PathIconSource,
    SvgColorMode, SvgIconSource, SymbolIconSource, SystemIconKind, SystemIconSource,
    decode_png_rgba8, hash_bytes_fnv1a64, hash_extend_fnv1a64, pack_rgba_alpha_mask_padded,
    pack_rgba_straight_padded_bleed, physical_icon_size, rasterize_path_r8, rasterize_svg_r8,
    rasterize_svg_rgba8, resize_rgba8_bilinear, split_semantic_svg_layers,
};
use unbound_math::color::{Color, linear_to_srgb};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{
    chevron_strokes_shared_bbox, curve_stroke, glyphs as emit_glyphs, instance,
};
use crate::{OverlaySurface, WINUI_DISABLED_OPACITY, WidgetOutput};

/// 平台原生系统图标提取回调（Windows 运行时接入 `unbound_platform::extract_system_icon_rgba`）。
pub type SystemIconExtractor<'a> = &'a dyn Fn(&SystemIconKind, u32) -> Option<Vec<u8>>;

/// 系统符号字体塑形回调（供 `Symbol` / `Font` 优先使用 `TextCtx::shape_symbol_glyph`）。
pub type SymbolShaper<'a> = &'a mut dyn FnMut(&str, Rect, f32) -> Option<Vec<GlyphQuad>>;

/// 控件层发射的延迟图标绘制指令（ADR-0078）。
///
/// 控件发射器不直接持有 `IconAtlas` 或 `scale`，而是将图标意图记录为 [`IconDrawCommand`]
/// 写入 [`WidgetOutput::icons`] 或 [`OverlaySurface::icons`]，由宿主收集器通过
/// [`IconEmitContext`] 在共享 `IconAtlas` 上统一按物理像素光栅化并解析为 GPU 图元。
#[derive(Clone, Debug, PartialEq)]
pub struct IconDrawCommand {
    /// 统一图标数据源。
    pub source: IconSource,
    /// 容器对齐框（逻辑像素）。
    pub rect: Rect,
    /// 渲染选项（颜色、光学尺寸、不透明度、禁用态、Z 序等）。
    pub options: IconRenderOptions,
    /// 局部裁剪节点索引（默认 [`CLIP_NONE`]）。
    pub clip_idx: u32,
    /// 局部变换节点索引（默认 `0`）。
    pub transform_idx: u32,
    /// 可选直传线性前景色（用于徽章内部字形等固定高对比色，解析时写入 `PrimFlags::DIRECT_RGBA_FILL`）。
    pub direct_color: Option<Color>,
}

impl IconDrawCommand {
    /// 以默认无裁剪与单位变换构造延迟图标绘制指令。
    #[must_use]
    pub fn new(source: IconSource, rect: Rect, options: IconRenderOptions) -> Self {
        Self {
            source,
            rect,
            options,
            clip_idx: CLIP_NONE,
            transform_idx: 0,
            direct_color: None,
        }
    }

    /// 在 `container_rect` 内按显式光学尺寸 `optical_size` 居中构造延迟图标绘制指令。
    #[must_use]
    pub fn centered(
        source: IconSource,
        container_rect: Rect,
        optical_size: f32,
        mut options: IconRenderOptions,
    ) -> Self {
        options.size = Some(optical_size);
        Self::new(source, container_rect, options)
    }

    /// 绑定局部裁剪节点索引。
    #[must_use]
    pub const fn with_clip(mut self, clip_idx: u32) -> Self {
        self.clip_idx = clip_idx;
        self
    }

    /// 绑定局部变换节点索引。
    #[must_use]
    pub const fn with_transform(mut self, transform_idx: u32) -> Self {
        self.transform_idx = transform_idx;
        self
    }

    /// 绑定直传线性前景色（解析图元时自动编码为 sRGB RGBA8 并启用 `DIRECT_RGBA_FILL`）。
    #[must_use]
    pub const fn with_direct_color(mut self, color: Color) -> Self {
        self.direct_color = Some(color);
        self
    }
}

/// 统一图标发射上下文（深模块，ADR-0078）。
///
/// 封装每窗共享的 [`IconAtlas`]、逻辑缩放比 `scale`、可选平台系统图标提取器与符号字体塑形回调，
/// 统一负责 1:1 物理像素对齐、图集缓存光栅化与 [`WidgetOutput`] / [`OverlaySurface`] 延迟图标解析。
pub struct IconEmitContext<'a> {
    atlas: &'a mut IconAtlas,
    scale: f32,
    system_extractor: Option<SystemIconExtractor<'a>>,
    symbol_shaper: Option<SymbolShaper<'a>>,
}

impl<'a> IconEmitContext<'a> {
    /// 基于共享图标图集与当前 DPI 缩放比构造图标发射上下文。
    #[must_use]
    pub fn new(atlas: &'a mut IconAtlas, scale: f32) -> Self {
        let normalized_scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        Self {
            atlas,
            scale: normalized_scale,
            system_extractor: None,
            symbol_shaper: None,
        }
    }

    /// 注入平台原生系统图标提取回调（如 `unbound_platform::extract_system_icon_rgba`）。
    #[must_use]
    pub fn with_system_extractor(mut self, extractor: SystemIconExtractor<'a>) -> Self {
        self.system_extractor = Some(extractor);
        self
    }

    /// 注入系统符号字体塑形回调（如 `TextCtx::shape_symbol_glyph`）。
    #[must_use]
    pub fn with_symbol_shaper(mut self, shaper: SymbolShaper<'a>) -> Self {
        self.symbol_shaper = Some(shaper);
        self
    }

    /// 将单个 [`IconSource`] 发射为 GPU 图元与载荷（静止态光栅图标自动对齐 1:1 物理像素）。
    pub fn emit_icon(
        &mut self,
        source: &IconSource,
        rect: Rect,
        options: IconRenderOptions,
        primitives: &mut Vec<GpuPrimitiveInstance>,
        payloads: &mut Vec<GpuPayload>,
    ) {
        let target = centered_icon_rect(rect, options.size);
        if target.width() <= 0.0 || target.height() <= 0.0 || options.opacity <= 0.0 {
            return;
        }

        match source {
            IconSource::Fluent { icon, variant } => {
                emit_fluent_icon(
                    *icon, *variant, target, options, self.scale, self.atlas, primitives, payloads,
                );
            }
            // #1152 最小编译保持占位，高对比度回退与完整渲染路径由 #1153 补齐。
            IconSource::FluentColor(color_icon) => {
                let svg = SvgIconSource::multicolor_static(color_icon.svg());
                emit_svg_icon(
                    &svg, target, options, self.scale, self.atlas, primitives, payloads,
                );
            }
            IconSource::Svg(svg) => {
                emit_svg_icon(
                    svg, target, options, self.scale, self.atlas, primitives, payloads,
                );
            }
            IconSource::Path(path) => {
                emit_path_icon_source(
                    path, target, options, self.scale, self.atlas, primitives, payloads,
                );
            }
            IconSource::Symbol(sym) => {
                emit_symbol_icon_source(
                    sym,
                    target,
                    options,
                    self.scale,
                    self.atlas,
                    &mut self.symbol_shaper,
                    primitives,
                    payloads,
                );
            }
            IconSource::Font(font) => {
                emit_font_icon_source(
                    font,
                    target,
                    options,
                    self.scale,
                    self.atlas,
                    &mut self.symbol_shaper,
                    primitives,
                    payloads,
                );
            }
            IconSource::Bitmap(bmp) => {
                emit_bitmap_icon_source(
                    bmp, target, options, self.scale, self.atlas, primitives, payloads,
                );
            }
            IconSource::Image(img) => {
                emit_image_icon_source(
                    img, target, options, self.scale, self.atlas, primitives, payloads,
                );
            }
            IconSource::Layered(layered) => {
                emit_layered_icon_source(
                    layered,
                    target,
                    options,
                    self.scale,
                    self.atlas,
                    &mut self.symbol_shaper,
                    primitives,
                    payloads,
                );
            }
            IconSource::System(sys) => {
                emit_system_icon_source(
                    sys,
                    target,
                    options,
                    self.scale,
                    self.atlas,
                    self.system_extractor,
                    primitives,
                    payloads,
                );
            }
            IconSource::Animated(anim) => {
                emit_animated_icon_source(*anim, target, options, primitives, payloads);
            }
        }
    }

    /// 排空 `commands` 并将每条指令解析为 GPU 图元，严格保留各自的 `clip_idx` 与 `transform_idx`。
    pub fn resolve_commands(
        &mut self,
        commands: &mut Vec<IconDrawCommand>,
        primitives: &mut Vec<GpuPrimitiveInstance>,
        payloads: &mut Vec<GpuPayload>,
    ) {
        if commands.is_empty() {
            return;
        }
        for cmd in commands.drain(..) {
            let start = primitives.len();
            self.emit_icon(&cmd.source, cmd.rect, cmd.options, primitives, payloads);
            let direct_rgba = cmd.direct_color.map(|color| {
                let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                pack_rgba8([
                    to_u8(linear_to_srgb(color.r)),
                    to_u8(linear_to_srgb(color.g)),
                    to_u8(linear_to_srgb(color.b)),
                    to_u8(color.a),
                ])
            });
            for prim in &mut primitives[start..] {
                prim.clip_idx = cmd.clip_idx;
                prim.transform_idx = cmd.transform_idx;
                if let Some(packed) = direct_rgba {
                    prim.fill_token_or_uv = packed;
                    prim.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
                }
            }
        }
    }

    /// 解析单个 [`OverlaySurface`] 中挂起的延迟图标指令。
    pub fn resolve_overlay(&mut self, overlay: &mut OverlaySurface) {
        self.resolve_commands(
            &mut overlay.icons,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    }

    /// 解析 [`WidgetOutput`] 自身及其全部 [`OverlaySurface`] 中挂起的延迟图标指令。
    pub fn resolve_widget_output(&mut self, output: &mut WidgetOutput) {
        self.resolve_commands(
            &mut output.icons,
            &mut output.primitives,
            &mut output.payloads,
        );
        for overlay in &mut output.overlays {
            self.resolve_overlay(overlay);
        }
    }
}

/// 将静止态光栅图标的逻辑矩形在 CPU 侧对齐至 1:1 物理像素网格（ADR-0078）。
///
/// 原点按 `(origin * scale).round() / scale` 吸附到物理像素边界，宽高严格等于
/// `phys_w / scale` 与 `phys_h / scale`，彻底消除 125% / 150% DPI 下的亚像素重采样模糊。
#[must_use]
pub fn snap_icon_rect_to_physical_pixels(rect: Rect, phys_w: u32, phys_h: u32, scale: f32) -> Rect {
    let s = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let x = (rect.origin.x * s).round() / s;
    let y = (rect.origin.y * s).round() / s;
    let w = phys_w as f32 / s;
    let h = phys_h as f32 / s;
    Rect::new(x, y, w, h)
}

/// 统一发射 [`IconSource`]（不注入外部字体塑形器，字体/符号图标自动走确定性内置矢量回退）。
#[expect(clippy::too_many_arguments)]
pub fn emit_icon_source(
    source: &IconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    system_extractor: Option<SystemIconExtractor<'_>>,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let mut ctx = IconEmitContext::new(atlas, scale);
    if let Some(extractor) = system_extractor {
        ctx = ctx.with_system_extractor(extractor);
    }
    ctx.emit_icon(source, rect, options, primitives, payloads);
}

/// 统一发射 [`IconSource`]，并允许宿主注入字体字形塑形回调（供 `Symbol` / `Font` 优先使用原生符号字体）。
#[expect(clippy::too_many_arguments)]
pub fn emit_icon_source_with_shaper<F>(
    source: &IconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    system_extractor: Option<SystemIconExtractor<'_>>,
    mut shape_font: F,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let mut shaper = |glyph: &str, target: Rect, font_size: f32| -> Option<Vec<GlyphQuad>> {
        let origin = Vec2::new(
            target.origin.x + (target.width() - font_size).max(0.0) * 0.5,
            target.origin.y + (target.height() - font_size).max(0.0) * 0.5,
        );
        let quads = shape_font(glyph, origin, font_size);
        if quads.is_empty() { None } else { Some(quads) }
    };
    let mut ctx = IconEmitContext::new(atlas, scale).with_symbol_shaper(&mut shaper);
    if let Some(extractor) = system_extractor {
        ctx = ctx.with_system_extractor(extractor);
    }
    ctx.emit_icon(source, rect, options, primitives, payloads);
}

/// 将图标对齐到容器中心，优先使用 `options.size`，否则取容器短边。
fn centered_icon_rect(rect: Rect, explicit_size: Option<f32>) -> Rect {
    let side = explicit_size
        .unwrap_or_else(|| rect.width().min(rect.height()))
        .max(0.0);
    Rect::new(
        rect.origin.x + (rect.width() - side) * 0.5,
        rect.origin.y + (rect.height() - side) * 0.5,
        side,
        side,
    )
}

/// 计算多色/位图图标在禁用态下的有效不透明度。
fn effective_color_opacity(options: IconRenderOptions) -> f32 {
    let base = options.opacity.clamp(0.0, 1.0);
    if options.disabled {
        base * WINUI_DISABLED_OPACITY
    } else {
        base
    }
}

/// 将单色 R8 图集槽位发射为 `PrimType::Glyph` 图元。
#[expect(clippy::too_many_arguments)]
fn push_r8_slot_prim(
    rect: Rect,
    layer: u32,
    uv_rect: [f32; 4],
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload {
        p0: [uv_rect[0], uv_rect[1]],
        p1: [uv_rect[2], uv_rect[3]],
        p2: [0.0, 0.0],
        line_width: 0.0,
        extra: 0,
        flags: 0,
        _reserved: [0; 3],
    });
    let mut prim = instance(
        rect,
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Glyph,
        SubElement::Content,
        z,
    );
    prim.border_token_or_tex = layer;
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    primitives.push(prim);
}

/// 将多色 RGBA8 图集槽位或外部纹理发射为 `PrimType::Image` 图元（自动 sRGB→Linear）。
#[expect(clippy::too_many_arguments)]
fn push_rgba_slot_prim(
    rect: Rect,
    layer: u32,
    uv_rect: [f32; 4],
    tint: Token,
    opacity: f32,
    filter: ExternalTextureFilter,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::image_sampled(
        [uv_rect[0], uv_rect[1]],
        [uv_rect[2], uv_rect[3]],
        ImageChannelMask::Rgba,
        true,
        filter,
        false,
    ));
    let mut prim = instance(
        rect,
        [0.0; 4],
        tint,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Image,
        SubElement::Content,
        z,
    );
    prim.border_token_or_tex = layer;
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    primitives.push(prim);
}

#[expect(clippy::too_many_arguments)]
fn emit_fluent_icon(
    icon: FluentIcon,
    variant: IconVariant,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let phys = physical_icon_size(rect.width().min(rect.height()), scale);
    let snapped = snap_icon_rect_to_physical_pixels(rect, phys, phys, scale);
    let mut h = hash_bytes_fnv1a64(b"fluent:v1:");
    h = hash_extend_fnv1a64(h, icon.name().as_bytes());
    h = hash_extend_fnv1a64(
        h,
        match variant {
            IconVariant::Regular => b":reg",
            IconVariant::Filled => b":fill",
        },
    );
    let key = IconCacheKey {
        source_hash: h,
        phys_w: phys as u16,
        phys_h: phys as u16,
        mode: IconRasterMode::Monochrome,
    };
    if let Some(slot) = atlas.get_or_insert_r8(key, || {
        let svg = icon.to_svg(variant);
        rasterize_svg_r8(&svg, phys, phys)
    }) {
        push_r8_slot_prim(
            snapped,
            slot.layer,
            slot.uv_rect,
            options.effective_color(),
            options.opacity,
            options.z,
            primitives,
            payloads,
        );
    }
}

fn emit_svg_icon(
    svg: &SvgIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let phys = physical_icon_size(rect.width().min(rect.height()), scale);
    let snapped = snap_icon_rect_to_physical_pixels(rect, phys, phys, scale);
    let raw = svg.data.as_str();
    let base_hash = hash_extend_fnv1a64(hash_bytes_fnv1a64(b"svg:v1:"), raw.as_bytes());

    match svg.color_mode {
        SvgColorMode::Monochrome => {
            let key = IconCacheKey {
                source_hash: base_hash,
                phys_w: phys as u16,
                phys_h: phys as u16,
                mode: IconRasterMode::Monochrome,
            };
            if let Some(slot) = atlas.get_or_insert_r8(key, || rasterize_svg_r8(raw, phys, phys)) {
                push_r8_slot_prim(
                    snapped,
                    slot.layer,
                    slot.uv_rect,
                    options.effective_color(),
                    options.opacity,
                    options.z,
                    primitives,
                    payloads,
                );
            }
        }
        SvgColorMode::Multicolor => {
            let key = IconCacheKey {
                source_hash: base_hash,
                phys_w: phys as u16,
                phys_h: phys as u16,
                mode: IconRasterMode::Multicolor,
            };
            if let Some(slot) =
                atlas.get_or_insert_rgba8(key, || rasterize_svg_rgba8(raw, phys, phys))
            {
                push_rgba_slot_prim(
                    snapped,
                    slot.layer,
                    slot.uv_rect,
                    Token::NONE,
                    effective_color_opacity(options),
                    ExternalTextureFilter::Nearest,
                    options.z,
                    primitives,
                    payloads,
                );
            }
        }
        SvgColorMode::SemanticTokens { primary, accent } => {
            let layers = split_semantic_svg_layers(raw);
            let (layer0_svg, layer1_svg) = (layers.primary, layers.accent);
            let primary_tok = if options.disabled {
                Token::TEXT_DISABLED
            } else {
                primary
            };
            let accent_tok = if options.disabled {
                Token::TEXT_DISABLED
            } else {
                accent
            };

            let key0 = IconCacheKey {
                source_hash: base_hash,
                phys_w: phys as u16,
                phys_h: phys as u16,
                mode: IconRasterMode::DuotoneLayer(0),
            };
            if let Some(slot0) =
                atlas.get_or_insert_r8(key0, || rasterize_svg_r8(&layer0_svg, phys, phys))
            {
                push_r8_slot_prim(
                    snapped,
                    slot0.layer,
                    slot0.uv_rect,
                    primary_tok,
                    options.opacity,
                    options.z,
                    primitives,
                    payloads,
                );
            }

            let key1 = IconCacheKey {
                source_hash: base_hash,
                phys_w: phys as u16,
                phys_h: phys as u16,
                mode: IconRasterMode::DuotoneLayer(1),
            };
            if let Some(slot1) =
                atlas.get_or_insert_r8(key1, || rasterize_svg_r8(&layer1_svg, phys, phys))
            {
                push_r8_slot_prim(
                    snapped,
                    slot1.layer,
                    slot1.uv_rect,
                    accent_tok,
                    options.opacity,
                    options.z.saturating_add(1),
                    primitives,
                    payloads,
                );
            }
        }
    }
}

fn hash_path_source(path: &PathIconSource) -> u64 {
    let mut h = hash_bytes_fnv1a64(b"path:v1:");
    h = hash_extend_fnv1a64(h, path.data.as_bytes());
    h = hash_extend_fnv1a64(h, &path.view_box.origin.x.to_bits().to_le_bytes());
    h = hash_extend_fnv1a64(h, &path.view_box.origin.y.to_bits().to_le_bytes());
    h = hash_extend_fnv1a64(h, &path.view_box.size.x.to_bits().to_le_bytes());
    h = hash_extend_fnv1a64(h, &path.view_box.size.y.to_bits().to_le_bytes());
    let paint_tag = format!("{:?}", path.paint);
    hash_extend_fnv1a64(h, paint_tag.as_bytes())
}

fn emit_path_icon_source(
    path: &PathIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let phys = physical_icon_size(rect.width().min(rect.height()), scale);
    let snapped = snap_icon_rect_to_physical_pixels(rect, phys, phys, scale);
    let key = IconCacheKey {
        source_hash: hash_path_source(path),
        phys_w: phys as u16,
        phys_h: phys as u16,
        mode: IconRasterMode::Monochrome,
    };
    if let Some(slot) = atlas.get_or_insert_r8(key, || rasterize_path_r8(path, phys, phys)) {
        push_r8_slot_prim(
            snapped,
            slot.layer,
            slot.uv_rect,
            options.effective_color(),
            options.opacity,
            options.z,
            primitives,
            payloads,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_symbol_icon_source(
    sym: &SymbolIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    symbol_shaper: &mut Option<SymbolShaper<'_>>,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let font_size = sym
        .font_size
        .unwrap_or_else(|| rect.width().min(rect.height()))
        .max(1.0);
    let quads = symbol_shaper
        .as_deref_mut()
        .and_then(|shaper| shaper(sym.symbol.glyph(), rect, font_size));
    if let Some(quads) = quads.filter(|q| !q.is_empty()) {
        let start = primitives.len();
        emit_glyphs(
            &quads,
            options.effective_color(),
            options.z,
            primitives,
            payloads,
        );
        for p in &mut primitives[start..] {
            p.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(options.z, options.opacity.clamp(0.0, 1.0));
        }
        return;
    }

    // 非 Windows 或系统符号字体不可用时，确定性回退到内置 FluentIcon 矢量光栅。
    emit_fluent_icon(
        sym.symbol.fallback_fluent(),
        IconVariant::Regular,
        rect,
        options,
        scale,
        atlas,
        primitives,
        payloads,
    );
}

#[expect(clippy::too_many_arguments)]
fn emit_font_icon_source(
    font: &FontIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    symbol_shaper: &mut Option<SymbolShaper<'_>>,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let font_size = font
        .font_size
        .unwrap_or_else(|| rect.width().min(rect.height()))
        .max(1.0);
    let quads = symbol_shaper
        .as_deref_mut()
        .and_then(|shaper| shaper(font.glyph.as_ref(), rect, font_size));
    if let Some(quads) = quads.filter(|q| !q.is_empty()) {
        let start = primitives.len();
        emit_glyphs(
            &quads,
            options.effective_color(),
            options.z,
            primitives,
            payloads,
        );
        for p in &mut primitives[start..] {
            p.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(options.z, options.opacity.clamp(0.0, 1.0));
        }
        for (idx, overlay) in font.overlay_layers.iter().enumerate() {
            let ov_quads = symbol_shaper
                .as_deref_mut()
                .and_then(|shaper| shaper(overlay.glyph.as_ref(), rect, font_size));
            if let Some(ov_quads) = ov_quads.filter(|q| !q.is_empty()) {
                let ov_z = options.z.saturating_add(1 + idx as u16);
                let ov_start = primitives.len();
                emit_glyphs(
                    &ov_quads,
                    overlay.color.resolve(options),
                    ov_z,
                    primitives,
                    payloads,
                );
                for p in &mut primitives[ov_start..] {
                    p.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(ov_z, options.opacity.clamp(0.0, 1.0));
                }
            }
        }
        return;
    }

    let fallback = font.fallback.unwrap_or(FluentIcon::AllApps);
    emit_fluent_icon(
        fallback,
        IconVariant::Regular,
        rect,
        options,
        scale,
        atlas,
        primitives,
        payloads,
    );
}

fn hash_image_data(data: &IconImageData) -> u64 {
    match data {
        IconImageData::ExternalTexture(slot) => {
            hash_extend_fnv1a64(hash_bytes_fnv1a64(b"img:ext:"), &slot.to_le_bytes())
        }
        IconImageData::InlineRgba {
            width,
            height,
            pixels,
        } => {
            let mut h = hash_bytes_fnv1a64(b"img:rgba:");
            h = hash_extend_fnv1a64(h, &width.to_le_bytes());
            h = hash_extend_fnv1a64(h, &height.to_le_bytes());
            hash_extend_fnv1a64(h, pixels)
        }
        IconImageData::InlinePng(bytes) => {
            hash_extend_fnv1a64(hash_bytes_fnv1a64(b"img:png:"), bytes.as_ref())
        }
    }
}

fn decode_image_data_rgba(data: &IconImageData) -> Option<(u32, u32, Vec<u8>)> {
    match data {
        IconImageData::ExternalTexture(_) => None,
        IconImageData::InlineRgba {
            width,
            height,
            pixels,
        } => {
            if *width == 0 || *height == 0 {
                return None;
            }
            let expected = (*width as usize)
                .saturating_mul(*height as usize)
                .saturating_mul(4);
            if pixels.len() != expected {
                return None;
            }
            Some((*width, *height, pixels.to_vec()))
        }
        IconImageData::InlinePng(bytes) => decode_png_rgba8(bytes.as_ref()),
    }
}

fn fit_icon_subrect(rect: Rect, natural_w: u32, natural_h: u32, fit: IconObjectFit) -> Rect {
    if natural_w == 0 || natural_h == 0 {
        return rect;
    }
    match fit {
        IconObjectFit::Fill | IconObjectFit::Cover => rect,
        IconObjectFit::Contain => {
            let nw = natural_w as f32;
            let nh = natural_h as f32;
            let scale = (rect.width() / nw).min(rect.height() / nh);
            let w = nw * scale;
            let h = nh * scale;
            Rect::new(
                rect.origin.x + (rect.width() - w) * 0.5,
                rect.origin.y + (rect.height() - h) * 0.5,
                w,
                h,
            )
        }
    }
}

fn emit_bitmap_icon_source(
    bmp: &BitmapIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    if let IconImageData::ExternalTexture(slot) = bmp.data {
        let phys_w = (rect.width() * scale).round().max(1.0) as u32;
        let phys_h = (rect.height() * scale).round().max(1.0) as u32;
        let snapped = snap_icon_rect_to_physical_pixels(rect, phys_w, phys_h, scale);
        let tint = if bmp.show_as_monochrome {
            options.effective_color()
        } else {
            Token::NONE
        };
        push_rgba_slot_prim(
            snapped,
            slot as u32,
            [0.0, 0.0, 1.0, 1.0],
            tint,
            effective_color_opacity(options),
            ExternalTextureFilter::Nearest,
            options.z,
            primitives,
            payloads,
        );
        return;
    }

    let phys = physical_icon_size(rect.width().min(rect.height()), scale);
    let snapped = snap_icon_rect_to_physical_pixels(rect, phys, phys, scale);
    let h = hash_image_data(&bmp.data);
    if bmp.show_as_monochrome {
        let key = IconCacheKey {
            source_hash: h,
            phys_w: phys as u16,
            phys_h: phys as u16,
            mode: IconRasterMode::Monochrome,
        };
        if let Some(slot) = atlas.get_or_insert_r8(key, || {
            let (sw, sh, rgba) = decode_image_data_rgba(&bmp.data)?;
            let resized = if sw == phys && sh == phys {
                rgba
            } else {
                resize_rgba8_bilinear(&rgba, sw, sh, phys, phys)
            };
            Some(pack_rgba_alpha_mask_padded(&resized, phys, phys))
        }) {
            push_r8_slot_prim(
                snapped,
                slot.layer,
                slot.uv_rect,
                options.effective_color(),
                options.opacity,
                options.z,
                primitives,
                payloads,
            );
        }
    } else {
        let key = IconCacheKey {
            source_hash: h,
            phys_w: phys as u16,
            phys_h: phys as u16,
            mode: IconRasterMode::Multicolor,
        };
        if let Some(slot) = atlas.get_or_insert_rgba8(key, || {
            let (sw, sh, rgba) = decode_image_data_rgba(&bmp.data)?;
            let resized = if sw == phys && sh == phys {
                rgba
            } else {
                resize_rgba8_bilinear(&rgba, sw, sh, phys, phys)
            };
            Some(pack_rgba_straight_padded_bleed(&resized, phys, phys))
        }) {
            push_rgba_slot_prim(
                snapped,
                slot.layer,
                slot.uv_rect,
                Token::NONE,
                effective_color_opacity(options),
                ExternalTextureFilter::Nearest,
                options.z,
                primitives,
                payloads,
            );
        }
    }
}

fn emit_image_icon_source(
    img: &ImageIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    if let IconImageData::ExternalTexture(slot) = img.data {
        let phys_w = (rect.width() * scale).round().max(1.0) as u32;
        let phys_h = (rect.height() * scale).round().max(1.0) as u32;
        let snapped = snap_icon_rect_to_physical_pixels(rect, phys_w, phys_h, scale);
        push_rgba_slot_prim(
            snapped,
            slot as u32,
            [0.0, 0.0, 1.0, 1.0],
            Token::NONE,
            effective_color_opacity(options),
            ExternalTextureFilter::Nearest,
            options.z,
            primitives,
            payloads,
        );
        return;
    }

    let phys = physical_icon_size(rect.width().min(rect.height()), scale);
    let key = IconCacheKey {
        source_hash: hash_image_data(&img.data),
        phys_w: phys as u16,
        phys_h: phys as u16,
        mode: IconRasterMode::Multicolor,
    };
    let fitted = match &img.data {
        IconImageData::InlineRgba { width, height, .. } => {
            fit_icon_subrect(rect, *width, *height, img.fit)
        }
        _ => rect,
    };
    let phys_w = (fitted.width() * scale).round().max(1.0) as u32;
    let phys_h = (fitted.height() * scale).round().max(1.0) as u32;
    let snapped = snap_icon_rect_to_physical_pixels(fitted, phys_w, phys_h, scale);
    if let Some(slot) = atlas.get_or_insert_rgba8(key, || {
        let (sw, sh, rgba) = decode_image_data_rgba(&img.data)?;
        let resized = if sw == phys && sh == phys {
            rgba
        } else {
            resize_rgba8_bilinear(&rgba, sw, sh, phys, phys)
        };
        Some(pack_rgba_straight_padded_bleed(&resized, phys, phys))
    }) {
        push_rgba_slot_prim(
            snapped,
            slot.layer,
            slot.uv_rect,
            Token::NONE,
            effective_color_opacity(options),
            ExternalTextureFilter::Nearest,
            options.z,
            primitives,
            payloads,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_layered_icon_source(
    layered: &LayeredIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    symbol_shaper: &mut Option<SymbolShaper<'_>>,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    for (idx, layer) in layered.layers.iter().enumerate() {
        let layer_scale = layer.scale.max(0.05);
        let w = rect.width() * layer_scale;
        let h = rect.height() * layer_scale;
        let sub_rect = Rect::new(
            rect.origin.x + (rect.width() - w) * 0.5 + layer.offset.x * rect.width(),
            rect.origin.y + (rect.height() - h) * 0.5 + layer.offset.y * rect.height(),
            w,
            h,
        );
        let mut layer_opts = options;
        layer_opts.color = layer.color.resolve(options);
        layer_opts.opacity = (options.opacity * layer.opacity).clamp(0.0, 1.0);
        layer_opts.disabled = false;
        layer_opts.z = options.z.saturating_add(idx as u16);

        match &layer.source {
            IconLayerSource::Fluent { icon, variant } => {
                emit_fluent_icon(
                    *icon, *variant, sub_rect, layer_opts, scale, atlas, primitives, payloads,
                );
            }
            IconLayerSource::Path(path) => {
                emit_path_icon_source(
                    path, sub_rect, layer_opts, scale, atlas, primitives, payloads,
                );
            }
            IconLayerSource::Svg(svg) => {
                emit_svg_icon(
                    svg, sub_rect, layer_opts, scale, atlas, primitives, payloads,
                );
            }
            IconLayerSource::Font(font) => {
                emit_font_icon_source(
                    font,
                    sub_rect,
                    layer_opts,
                    scale,
                    atlas,
                    symbol_shaper,
                    primitives,
                    payloads,
                );
            }
            IconLayerSource::Bitmap(bmp) => {
                emit_bitmap_icon_source(
                    bmp, sub_rect, layer_opts, scale, atlas, primitives, payloads,
                );
            }
        }
    }
}

fn hash_system_kind(kind: &SystemIconKind) -> u64 {
    let mut h = hash_bytes_fnv1a64(b"sys:v1:");
    match kind {
        SystemIconKind::Stock(id) => {
            h = hash_extend_fnv1a64(h, b"stock:");
            hash_extend_fnv1a64(h, format!("{id:?}").as_bytes())
        }
        SystemIconKind::FileExtension(ext) => {
            h = hash_extend_fnv1a64(h, b"ext:");
            hash_extend_fnv1a64(h, ext.as_bytes())
        }
        SystemIconKind::FilePath(path) => {
            h = hash_extend_fnv1a64(h, b"path:");
            hash_extend_fnv1a64(h, path.to_string_lossy().as_bytes())
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_system_icon_source(
    sys: &SystemIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    system_extractor: Option<SystemIconExtractor<'_>>,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let phys = physical_icon_size(rect.width().min(rect.height()), scale);
    let snapped = snap_icon_rect_to_physical_pixels(rect, phys, phys, scale);
    if let Some(extractor) = system_extractor {
        let key = IconCacheKey {
            source_hash: hash_system_kind(&sys.kind),
            phys_w: phys as u16,
            phys_h: phys as u16,
            mode: IconRasterMode::Multicolor,
        };
        if let Some(slot) = atlas.get_or_insert_rgba8(key, || {
            let rgba = extractor(&sys.kind, phys)?;
            if rgba.len() != (phys as usize) * (phys as usize) * 4 {
                return None;
            }
            Some(pack_rgba_straight_padded_bleed(&rgba, phys, phys))
        }) {
            push_rgba_slot_prim(
                snapped,
                slot.layer,
                slot.uv_rect,
                Token::NONE,
                effective_color_opacity(options),
                ExternalTextureFilter::Nearest,
                options.z,
                primitives,
                payloads,
            );
            return;
        }
    }

    // 非 Windows 或系统提取不可用时，确定性回退到内置 FluentIcon 矢量光栅。
    emit_fluent_icon(
        sys.effective_fallback(),
        IconVariant::Regular,
        rect,
        options,
        scale,
        atlas,
        primitives,
        payloads,
    );
}

/// 发射动态/状态矢量图标（解析曲线直绘，零图集页抖动，严格遵守 `reduced_motion`）。
pub fn emit_animated_icon_source(
    anim: AnimatedIconSource,
    rect: Rect,
    options: IconRenderOptions,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let p = anim.effective_progress(options.reduced_motion);
    let color = options.effective_color();
    let side = rect.width().min(rect.height()).max(4.0);
    let cx = rect.origin.x + rect.width() * 0.5;
    let cy = rect.origin.y + rect.height() * 0.5;
    let stroke = (side * 0.085).clamp(1.2, 2.4);
    let z = options.z;

    let start_idx = primitives.len();
    let mut final_opacity = options.opacity.clamp(0.0, 1.0);

    match anim.preset {
        AnimatedIconPreset::RefreshSpin => {
            let angle = p * std::f32::consts::TAU;
            let r = side * 0.34;
            let steps = 8usize;
            let sweep = 275.0_f32.to_radians();
            let base = -40.0_f32.to_radians() + angle;
            for i in 0..steps {
                let a0 = base + sweep * (i as f32 / steps as f32);
                let a1 = base + sweep * ((i + 1) as f32 / steps as f32);
                curve_stroke(
                    [cx + r * a0.cos(), cy + r * a0.sin()],
                    [cx + r * a1.cos(), cy + r * a1.sin()],
                    stroke,
                    color,
                    z,
                    primitives,
                    payloads,
                );
            }
            // 旋转同步的箭头尖。
            let tip_a = base + sweep;
            let tip = [cx + r * tip_a.cos(), cy + r * tip_a.sin()];
            let tang = [-tip_a.sin(), tip_a.cos()];
            let rad = [tip_a.cos(), tip_a.sin()];
            let head = side * 0.16;
            let wing1 = [
                tip[0] - tang[0] * head + rad[0] * (head * 0.55),
                tip[1] - tang[1] * head + rad[1] * (head * 0.55),
            ];
            let wing2 = [
                tip[0] - tang[0] * head - rad[0] * (head * 0.65),
                tip[1] - tang[1] * head - rad[1] * (head * 0.65),
            ];
            curve_stroke(wing1, tip, stroke, color, z, primitives, payloads);
            curve_stroke(wing2, tip, stroke, color, z, primitives, payloads);
        }
        AnimatedIconPreset::Spinner => {
            let start_a = p * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let sweep =
                (0.25 + 0.55 * (p * std::f32::consts::PI).sin().abs()) * std::f32::consts::TAU;
            let r = side * 0.35;
            let steps = 8usize;
            for i in 0..steps {
                let a0 = start_a + sweep * (i as f32 / steps as f32);
                let a1 = start_a + sweep * ((i + 1) as f32 / steps as f32);
                curve_stroke(
                    [cx + r * a0.cos(), cy + r * a0.sin()],
                    [cx + r * a1.cos(), cy + r * a1.sin()],
                    stroke * 1.1,
                    color,
                    z,
                    primitives,
                    payloads,
                );
            }
        }
        AnimatedIconPreset::ChevronRotate { from_deg, to_deg } => {
            let rad = (from_deg + (to_deg - from_deg) * p).to_radians();
            let (s, c) = rad.sin_cos();
            let rot = |dx: f32, dy: f32| [cx + dx * c - dy * s, cy + dx * s + dy * c];
            let half = side * 0.24;
            let depth = side * 0.14;
            let left = rot(-half, -depth * 0.5);
            let mid = rot(0.0, depth);
            let right = rot(half, -depth * 0.5);
            chevron_strokes_shared_bbox(left, mid, right, stroke, color, z, primitives, payloads);
        }
        AnimatedIconPreset::CheckmarkDraw => {
            let p0 = [cx - side * 0.28, cy + side * 0.02];
            let p1 = [cx - side * 0.06, cy + side * 0.24];
            let p2 = [cx + side * 0.30, cy - side * 0.22];
            let t1 = (p / 0.4).clamp(0.0, 1.0);
            if t1 > 0.01 {
                let mid = [p0[0] + (p1[0] - p0[0]) * t1, p0[1] + (p1[1] - p0[1]) * t1];
                curve_stroke(p0, mid, stroke * 1.1, color, z, primitives, payloads);
            }
            if p > 0.4 {
                let t2 = ((p - 0.4) / 0.6).clamp(0.0, 1.0);
                let end = [p1[0] + (p2[0] - p1[0]) * t2, p1[1] + (p2[1] - p1[1]) * t2];
                curve_stroke(p1, end, stroke * 1.1, color, z, primitives, payloads);
            }
        }
        AnimatedIconPreset::Pulse => {
            let wave = (p * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let r = side * (0.24 + 0.12 * wave);
            final_opacity *= 0.55 + 0.45 * wave;
            let steps = 8usize;
            for i in 0..steps {
                let a0 = std::f32::consts::TAU * (i as f32 / steps as f32);
                let a1 = std::f32::consts::TAU * ((i + 1) as f32 / steps as f32);
                curve_stroke(
                    [cx + r * a0.cos(), cy + r * a0.sin()],
                    [cx + r * a1.cos(), cy + r * a1.sin()],
                    stroke,
                    color,
                    z,
                    primitives,
                    payloads,
                );
            }
        }
        AnimatedIconPreset::MenuToBack => {
            let hw = side * 0.30;
            let dy = side * 0.20;
            let top_l = [cx - hw, cy - dy * (1.0 - p)];
            let top_r = [cx + hw * (1.0 - p * 0.75), cy - dy];
            let mid_l = [cx - hw, cy];
            let mid_r = [cx + hw, cy];
            let bot_l = [cx - hw, cy + dy * (1.0 - p)];
            let bot_r = [cx + hw * (1.0 - p * 0.75), cy + dy];
            curve_stroke(top_l, top_r, stroke, color, z, primitives, payloads);
            curve_stroke(mid_l, mid_r, stroke, color, z, primitives, payloads);
            curve_stroke(bot_l, bot_r, stroke, color, z, primitives, payloads);
        }
        AnimatedIconPreset::MenuToClose => {
            let hw = side * 0.28;
            let dy = side * 0.20;
            let top_l = [cx - hw, cy - dy];
            let top_r = [cx + hw, cy - dy + 2.0 * dy * p];
            let bot_l = [cx - hw, cy + dy];
            let bot_r = [cx + hw, cy + dy - 2.0 * dy * p];
            curve_stroke(top_l, top_r, stroke, color, z, primitives, payloads);
            if p < 0.85 {
                let mid_half = hw * (1.0 - p);
                curve_stroke(
                    [cx - mid_half, cy],
                    [cx + mid_half, cy],
                    stroke,
                    color,
                    z,
                    primitives,
                    payloads,
                );
            }
            curve_stroke(bot_l, bot_r, stroke, color, z, primitives, payloads);
        }
    }

    for prim in &mut primitives[start_idx..] {
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, final_opacity);
    }
}

#[cfg(test)]
mod tests {
    use unbound_icons::{
        AnimatedIconPreset, DuotonePreset, FluentIcon, IconAtlas, IconRenderOptions, IconSource,
        StockIconId, Symbol, SymbolIconSource,
    };
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::icon_renderer::emit_icon_source;

    #[test]
    fn emits_fluent_and_duotone_icons_with_zero_reraster_on_theme_switch() {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let rect = Rect::new(0.0, 0.0, 20.0, 20.0);

        let duotone = IconSource::duotone(DuotonePreset::NavigationPane);
        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        emit_icon_source(
            &duotone,
            rect,
            IconRenderOptions::new(Token::TEXT_PRIMARY).with_accent(Token::ACCENT),
            1.5,
            &mut atlas,
            None,
            &mut prims,
            &mut payloads,
        );
        assert_eq!(prims.len(), 2);
        assert_eq!(atlas.stats().rasterizations, 2);

        // 切换强调色再次绘制，图集光栅化次数必须严格保持 2（零重光栅化）。
        atlas.begin_frame(2);
        prims.clear();
        payloads.clear();
        emit_icon_source(
            &duotone,
            rect,
            IconRenderOptions::new(Token::TEXT_PRIMARY).with_accent(Token::SUCCESS),
            1.5,
            &mut atlas,
            None,
            &mut prims,
            &mut payloads,
        );
        assert_eq!(prims.len(), 2);
        assert_eq!(atlas.stats().rasterizations, 2);
        assert_eq!(atlas.stats().cache_hits, 2);
    }

    #[test]
    fn symbol_and_system_icons_fallback_deterministically_when_platform_unavailable() {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let rect = Rect::new(0.0, 0.0, 24.0, 24.0);
        let mut prims = Vec::new();
        let mut payloads = Vec::new();

        emit_icon_source(
            &IconSource::Symbol(SymbolIconSource::new(Symbol::Settings)),
            rect,
            IconRenderOptions::default(),
            1.0,
            &mut atlas,
            None,
            &mut prims,
            &mut payloads,
        );
        emit_icon_source(
            &IconSource::system_stock(StockIconId::Folder),
            rect,
            IconRenderOptions::default(),
            1.0,
            &mut atlas,
            None,
            &mut prims,
            &mut payloads,
        );
        emit_icon_source(
            &IconSource::animated(AnimatedIconPreset::RefreshSpin, 0.5),
            rect,
            IconRenderOptions::default().with_reduced_motion(true),
            1.0,
            &mut atlas,
            None,
            &mut prims,
            &mut payloads,
        );
        emit_icon_source(
            &IconSource::fluent(FluentIcon::Refresh),
            rect,
            IconRenderOptions::default(),
            2.0,
            &mut atlas,
            None,
            &mut prims,
            &mut payloads,
        );
        assert!(prims.len() >= 10);
    }

    #[test]
    fn snap_icon_rect_aligns_origin_and_size_to_physical_pixels() {
        let rect = Rect::new(10.3, 20.7, 16.0, 16.0);
        let snapped_125 =
            crate::icon_renderer::snap_icon_rect_to_physical_pixels(rect, 20, 20, 1.25);
        assert!(
            ((snapped_125.origin.x * 1.25) - (snapped_125.origin.x * 1.25).round()).abs() < 1e-4
        );
        assert!(
            ((snapped_125.origin.y * 1.25) - (snapped_125.origin.y * 1.25).round()).abs() < 1e-4
        );
        assert!((snapped_125.width() * 1.25 - 20.0).abs() < 1e-4);
        assert!((snapped_125.height() * 1.25 - 20.0).abs() < 1e-4);

        let snapped_150 =
            crate::icon_renderer::snap_icon_rect_to_physical_pixels(rect, 24, 24, 1.5);
        assert!((snapped_150.width() * 1.5 - 24.0).abs() < 1e-4);
        assert!((snapped_150.height() * 1.5 - 24.0).abs() < 1e-4);
    }

    #[test]
    fn icon_emit_context_resolves_widget_output_and_overlays_preserving_clip_and_transform() {
        use crate::icon_renderer::{IconDrawCommand, IconEmitContext};
        use crate::{OverlaySurface, WidgetOutput};

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

        let mut output = WidgetOutput::default();
        output.icons.push(
            IconDrawCommand::centered(
                IconSource::fluent(FluentIcon::Search),
                Rect::new(4.2, 6.7, 24.0, 24.0),
                16.0,
                IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(3),
            )
            .with_clip(7)
            .with_transform(2),
        );
        let mut overlay = OverlaySurface::menu(42, Rect::new(0.0, 0.0, 120.0, 80.0));
        overlay.icons.push(
            IconDrawCommand::centered(
                IconSource::fluent(FluentIcon::Settings),
                Rect::new(8.0, 8.0, 20.0, 20.0),
                16.0,
                IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(5),
            )
            .with_clip(1),
        );
        output.overlays.push(overlay);

        let mut ctx = IconEmitContext::new(&mut atlas, 1.5);
        ctx.resolve_widget_output(&mut output);

        assert!(output.icons.is_empty());
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.primitives[0].clip_idx, 7);
        assert_eq!(output.primitives[0].transform_idx, 2);
        assert_eq!(output.primitives[0].depth_u16(), 3);

        assert!(output.overlays[0].icons.is_empty());
        assert_eq!(output.overlays[0].primitives.len(), 1);
        assert_eq!(output.overlays[0].primitives[0].clip_idx, 1);
        assert_eq!(output.overlays[0].primitives[0].depth_u16(), 5);
    }
}
