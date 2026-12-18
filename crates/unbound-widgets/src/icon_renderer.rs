//! 统一图标渲染管线：覆盖全部 8 大主流图标形态（ADR-0078）。
//!
//! 本模块将 `unbound_icons::IconSource` 统一发射为现有 `uber_normal` GPU 图元，
//! 实现零着色器修改的物理像素光栅化闭环：
//! - 单色 / 双色图层 → `u_atlas_r8[56..64]` + `PrimType::Glyph`（切换主题/Accent 零重光栅化）
//! - 多色 SVG / 全彩位图 / 系统图标 → `u_atlas_rgba[40..48]` + `PrimType::Image`（`Token::NONE` + `Nearest`）
//! - 动态矢量图标 → 解析曲线图元（零图集抖动，支持 `reduced_motion` 静态关键帧降级）
//! - 延迟图标指令（[`IconDrawCommand`]）与统一上下文（[`IconEmitContext`]）确保全部控件与宿主共享单一 `IconAtlas` 并满足 1:1 物理像素对齐。

use unbound_anim::{
    IconMotionOverride, IconMotionSlot, IconMotionSpec, IconMotionTier, IconSpringProfile,
};
use unbound_gpu::data::{
    CLIP_NONE, ExternalTextureFilter, GpuPayload, GpuPrimitiveInstance, GpuTransform,
    ImageChannelMask, PrimFlags, PrimType, SubElement, TRANSFORM_ANIMATED_BIT,
    TRANSFORM_INDEX_MASK, pack_rgba8,
};
use unbound_icons::{
    AnimatedIconPreset, AnimatedIconSource, BitmapIconSource, FillRule, FluentColorIcon,
    FluentIcon, FontIconSource, IconAtlas, IconAtlasStats, IconCacheKey, IconFilterMode,
    IconImageData, IconLayerColor, IconLayerSource, IconObjectFit, IconRasterMode,
    IconRenderOptions, IconSource, IconVariant, ImageIconSource, LayeredIconSource, LineCap,
    LineJoin, PathIconSource, PathPaint, SvgColorMode, SvgIconSource, SymbolIconSource,
    SystemIconKind, SystemIconSource, decode_png_rgba8, hash_bytes_fnv1a64, hash_extend_fnv1a64,
    pack_rgba_alpha_mask_padded, pack_rgba_straight_padded_bleed, physical_icon_size,
    rasterize_path_r8, rasterize_svg_r8, rasterize_svg_rgba8, resize_rgba8_bilinear,
    split_semantic_svg_layers,
};
use unbound_math::color::{Color, linear_to_srgb};
use unbound_math::{Affine2, Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{
    arc_stroke, chevron_strokes_shared_bbox, curve_stroke, glyphs as emit_glyphs, instance,
    quad_bezier_stroke,
};
use crate::{OverlaySurface, WINUI_DISABLED_OPACITY, WidgetOutput};

/// 平台原生系统图标提取回调（Windows 运行时接入 `unbound_platform::extract_system_icon_rgba`）。
pub type SystemIconExtractor<'a> = &'a dyn Fn(&SystemIconKind, u32) -> Option<Vec<u8>>;

/// 系统符号字体塑形回调（供 `Symbol` / `Font` 优先使用 `TextCtx::shape_symbol_glyph`）。
pub type SymbolShaper<'a> = &'a mut dyn FnMut(&str, Rect, f32) -> Option<Vec<GlyphQuad>>;

/// 附加在 [`IconDrawCommand`] 上的轻量图标微动效槽位绑定（`Copy`，零堆分配）。
///
/// 控件仅声明槽位身份、动效分级封顶 [`IconMotionSlot`]、默认三族 [`IconMotionSpec`]
/// 及可选状态目标值，由宿主 `IconMotionController` 在解析阶段单趟求值并驱动 Tier A/B/C 渲染。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct IconMotionBinding {
    /// 同控件内稳定槽位编号（与 `owner_node_key` 共同组成托管主键 `(owner_node_key, slot_id)`）。
    pub slot_id: u16,
    /// 可选显式触发节点键（用于复合控件子热区；`None` 时回退宿主 `owner_node_key`）。
    pub trigger_node: Option<u64>,
    /// 槽位允许的最高动效分级封顶描述符（编译期防强升）。
    pub slot: IconMotionSlot,
    /// 默认三族互斥动效声明（`OneShot` / `StateMorph` / `AmbientLoop`）。
    pub spec: IconMotionSpec,
    /// 可选次级状态形变声明（用于双通道复合图标，如密码框眼睛的眨眼 `OneShot` + 斜杠 `StateMorph`）。
    pub secondary_spec: Option<IconMotionSpec>,
    /// `StateMorph` 或 `ActiveStateLoop` 目标状态值（如 `Some(0.0)` / `Some(1.0)`；无状态目标为 `None`）。
    pub state_target: Option<f32>,
    /// 业务侧收窄动效覆写模式（`Default` / `Disabled` / `Preset(..)`）。
    pub override_mode: IconMotionOverride,
    /// 可选显式 `StateMorph` 主通道物理弹簧预设（`None` 时按声明类别与槽位档位自动推导）。
    pub spring_profile: Option<IconSpringProfile>,
    /// 可选显式次级 `StateMorph` 通道物理弹簧预设（`None` 时按次级声明类别与槽位档位自动推导）。
    pub secondary_spring_profile: Option<IconSpringProfile>,
}

impl IconMotionBinding {
    /// 构造默认无子热区重定向、无状态目标且遵循默认策略的图标微动效槽位绑定。
    #[must_use]
    pub const fn new(slot_id: u16, slot: IconMotionSlot, spec: IconMotionSpec) -> Self {
        Self {
            slot_id,
            trigger_node: None,
            slot,
            spec,
            secondary_spec: None,
            state_target: None,
            override_mode: IconMotionOverride::Default,
            spring_profile: None,
            secondary_spring_profile: None,
        }
    }

    /// 附加可选次级状态形变通道（如密码框眼睛的 `StateMorph` 斜杠绘制，P3 自动抢占 P1 主通道）。
    #[must_use]
    pub const fn with_secondary_spec(mut self, spec: IconMotionSpec) -> Self {
        self.secondary_spec = Some(spec);
        self
    }

    /// 显式指定主通道 `StateMorph` 的物理弹簧预设（运行期按槽位 `max_tier` 与 `MotionPolicy` 钳制）。
    #[must_use]
    pub const fn with_spring_profile(mut self, profile: IconSpringProfile) -> Self {
        self.spring_profile = Some(profile);
        self
    }

    /// 显式指定次级通道 `StateMorph` 的物理弹簧预设（运行期按槽位 `max_tier` 与 `MotionPolicy` 钳制）。
    #[must_use]
    pub const fn with_secondary_spring_profile(mut self, profile: IconSpringProfile) -> Self {
        self.secondary_spring_profile = Some(profile);
        self
    }

    /// 显式指定触发节点键（用于复合控件内部独立子热区）。
    #[must_use]
    pub const fn with_trigger_node(mut self, trigger_node: u64) -> Self {
        self.trigger_node = Some(trigger_node);
        self
    }

    /// 设置 `StateMorph` 目标状态值（自动钳制在调用侧或状态机内处理）。
    #[must_use]
    pub const fn with_state_target(mut self, target: f32) -> Self {
        self.state_target = Some(target);
        self
    }

    /// 设置业务侧收窄动效覆写模式。
    #[must_use]
    pub const fn with_override(mut self, override_mode: IconMotionOverride) -> Self {
        self.override_mode = override_mode;
        self
    }

    /// 返回该槽位允许的最高动效等级。
    #[must_use]
    pub const fn max_tier(self) -> IconMotionTier {
        self.slot.max_tier()
    }
}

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
    /// 可选图标微动效槽位绑定（`Copy` 轻量声明；为 `Some` 时在 `opacity <= 0.0` 下仍保持透明占位）。
    pub motion_slot: Option<IconMotionBinding>,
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
            motion_slot: None,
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

    /// 绑定图标微动效槽位（声明式 `Copy` 绑定，供宿主控制器单趟求值）。
    #[must_use]
    pub const fn with_motion_slot(mut self, binding: IconMotionBinding) -> Self {
        self.motion_slot = Some(binding);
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
    high_contrast: bool,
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
            high_contrast: false,
            system_extractor: None,
            symbol_shaper: None,
        }
    }

    /// 启用或关闭高对比度模式（启用时多色图标自动降级为单色 R8 掩码 + 文本前景令牌）。
    #[must_use]
    pub const fn with_high_contrast(mut self, high_contrast: bool) -> Self {
        self.high_contrast = high_contrast;
        self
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
        let mut local_transforms = vec![GpuTransform::IDENTITY];
        self.emit_icon_internal(
            source,
            rect,
            options,
            0,
            None,
            false,
            &mut local_transforms,
            primitives,
            payloads,
        );
    }

    #[expect(clippy::too_many_arguments)]
    fn emit_icon_internal(
        &mut self,
        source: &IconSource,
        rect: Rect,
        options: IconRenderOptions,
        transform_idx: u32,
        direct_rgba: Option<u32>,
        preserve_stable_shape: bool,
        transforms: &mut Vec<GpuTransform>,
        primitives: &mut Vec<GpuPrimitiveInstance>,
        payloads: &mut Vec<GpuPayload>,
    ) {
        let target = centered_icon_rect(rect, options.size);
        if target.width() <= 0.0 || target.height() <= 0.0 {
            return;
        }
        // `IconSource::Animated` 与绑定动效槽位的图标在 `opacity <= 0.0` 下仍发射透明占位图元，
        // 严格保持 `(primitives.len(), payloads.len())` 恒定（Stable Shape 不变量）。
        let keep_placeholder =
            preserve_stable_shape || matches!(source, IconSource::Animated(_) | IconSource::Rig(_));
        if options.opacity <= 0.0 && !keep_placeholder {
            return;
        }
        let filter = resolve_icon_texture_filter(options.filter, transform_idx);
        let prim_start = primitives.len();

        match source {
            IconSource::Fluent { icon, variant } => {
                let start = primitives.len();
                emit_fluent_icon(
                    *icon, *variant, target, options, self.scale, self.atlas, primitives, payloads,
                );
                apply_direct_color_to_glyphs(&mut primitives[start..], direct_rgba);
            }
            IconSource::FluentColor(color_icon) => {
                if self.high_contrast {
                    let mut hc_opts = options;
                    hc_opts.color = Token::TEXT_PRIMARY;
                    let start = primitives.len();
                    emit_fluent_icon(
                        color_icon.fallback_fluent(),
                        IconVariant::Regular,
                        target,
                        hc_opts,
                        self.scale,
                        self.atlas,
                        primitives,
                        payloads,
                    );
                    apply_direct_color_to_glyphs(&mut primitives[start..], direct_rgba);
                } else {
                    emit_fluent_color_icon(
                        *color_icon,
                        target,
                        options,
                        self.scale,
                        self.atlas,
                        filter,
                        primitives,
                        payloads,
                    );
                }
            }
            IconSource::Svg(svg) => {
                emit_svg_icon(
                    svg,
                    target,
                    options,
                    self.scale,
                    self.atlas,
                    self.high_contrast,
                    filter,
                    direct_rgba,
                    primitives,
                    payloads,
                );
            }
            IconSource::Path(path) => {
                let start = primitives.len();
                emit_path_icon_source(
                    path, target, options, self.scale, self.atlas, primitives, payloads,
                );
                apply_direct_color_to_glyphs(&mut primitives[start..], direct_rgba);
            }
            IconSource::Symbol(sym) => {
                let start = primitives.len();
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
                apply_direct_color_to_glyphs(&mut primitives[start..], direct_rgba);
            }
            IconSource::Font(font) => {
                emit_font_icon_source(
                    font,
                    target,
                    options,
                    self.scale,
                    self.atlas,
                    &mut self.symbol_shaper,
                    direct_rgba,
                    primitives,
                    payloads,
                );
            }
            IconSource::Bitmap(bmp) => {
                let start = primitives.len();
                emit_bitmap_icon_source(
                    bmp, target, options, self.scale, self.atlas, filter, primitives, payloads,
                );
                apply_direct_color_to_glyphs(&mut primitives[start..], direct_rgba);
            }
            IconSource::Image(img) => {
                emit_image_icon_source(
                    img, target, options, self.scale, self.atlas, filter, primitives, payloads,
                );
            }
            IconSource::Layered(layered) => {
                emit_layered_icon_source(
                    layered,
                    target,
                    options,
                    self.scale,
                    self.atlas,
                    self.high_contrast,
                    transform_idx,
                    transforms,
                    direct_rgba,
                    &mut self.symbol_shaper,
                    primitives,
                    payloads,
                );
                // 子层已在内部各自写回合成后的 `transform_idx`（或静止态继承父 `transform_idx`），直接返回。
                return;
            }
            IconSource::Duotone(preset) => {
                let layered = preset.to_layered_source();
                emit_layered_icon_source(
                    &layered,
                    target,
                    options,
                    self.scale,
                    self.atlas,
                    self.high_contrast,
                    transform_idx,
                    transforms,
                    direct_rgba,
                    &mut self.symbol_shaper,
                    primitives,
                    payloads,
                );
                return;
            }
            IconSource::Rig(rig) => {
                let layered = rig.evaluate(0.0);
                emit_layered_icon_source(
                    &layered,
                    target,
                    options,
                    self.scale,
                    self.atlas,
                    self.high_contrast,
                    transform_idx,
                    transforms,
                    direct_rgba,
                    &mut self.symbol_shaper,
                    primitives,
                    payloads,
                );
                return;
            }
            IconSource::System(sys) => {
                let start = primitives.len();
                emit_system_icon_source(
                    sys,
                    target,
                    options,
                    self.scale,
                    self.atlas,
                    filter,
                    self.system_extractor,
                    primitives,
                    payloads,
                );
                apply_direct_color_to_glyphs(&mut primitives[start..], direct_rgba);
            }
            IconSource::Animated(anim) => {
                emit_animated_icon_source(*anim, target, options, primitives, payloads);
            }
        }

        for prim in &mut primitives[prim_start..] {
            prim.transform_idx = transform_idx;
        }
    }

    /// 排空 `commands` 并将每条指令解析为 GPU 图元，支持 Tier B 子层动态变换注入 `transforms` 表，
    /// 并严格保留各自的 `clip_idx` 与合成后 `transform_idx`。
    pub fn resolve_commands(
        &mut self,
        commands: &mut Vec<IconDrawCommand>,
        transforms: &mut Vec<GpuTransform>,
        primitives: &mut Vec<GpuPrimitiveInstance>,
        payloads: &mut Vec<GpuPayload>,
    ) {
        if commands.is_empty() {
            return;
        }
        for cmd in commands.drain(..) {
            let start = primitives.len();
            let direct_rgba = cmd.direct_color.map(|color| {
                let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                pack_rgba8([
                    to_u8(linear_to_srgb(color.r)),
                    to_u8(linear_to_srgb(color.g)),
                    to_u8(linear_to_srgb(color.b)),
                    to_u8(color.a),
                ])
            });
            self.emit_icon_internal(
                &cmd.source,
                cmd.rect,
                cmd.options,
                cmd.transform_idx,
                direct_rgba,
                cmd.motion_slot.is_some(),
                transforms,
                primitives,
                payloads,
            );
            for prim in &mut primitives[start..] {
                prim.clip_idx = cmd.clip_idx;
            }
        }
    }

    /// 解析单个 [`OverlaySurface`] 中挂起的延迟图标指令。
    pub fn resolve_overlay(
        &mut self,
        overlay: &mut OverlaySurface,
        transforms: &mut Vec<GpuTransform>,
    ) {
        self.resolve_commands(
            &mut overlay.icons,
            transforms,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    }

    /// 解析 [`WidgetOutput`] 自身及其全部 [`OverlaySurface`] 中挂起的延迟图标指令。
    pub fn resolve_widget_output(
        &mut self,
        output: &mut WidgetOutput,
        transforms: &mut Vec<GpuTransform>,
    ) {
        self.resolve_commands(
            &mut output.icons,
            transforms,
            &mut output.primitives,
            &mut output.payloads,
        );
        for overlay in &mut output.overlays {
            self.resolve_overlay(overlay, transforms);
        }
    }

    /// 读取当前共享 [`IconAtlas`] 的轻量只读统计快照（含物理槽位数、GPU 上传次数与去重率）。
    #[must_use]
    pub fn atlas_stats(&self) -> IconAtlasStats {
        self.atlas.stats()
    }

    /// 释放指定系统图标在当前缩放比与目标矩形下对应的一级请求键引用；
    /// 当关联物理槽位引用归零时，对应图集槽位立即回收并可供后续复用。
    pub fn release_system_icon(
        &mut self,
        kind: &SystemIconKind,
        rect: Rect,
        explicit_size: Option<f32>,
    ) -> bool {
        let target = centered_icon_rect(rect, explicit_size);
        let key = system_icon_cache_key(kind, target, self.scale);
        self.atlas.release_rgba8(key)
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

/// 根据 [`IconFilterMode`] 与局部变换节点索引推导最终 GPU 采样滤波模式。
#[must_use]
const fn resolve_icon_texture_filter(
    mode: IconFilterMode,
    transform_idx: u32,
) -> ExternalTextureFilter {
    match mode {
        IconFilterMode::Auto => {
            if transform_idx == 0 {
                ExternalTextureFilter::Nearest
            } else {
                ExternalTextureFilter::Bilinear
            }
        }
        IconFilterMode::Nearest => ExternalTextureFilter::Nearest,
        IconFilterMode::Bilinear => ExternalTextureFilter::Bilinear,
    }
}

/// 仅对主前景 `PrimType::Glyph` 应用直传 sRGB RGBA8 前景色，严禁覆写 `PrimType::Image` 原彩图元。
fn apply_direct_color_to_glyphs(primitives: &mut [GpuPrimitiveInstance], direct_rgba: Option<u32>) {
    let Some(packed) = direct_rgba else {
        return;
    };
    for prim in primitives {
        if prim.prim_type() == PrimType::Glyph {
            prim.fill_token_or_uv = packed;
            prim.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
        }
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

/// 固定域前缀常量，确保内置 Fluent / FluentColor 数值哈希与外部 SVG/Path/System 源隔离。
const FLUENT_ICON_HASH_DOMAIN: u64 = 0x464C_5545_4E54_0001;
const FLUENT_COLOR_HASH_DOMAIN: u64 = 0x464C_5545_4E54_0002;
const FNV1A64_PRIME: u64 = 0x0000_0100_0000_01B3;

#[inline]
const fn hash_fluent_icon(icon: FluentIcon, variant: IconVariant) -> u64 {
    let variant_bits = match variant {
        IconVariant::Regular => 0u64,
        IconVariant::Filled => 1u64,
    };
    let packed = ((icon as u64) << 1) | variant_bits;
    (FLUENT_ICON_HASH_DOMAIN ^ packed).wrapping_mul(FNV1A64_PRIME)
}

#[inline]
const fn hash_fluent_color_icon(icon: FluentColorIcon) -> u64 {
    (FLUENT_COLOR_HASH_DOMAIN ^ (icon as u64)).wrapping_mul(FNV1A64_PRIME)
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
    // 使用枚举判别值轻量数值哈希，避免每帧扫描图标名称字符串。
    let key = IconCacheKey {
        source_hash: hash_fluent_icon(icon, variant),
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

#[expect(clippy::too_many_arguments)]
fn emit_fluent_color_icon(
    color_icon: FluentColorIcon,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    filter: ExternalTextureFilter,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let phys = physical_icon_size(rect.width().min(rect.height()), scale);
    let snapped = snap_icon_rect_to_physical_pixels(rect, phys, phys, scale);
    // 直接使用枚举判别值轻量数值哈希，避免每帧扫描整段内置多色 SVG 字符串。
    let key = IconCacheKey {
        source_hash: hash_fluent_color_icon(color_icon),
        phys_w: phys as u16,
        phys_h: phys as u16,
        mode: IconRasterMode::Multicolor,
    };
    if let Some(slot) =
        atlas.get_or_insert_rgba8(key, || rasterize_svg_rgba8(color_icon.svg(), phys, phys))
    {
        push_rgba_slot_prim(
            snapped,
            slot.layer,
            slot.uv_rect,
            Token::NONE,
            effective_color_opacity(options),
            filter,
            options.z,
            primitives,
            payloads,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_svg_icon(
    svg: &SvgIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    high_contrast: bool,
    filter: ExternalTextureFilter,
    direct_rgba: Option<u32>,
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
                let start = primitives.len();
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
                apply_direct_color_to_glyphs(&mut primitives[start..], direct_rgba);
            }
        }
        SvgColorMode::Multicolor if high_contrast => {
            let key = IconCacheKey {
                source_hash: base_hash,
                phys_w: phys as u16,
                phys_h: phys as u16,
                mode: IconRasterMode::Monochrome,
            };
            let color = if options.disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            if let Some(slot) = atlas.get_or_insert_r8(key, || rasterize_svg_r8(raw, phys, phys)) {
                let start = primitives.len();
                push_r8_slot_prim(
                    snapped,
                    slot.layer,
                    slot.uv_rect,
                    color,
                    options.opacity,
                    options.z,
                    primitives,
                    payloads,
                );
                apply_direct_color_to_glyphs(&mut primitives[start..], direct_rgba);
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
                    filter,
                    options.z,
                    primitives,
                    payloads,
                );
            }
        }
        SvgColorMode::SemanticTokens { primary, accent } => {
            let primary_tok = if options.disabled {
                Token::TEXT_DISABLED
            } else if primary == Token::NONE {
                Token::ICON_PRIMARY
            } else {
                primary
            };
            let accent_tok = if options.disabled {
                Token::TEXT_DISABLED
            } else if accent == Token::NONE {
                Token::ICON_ACCENT
            } else {
                accent
            };
            let secondary_tok = if options.disabled {
                Token::TEXT_DISABLED
            } else {
                Token::ICON_SECONDARY
            };

            // 先查图集缓存，仅在发生未命中时才延迟调用 `split_semantic_svg_layers(raw)`，
            // 彻底消除热路径缓存命中时的 3 遍 XML 拆层与堆分配。
            let mut parsed_layers = None;

            let key0 = IconCacheKey {
                source_hash: base_hash,
                phys_w: phys as u16,
                phys_h: phys as u16,
                mode: IconRasterMode::DuotoneLayer(0),
            };
            if let Some(slot0) = atlas.get_or_insert_r8(key0, || {
                let layers = parsed_layers.get_or_insert_with(|| split_semantic_svg_layers(raw));
                rasterize_svg_r8(&layers.primary, phys, phys)
            }) {
                let start0 = primitives.len();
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
                apply_direct_color_to_glyphs(&mut primitives[start0..], direct_rgba);
            }

            let key1 = IconCacheKey {
                source_hash: base_hash,
                phys_w: phys as u16,
                phys_h: phys as u16,
                mode: IconRasterMode::DuotoneLayer(1),
            };
            if let Some(slot1) = atlas.get_or_insert_r8(key1, || {
                let layers = parsed_layers.get_or_insert_with(|| split_semantic_svg_layers(raw));
                rasterize_svg_r8(&layers.accent, phys, phys)
            }) {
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

            let key2 = IconCacheKey {
                source_hash: base_hash,
                phys_w: phys as u16,
                phys_h: phys as u16,
                mode: IconRasterMode::DuotoneLayer(2),
            };
            // 若前两层均命中，则直接以无光栅化回调试探第三层缓存（存在即命中，缺失则零解析跳过）；
            // 若前面发生未命中，则复用已拆层结果按需光栅化可选第三层。
            let slot2 = if let Some(layers) = parsed_layers.as_ref() {
                layers.secondary.as_deref().and_then(|layer2_svg| {
                    atlas.get_or_insert_r8(key2, || rasterize_svg_r8(layer2_svg, phys, phys))
                })
            } else {
                atlas.get_or_insert_r8(key2, || None)
            };
            if let Some(slot2) = slot2 {
                push_r8_slot_prim(
                    snapped,
                    slot2.layer,
                    slot2.uv_rect,
                    secondary_tok,
                    options.opacity,
                    options.z.saturating_add(2),
                    primitives,
                    payloads,
                );
            }
        }
    }
}

#[inline]
const fn fill_rule_code(rule: FillRule) -> u8 {
    match rule {
        FillRule::NonZero => 0,
        FillRule::EvenOdd => 1,
    }
}

#[inline]
const fn line_cap_code(cap: LineCap) -> u8 {
    match cap {
        LineCap::Butt => 0,
        LineCap::Round => 1,
        LineCap::Square => 2,
    }
}

#[inline]
const fn line_join_code(join: LineJoin) -> u8 {
    match join {
        LineJoin::Miter => 0,
        LineJoin::Round => 1,
        LineJoin::Bevel => 2,
    }
}

fn hash_path_source(path: &PathIconSource) -> u64 {
    let mut h = hash_bytes_fnv1a64(b"path:v1:");
    h = hash_extend_fnv1a64(h, path.data.as_bytes());
    h = hash_extend_fnv1a64(h, &path.view_box.origin.x.to_bits().to_le_bytes());
    h = hash_extend_fnv1a64(h, &path.view_box.origin.y.to_bits().to_le_bytes());
    h = hash_extend_fnv1a64(h, &path.view_box.size.x.to_bits().to_le_bytes());
    h = hash_extend_fnv1a64(h, &path.view_box.size.y.to_bits().to_le_bytes());
    // 直接按字段位编码 PathPaint，避免热路径 format!("{:?}") 堆分配。
    match path.paint {
        PathPaint::Fill { fill_rule } => {
            let tag = [0u8, fill_rule_code(fill_rule)];
            hash_extend_fnv1a64(h, &tag)
        }
        PathPaint::Stroke { width, cap, join } => {
            let mut buf = [0u8; 7];
            buf[0] = 1;
            buf[1..5].copy_from_slice(&width.to_bits().to_le_bytes());
            buf[5] = line_cap_code(cap);
            buf[6] = line_join_code(join);
            hash_extend_fnv1a64(h, &buf)
        }
        PathPaint::FillAndStroke {
            fill_rule,
            stroke_width,
            cap,
            join,
        } => {
            let mut buf = [0u8; 8];
            buf[0] = 2;
            buf[1] = fill_rule_code(fill_rule);
            buf[2..6].copy_from_slice(&stroke_width.to_bits().to_le_bytes());
            buf[6] = line_cap_code(cap);
            buf[7] = line_join_code(join);
            hash_extend_fnv1a64(h, &buf)
        }
    }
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
    direct_rgba: Option<u32>,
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
        apply_direct_color_to_glyphs(&mut primitives[start..], direct_rgba);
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
                if overlay.color == IconLayerColor::Foreground {
                    apply_direct_color_to_glyphs(&mut primitives[ov_start..], direct_rgba);
                }
            }
        }
        return;
    }

    let fallback = font.fallback.unwrap_or(FluentIcon::AllApps);
    let start = primitives.len();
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
    apply_direct_color_to_glyphs(&mut primitives[start..], direct_rgba);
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

#[expect(clippy::too_many_arguments)]
fn emit_bitmap_icon_source(
    bmp: &BitmapIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    filter: ExternalTextureFilter,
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
            filter,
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
                filter,
                options.z,
                primitives,
                payloads,
            );
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_image_icon_source(
    img: &ImageIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    filter: ExternalTextureFilter,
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
            filter,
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
            filter,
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
    high_contrast: bool,
    parent_transform_idx: u32,
    transforms: &mut Vec<GpuTransform>,
    direct_rgba: Option<u32>,
    symbol_shaper: &mut Option<SymbolShaper<'_>>,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    for (idx, layer) in layered.layers.iter().enumerate() {
        // 静/动严格分离：`sub_rect` 仅由静态 `offset`/`scale` 决定，运动期严禁改写光栅尺寸。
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
        // 透传禁用态：单色子层走 Token::TEXT_DISABLED，原彩子层应用 WINUI_DISABLED_OPACITY。
        layer_opts.disabled = options.disabled;
        layer_opts.z = options.z.saturating_add(idx as u16);

        let layer_transform_idx = if layer.transform.is_identity() {
            parent_transform_idx
        } else {
            let pivot = Vec2::new(
                sub_rect.origin.x + sub_rect.width() * layer.transform.pivot.x,
                sub_rect.origin.y + sub_rect.height() * layer.transform.pivot.y,
            );
            let translate = Vec2::new(
                layer.transform.translate.x * sub_rect.width(),
                layer.transform.translate.y * sub_rect.height(),
            );
            let local_affine = Affine2::around(
                pivot,
                layer.transform.scale_xy,
                layer.transform.rotation_rad,
                translate,
            );
            let parent_raw = (parent_transform_idx & TRANSFORM_INDEX_MASK) as usize;
            let parent_affine = transforms
                .get(parent_raw)
                .copied()
                .unwrap_or(GpuTransform::IDENTITY)
                .to_affine();
            let composed = parent_affine.then(&local_affine);
            if transforms.is_empty() {
                transforms.push(GpuTransform::IDENTITY);
            }
            let idx_val = (u32::try_from(transforms.len()).unwrap_or(TRANSFORM_INDEX_MASK)
                & TRANSFORM_INDEX_MASK)
                | TRANSFORM_ANIMATED_BIT;
            transforms.push(GpuTransform::from_affine(composed));
            idx_val
        };
        let layer_filter = resolve_icon_texture_filter(options.filter, layer_transform_idx);

        let layer_direct = matches!(layer.color, IconLayerColor::Foreground)
            .then_some(direct_rgba)
            .flatten();
        let layer_start = primitives.len();

        match &layer.source {
            IconLayerSource::Fluent { icon, variant } => {
                emit_fluent_icon(
                    *icon, *variant, sub_rect, layer_opts, scale, atlas, primitives, payloads,
                );
                apply_direct_color_to_glyphs(&mut primitives[layer_start..], layer_direct);
            }
            IconLayerSource::Path(path) => {
                emit_path_icon_source(
                    path, sub_rect, layer_opts, scale, atlas, primitives, payloads,
                );
                apply_direct_color_to_glyphs(&mut primitives[layer_start..], layer_direct);
            }
            IconLayerSource::Svg(svg) => {
                emit_svg_icon(
                    svg,
                    sub_rect,
                    layer_opts,
                    scale,
                    atlas,
                    high_contrast,
                    layer_filter,
                    layer_direct,
                    primitives,
                    payloads,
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
                    layer_direct,
                    primitives,
                    payloads,
                );
            }
            IconLayerSource::Bitmap(bmp) => {
                emit_bitmap_icon_source(
                    bmp,
                    sub_rect,
                    layer_opts,
                    scale,
                    atlas,
                    layer_filter,
                    primitives,
                    payloads,
                );
                apply_direct_color_to_glyphs(&mut primitives[layer_start..], layer_direct);
            }
        }

        for prim in &mut primitives[layer_start..] {
            prim.transform_idx = layer_transform_idx;
        }
    }
}

fn hash_system_kind(kind: &SystemIconKind) -> u64 {
    let mut h = hash_bytes_fnv1a64(b"sys:v1:");
    match kind {
        SystemIconKind::Stock(id) => {
            // 直接按枚举判别值位编码，避免 format!("{id:?}") 堆分配。
            h = hash_extend_fnv1a64(h, b"stock:");
            hash_extend_fnv1a64(h, &(*id as u32).to_le_bytes())
        }
        SystemIconKind::FileExtension(ext) => {
            h = hash_extend_fnv1a64(h, b"ext:");
            hash_extend_fnv1a64(h, ext.as_bytes())
        }
        SystemIconKind::FilePath(path) => {
            h = hash_extend_fnv1a64(h, b"path:");
            hash_extend_fnv1a64(h, path.as_os_str().as_encoded_bytes())
        }
    }
}

/// 构造系统图标在指定目标矩形与 DPI 缩放比下的一级请求缓存键。
#[must_use]
pub fn system_icon_cache_key(kind: &SystemIconKind, rect: Rect, scale: f32) -> IconCacheKey {
    let phys = physical_icon_size(rect.width().min(rect.height()), scale);
    IconCacheKey {
        source_hash: hash_system_kind(kind),
        phys_w: phys as u16,
        phys_h: phys as u16,
        mode: IconRasterMode::Multicolor,
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_system_icon_source(
    sys: &SystemIconSource,
    rect: Rect,
    options: IconRenderOptions,
    scale: f32,
    atlas: &mut IconAtlas,
    filter: ExternalTextureFilter,
    system_extractor: Option<SystemIconExtractor<'_>>,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let phys = physical_icon_size(rect.width().min(rect.height()), scale);
    let snapped = snap_icon_rect_to_physical_pixels(rect, phys, phys, scale);
    if let Some(extractor) = system_extractor {
        let key = system_icon_cache_key(&sys.kind, rect, scale);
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
                filter,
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

/// 在解析圆弧末端发射顺切线方向的对称 V 形箭头（共享包围盒避免 DPI 下两翼错位）。
#[allow(clippy::too_many_arguments)]
fn emit_arc_arrowhead(
    center: [f32; 2],
    radius: f32,
    tip_angle: f32,
    head_len: f32,
    stroke: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let tip = [
        center[0] + radius * tip_angle.cos(),
        center[1] + radius * tip_angle.sin(),
    ];
    let tang = [-tip_angle.sin(), tip_angle.cos()];
    let rad = [tip_angle.cos(), tip_angle.sin()];
    let wing1 = [
        tip[0] - tang[0] * head_len + rad[0] * (head_len * 0.62),
        tip[1] - tang[1] * head_len + rad[1] * (head_len * 0.62),
    ];
    let wing2 = [
        tip[0] - tang[0] * head_len - rad[0] * (head_len * 0.62),
        tip[1] - tang[1] * head_len - rad[1] * (head_len * 0.62),
    ];
    chevron_strokes_shared_bbox(wing1, tip, wing2, stroke, color, z, primitives, payloads);
}

/// 发射动态/状态矢量图标（解析圆弧/曲线直绘，零图集页抖动，严格遵守 `reduced_motion`）。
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
    // 按光学尺寸比例缩放线宽（覆盖 16px 小图标至 72px Hero 大图标，与静态 FluentIcon 笔触一致）。
    let stroke = (side * 0.085).clamp(1.2, 7.0);
    let z = options.z;

    let start_idx = primitives.len();
    let mut final_opacity = options.opacity.clamp(0.0, 1.0);
    let mut apply_uniform_opacity = true;

    match anim.preset {
        AnimatedIconPreset::RefreshSpin => {
            // 与静态 FluentIcon::Refresh / RotateCw（20×20 viewBox，r=6.5，弧尾 +11.5° -> 箭头 -33.2°/326.8°）严格对齐，
            // 避免悬停启动或收尾切回静态 SVG 时出现约 91.8° 的瞬时跳变。
            let angle = p * std::f32::consts::TAU;
            let r = side * 0.325;
            let sweep = 315.3_f32.to_radians();
            let base = 11.5_f32.to_radians() + angle;
            arc_stroke(
                [cx, cy],
                r,
                base,
                sweep,
                stroke,
                color,
                final_opacity,
                z,
                primitives,
                payloads,
            );
            emit_arc_arrowhead(
                [cx, cy],
                r,
                base + sweep,
                side * 0.16,
                stroke,
                color,
                z,
                primitives,
                payloads,
            );
        }
        AnimatedIconPreset::SyncSpin => {
            // 与静态 FluentIcon::Sync（20×20 viewBox，r=6.0，顶弧 -142.8° -> -32.5°，扫描角 110.3°）严格对齐，
            // 避免起止切回静态 SVG 时出现 12.5° 角度及半径跳变。
            let angle = p * std::f32::consts::TAU;
            let r = side * 0.30;
            let sweep = 110.3_f32.to_radians();
            let base_top = -142.8_f32.to_radians() + angle;
            for offset in [0.0_f32, std::f32::consts::PI] {
                let start = base_top + offset;
                arc_stroke(
                    [cx, cy],
                    r,
                    start,
                    sweep,
                    stroke,
                    color,
                    final_opacity,
                    z,
                    primitives,
                    payloads,
                );
                emit_arc_arrowhead(
                    [cx, cy],
                    r,
                    start + sweep,
                    side * 0.145,
                    stroke,
                    color,
                    z,
                    primitives,
                    payloads,
                );
            }
        }
        AnimatedIconPreset::Spinner => {
            let start_a = p * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let sweep =
                (0.25 + 0.55 * (p * std::f32::consts::PI).sin().abs()) * std::f32::consts::TAU;
            let r = side * 0.35;
            arc_stroke(
                [cx, cy],
                r,
                start_a,
                sweep,
                stroke * 1.1,
                color,
                final_opacity,
                z,
                primitives,
                payloads,
            );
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
            // 恒定发射 2 条 `curve_stroke`，未到达段退化为零长透明占位以满足 Stable Shape。
            apply_uniform_opacity = false;
            let p0 = [cx - side * 0.28, cy + side * 0.02];
            let p1 = [cx - side * 0.06, cy + side * 0.24];
            let p2 = [cx + side * 0.30, cy - side * 0.22];
            let t1 = (p / 0.4).clamp(0.0, 1.0);
            let mid = [p0[0] + (p1[0] - p0[0]) * t1, p0[1] + (p1[1] - p0[1]) * t1];
            let op1 = if t1 > 0.01 { final_opacity } else { 0.0 };
            curve_stroke(p0, mid, stroke * 1.1, color, z, primitives, payloads);
            if let Some(last) = primitives.last_mut() {
                last.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, op1);
            }

            let t2 = ((p - 0.4) / 0.6).clamp(0.0, 1.0);
            let end = [p1[0] + (p2[0] - p1[0]) * t2, p1[1] + (p2[1] - p1[1]) * t2];
            let op2 = if p > 0.4 { final_opacity } else { 0.0 };
            curve_stroke(p1, end, stroke * 1.1, color, z, primitives, payloads);
            if let Some(last) = primitives.last_mut() {
                last.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, op2);
            }
        }
        AnimatedIconPreset::Pulse => {
            let wave = (p * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let r = side * (0.24 + 0.12 * wave);
            final_opacity *= 0.55 + 0.45 * wave;
            arc_stroke(
                [cx, cy],
                r,
                0.0,
                std::f32::consts::TAU,
                stroke,
                color,
                final_opacity,
                z,
                primitives,
                payloads,
            );
        }
        AnimatedIconPreset::MenuToBack => {
            // 与静态 FluentIcon::Menu（M3 5.5H17M3 10H17M3 14.5H17）静止尺寸严格对齐。
            let hw = side * 0.35;
            let dy = side * 0.225;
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
            // 恒定发射 3 条 `curve_stroke`，中线在 `p >= 0.85` 时退化为 `opacity = 0.0` 透明占位。
            apply_uniform_opacity = false;
            let hw = side * 0.28;
            let dy = side * 0.20;
            let top_l = [cx - hw, cy - dy];
            let top_r = [cx + hw, cy - dy + 2.0 * dy * p];
            let bot_l = [cx - hw, cy + dy];
            let bot_r = [cx + hw, cy + dy - 2.0 * dy * p];

            curve_stroke(top_l, top_r, stroke, color, z, primitives, payloads);
            if let Some(last) = primitives.last_mut() {
                last.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, final_opacity);
            }

            let mid_half = hw * (1.0 - p).max(0.0);
            let mid_opacity = if p < 0.85 { final_opacity } else { 0.0 };
            curve_stroke(
                [cx - mid_half, cy],
                [cx + mid_half, cy],
                stroke,
                color,
                z,
                primitives,
                payloads,
            );
            if let Some(last) = primitives.last_mut() {
                last.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, mid_opacity);
            }

            curve_stroke(bot_l, bot_r, stroke, color, z, primitives, payloads);
            if let Some(last) = primitives.last_mut() {
                last.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, final_opacity);
            }
        }
        AnimatedIconPreset::EyeBlink { .. } => {
            // 恒定 4 图元 + 3 载荷（上/下眼睑解析二次贝塞尔 + 瞳孔圆角矩形 + 隐藏斜杠）。
            apply_uniform_opacity = false;
            let eff_blink = if p <= 0.0 || p >= 1.0 {
                0.0
            } else if p <= 0.38 {
                (p / 0.38).clamp(0.0, 1.0).powf(1.8)
            } else {
                let u = ((p - 0.38) / 0.62).clamp(0.0, 1.0);
                (1.0 - u).powf(2.2)
            };
            let eff_slash = anim
                .preset
                .effective_slash_progress(anim.reduced_motion || options.reduced_motion)
                .unwrap_or(0.0);
            let pt = |vx: f32, vy: f32| -> [f32; 2] {
                [
                    cx + (vx - 10.0) / 20.0 * side,
                    cy + (vy - 10.0) / 20.0 * side,
                ]
            };

            // 1. 上眼睑（1 PrimType::Curve + 1 GpuPayload）
            quad_bezier_stroke(
                pt(2.5, 10.0),
                pt(10.0, 12.2 * eff_blink),
                pt(17.5, 10.0),
                stroke,
                color,
                final_opacity,
                z,
                primitives,
                payloads,
            );
            // 2. 下眼睑（1 PrimType::Curve + 1 GpuPayload）
            quad_bezier_stroke(
                pt(2.5, 10.0),
                pt(10.0, 20.0 - 7.4 * eff_blink),
                pt(17.5, 10.0),
                stroke,
                color,
                final_opacity,
                z,
                primitives,
                payloads,
            );
            // 3. 瞳孔（1 PrimType::RoundedRect + 0 GpuPayload，CORNER_EXEMPT）
            let pupil_d = side * (5.0 / 20.0);
            let pupil_h = pupil_d * (1.0 - 0.85 * eff_blink).max(0.15);
            let pupil_rect = Rect::new(cx - pupil_d * 0.5, cy - pupil_h * 0.5, pupil_d, pupil_h);
            let pupil_fade = if eff_blink <= 0.55 {
                1.0
            } else if eff_blink >= 0.90 {
                0.0
            } else {
                1.0 - (eff_blink - 0.55) / 0.35
            };
            let mut pupil = instance(
                pupil_rect,
                [pupil_h * 0.5; 4],
                color,
                Token::NONE,
                0.0,
                0.0,
                PrimType::RoundedRect,
                SubElement::Content,
                z,
            );
            pupil.prim_type_and_flags |= u32::from(PrimFlags::CORNER_EXEMPT.bits()) << 16;
            pupil.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
                z,
                (final_opacity * pupil_fade).clamp(0.0, 1.0),
            );
            primitives.push(pupil);

            // 4. 明/密文斜杠（1 PrimType::Curve + 1 GpuPayload；未激活时零长透明占位）
            let s0 = pt(3.5, 3.5);
            let s1 = pt(3.5 + 13.0 * eff_slash, 3.5 + 13.0 * eff_slash);
            let slash_opacity = if eff_slash <= 0.001 {
                0.0
            } else {
                final_opacity
            };
            quad_bezier_stroke(
                s0,
                [(s0[0] + s1[0]) * 0.5, (s0[1] + s1[1]) * 0.5],
                s1,
                stroke,
                color,
                slash_opacity,
                z,
                primitives,
                payloads,
            );
        }
        AnimatedIconPreset::StarPop => {
            // 恒定 10 条解析描边（20x20 归一化五角星顶点常量 + <= 8% 弹性微缩放，严格零贴点）。
            apply_uniform_opacity = false;
            // 与静态 FluentIcon::Star 顶点坐标严格对齐，消除悬停起止瞬间的轻微缩放跳变。
            const STAR_VERTICES: [[f32; 2]; 10] = [
                [10.0, 3.2],
                [12.1, 7.5],
                [16.8, 8.2],
                [13.4, 11.5],
                [14.2, 16.2],
                [10.0, 14.0],
                [5.8, 16.2],
                [6.6, 11.5],
                [3.2, 8.2],
                [7.9, 7.5],
            ];
            let pop_scale = if p <= 0.0 || p >= 1.0 {
                1.0
            } else {
                1.0 + 0.08 * (p * std::f32::consts::PI).sin()
            };
            let pt = |v: [f32; 2]| -> [f32; 2] {
                [
                    cx + (v[0] - 10.0) / 20.0 * side * pop_scale,
                    cy + (v[1] - 10.0) / 20.0 * side * pop_scale,
                ]
            };
            for edge in 0..STAR_VERTICES.len() {
                let a = pt(STAR_VERTICES[edge]);
                let b = pt(STAR_VERTICES[(edge + 1) % STAR_VERTICES.len()]);
                quad_bezier_stroke(
                    a,
                    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5],
                    b,
                    stroke,
                    color,
                    final_opacity,
                    z,
                    primitives,
                    payloads,
                );
            }
        }
        AnimatedIconPreset::HeartBeat => {
            // 恒定 4 段解析二次贝塞尔爱心轮廓 + 双峰轻搏（峰值 <= 8% 过冲，严格零贴点）。
            apply_uniform_opacity = false;
            let beat_scale = if p <= 0.0 || p >= 1.0 {
                1.0
            } else if p < 0.45 {
                1.0 + 0.08 * ((p / 0.45) * std::f32::consts::PI).sin()
            } else {
                1.0 + 0.045 * (((p - 0.45) / 0.55) * std::f32::consts::PI).sin()
            };
            let pt = |vx: f32, vy: f32| -> [f32; 2] {
                [
                    cx + (vx - 10.0) / 20.0 * side * beat_scale,
                    cy + (vy - 10.0) / 20.0 * side * beat_scale,
                ]
            };
            // 左上半圆弧 -> 左下收尖 -> 右下收尖 -> 右上半圆弧
            quad_bezier_stroke(
                pt(10.0, 6.2),
                pt(5.5, 1.8),
                pt(3.0, 7.6),
                stroke,
                color,
                final_opacity,
                z,
                primitives,
                payloads,
            );
            quad_bezier_stroke(
                pt(3.0, 7.6),
                pt(2.6, 12.2),
                pt(10.0, 17.0),
                stroke,
                color,
                final_opacity,
                z,
                primitives,
                payloads,
            );
            quad_bezier_stroke(
                pt(10.0, 17.0),
                pt(17.4, 12.2),
                pt(17.0, 7.6),
                stroke,
                color,
                final_opacity,
                z,
                primitives,
                payloads,
            );
            quad_bezier_stroke(
                pt(17.0, 7.6),
                pt(14.5, 1.8),
                pt(10.0, 6.2),
                stroke,
                color,
                final_opacity,
                z,
                primitives,
                payloads,
            );
        }
    }

    if apply_uniform_opacity {
        for prim in &mut primitives[start_idx..] {
            prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, final_opacity);
        }
    }
}

#[cfg(test)]
mod tests {
    use unbound_gpu::data::PrimType;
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
        assert!(prims.len() >= 6);
    }

    #[test]
    fn circular_animated_presets_emit_analytic_arcs_and_scale_stroke_with_size() {
        let mut atlas = IconAtlas::new();
        let hero_rect = Rect::new(0.0, 0.0, 72.0, 72.0);
        let small_rect = Rect::new(0.0, 0.0, 16.0, 16.0);

        for (preset, expected_arcs) in [
            (AnimatedIconPreset::RefreshSpin, 1usize),
            (AnimatedIconPreset::SyncSpin, 2usize),
            (AnimatedIconPreset::Spinner, 1usize),
            (AnimatedIconPreset::Pulse, 1usize),
        ] {
            let mut prims = Vec::new();
            let mut payloads = Vec::new();
            emit_icon_source(
                &IconSource::animated(preset, 0.25),
                hero_rect,
                IconRenderOptions::default(),
                1.0,
                &mut atlas,
                None,
                &mut prims,
                &mut payloads,
            );
            let arc_prims: Vec<_> = prims
                .iter()
                .filter(|p| (p.prim_type_and_flags & 0xFFFF) == PrimType::Arc as u32)
                .collect();
            assert_eq!(
                arc_prims.len(),
                expected_arcs,
                "preset {preset:?} must emit analytic PrimType::Arc primitives instead of polygon chords"
            );
            for arc in arc_prims {
                let pl = payloads[arc.extra_payload_idx as usize];
                assert!(
                    pl.line_width > 5.0,
                    "72px hero preset {preset:?} must scale stroke proportionally (got {})",
                    pl.line_width
                );
            }
        }

        // 校验 16px 小图标保持纤细笔触，且 SyncSpin 严格遵守 reduced_motion 降级。
        let mut small_prims = Vec::new();
        let mut small_payloads = Vec::new();
        emit_icon_source(
            &IconSource::animated(AnimatedIconPreset::SyncSpin, 0.5),
            small_rect,
            IconRenderOptions::default().with_reduced_motion(true),
            1.0,
            &mut atlas,
            None,
            &mut small_prims,
            &mut small_payloads,
        );
        let mut zero_prims = Vec::new();
        let mut zero_payloads = Vec::new();
        emit_icon_source(
            &IconSource::animated(AnimatedIconPreset::SyncSpin, 0.0),
            small_rect,
            IconRenderOptions::default(),
            1.0,
            &mut atlas,
            None,
            &mut zero_prims,
            &mut zero_payloads,
        );
        assert_eq!(small_prims.len(), zero_prims.len());
        assert_eq!(small_payloads[0].p2, zero_payloads[0].p2);
        assert!(
            (small_payloads[0].line_width - 1.36).abs() < 0.05,
            "16px SyncSpin stroke should stay crisp near 1.36px (got {})",
            small_payloads[0].line_width
        );
    }

    #[test]
    fn spin_presets_align_with_static_fluent_geometry_and_return_to_origin() {
        let mut atlas = IconAtlas::new();
        let rect = Rect::new(0.0, 0.0, 20.0, 20.0);

        for (preset, expected_start_deg, expected_sweep_deg, expected_r) in [
            (
                AnimatedIconPreset::RefreshSpin,
                11.5_f32,
                315.3_f32,
                6.5_f32,
            ),
            (AnimatedIconPreset::SyncSpin, -142.8_f32, 110.3_f32, 6.0_f32),
        ] {
            let mut p0_prims = Vec::new();
            let mut p0_payloads = Vec::new();
            emit_icon_source(
                &IconSource::animated(preset, 0.0),
                rect,
                IconRenderOptions::default(),
                1.0,
                &mut atlas,
                None,
                &mut p0_prims,
                &mut p0_payloads,
            );
            let mut p1_prims = Vec::new();
            let mut p1_payloads = Vec::new();
            emit_icon_source(
                &IconSource::animated(preset, 1.0),
                rect,
                IconRenderOptions::default(),
                1.0,
                &mut atlas,
                None,
                &mut p1_prims,
                &mut p1_payloads,
            );
            let arc0 = p0_prims
                .iter()
                .find(|p| (p.prim_type_and_flags & 0xFFFF) == PrimType::Arc as u32)
                .expect("arc primitive at p=0");
            let arc1 = p1_prims
                .iter()
                .find(|p| (p.prim_type_and_flags & 0xFFFF) == PrimType::Arc as u32)
                .expect("arc primitive at p=1");
            let pl0 = p0_payloads[arc0.extra_payload_idx as usize];
            let pl1 = p1_payloads[arc1.extra_payload_idx as usize];

            let start0 = pl0.p2[0] - pl0.p2[1];
            let sweep0 = pl0.p2[1] * 2.0;
            let start1 = pl1.p2[0] - pl1.p2[1];
            // 半径与扫描角与静态 SVG 一致
            assert!(
                (pl0.p1[0] - expected_r).abs() < 0.05,
                "{preset:?} radius mismatch: got {}, expected {expected_r}",
                pl0.p1[0]
            );
            assert!(
                (sweep0.to_degrees() - expected_sweep_deg).abs() < 0.2,
                "{preset:?} sweep mismatch: got {} deg, expected {expected_sweep_deg} deg",
                sweep0.to_degrees()
            );
            assert!(
                (start0.to_degrees() - expected_start_deg).abs() < 0.2,
                "{preset:?} start angle mismatch: got {} deg, expected {expected_start_deg} deg",
                start0.to_degrees()
            );
            // p=1.0 转满 360° 精确回到起点（mod TAU == 0）
            let delta = (start1 - start0 - std::f32::consts::TAU).abs();
            assert!(
                delta < 1e-4,
                "{preset:?} must complete exact 360deg rotation from p=0 to p=1 (delta={delta})"
            );
        }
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
        let mut transforms = vec![unbound_gpu::data::GpuTransform::IDENTITY];
        ctx.resolve_widget_output(&mut output, &mut transforms);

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

    #[test]
    fn widget_icon_fluent_color_and_from_conversions_emit_image_with_zero_reraster() {
        use unbound_gpu::data::PrimType;
        use unbound_icons::FluentColorIcon;

        use crate::icon_renderer::{IconDrawCommand, IconEmitContext};
        use crate::{WidgetIcon, push_widget_icon_command};

        let color_icon: WidgetIcon = FluentColorIcon::Settings.into();
        assert_eq!(
            color_icon,
            WidgetIcon::fluent_color(FluentColorIcon::Settings)
        );

        let duotone_icon: WidgetIcon = DuotonePreset::NavigationPane.into();
        assert_eq!(
            duotone_icon,
            WidgetIcon::duotone_source(DuotonePreset::NavigationPane)
        );

        let rect = Rect::new(0.0, 0.0, 24.0, 24.0);
        let mut cmds = Vec::new();
        push_widget_icon_command(
            &color_icon,
            rect,
            20.0,
            Token::TEXT_PRIMARY,
            false,
            1,
            &mut cmds,
        );
        assert_eq!(cmds.len(), 1);

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        let mut transforms = vec![unbound_gpu::data::GpuTransform::IDENTITY];
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut cmds,
            &mut transforms,
            &mut prims,
            &mut payloads,
        );

        assert_eq!(prims.len(), 1);
        assert_eq!(prims[0].prim_type(), PrimType::Image);
        assert_eq!(prims[0].fill_token_or_uv, Token::NONE.index() as u32);
        assert_eq!(atlas.stats().rasterizations, 1);

        // 模拟 Light -> Dark 主题切换：FluentColorIcon 再次发射零重光栅化。
        atlas.begin_frame(2);
        let mut cmds2 = vec![IconDrawCommand::centered(
            IconSource::from(FluentColorIcon::Settings),
            rect,
            20.0,
            IconRenderOptions::new(Token::ICON_PRIMARY),
        )];
        prims.clear();
        payloads.clear();
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut cmds2,
            &mut transforms,
            &mut prims,
            &mut payloads,
        );
        assert_eq!(prims.len(), 1);
        assert_eq!(prims[0].prim_type(), PrimType::Image);
        assert_eq!(atlas.stats().rasterizations, 1);
        assert_eq!(atlas.stats().cache_hits, 1);
    }

    #[test]
    fn high_contrast_downgrades_fluent_color_and_external_multicolor_svg_to_r8_glyphs() {
        use unbound_gpu::data::PrimType;
        use unbound_icons::{FluentColorIcon, SvgIconSource};

        use crate::icon_renderer::IconEmitContext;

        let rect = Rect::new(0.0, 0.0, 20.0, 20.0);
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

        let multicolor_svg = IconSource::Svg(SvgIconSource::multicolor_static(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><circle cx="10" cy="10" r="8" fill="#ff5500"/></svg>"##,
        ));

        // 高对比度启用态：FluentColorIcon 与外部多色 SVG 均降级为 R8 PRIM_GLYPH + Token::TEXT_PRIMARY。
        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        {
            let mut ctx = IconEmitContext::new(&mut atlas, 1.0).with_high_contrast(true);
            ctx.emit_icon(
                &IconSource::fluent_color(FluentColorIcon::Folder),
                rect,
                IconRenderOptions::new(Token::ACCENT),
                &mut prims,
                &mut payloads,
            );
            ctx.emit_icon(
                &multicolor_svg,
                rect,
                IconRenderOptions::new(Token::ACCENT),
                &mut prims,
                &mut payloads,
            );
        }
        assert_eq!(prims.len(), 2);
        for prim in &prims {
            assert_eq!(prim.prim_type(), PrimType::Glyph);
            assert_eq!(prim.fill_token_or_uv, Token::TEXT_PRIMARY.index() as u32);
        }

        // 高对比度禁用态：自动衰减为 Token::TEXT_DISABLED。
        prims.clear();
        payloads.clear();
        {
            let mut ctx = IconEmitContext::new(&mut atlas, 1.0).with_high_contrast(true);
            ctx.emit_icon(
                &IconSource::fluent_color(FluentColorIcon::Folder),
                rect,
                IconRenderOptions::new(Token::ACCENT).with_disabled(true),
                &mut prims,
                &mut payloads,
            );
            ctx.emit_icon(
                &multicolor_svg,
                rect,
                IconRenderOptions::new(Token::ACCENT).with_disabled(true),
                &mut prims,
                &mut payloads,
            );
        }
        assert_eq!(prims.len(), 2);
        for prim in &prims {
            assert_eq!(prim.prim_type(), PrimType::Glyph);
            assert_eq!(prim.fill_token_or_uv, Token::TEXT_DISABLED.index() as u32);
        }
    }

    #[test]
    fn semantic_tokens_svg_emits_three_r8_layers_with_icon_semantic_tokens() {
        use unbound_gpu::data::PrimType;
        use unbound_icons::SvgIconSource;

        use crate::icon_renderer::IconEmitContext;

        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20">
            <g fill="currentColor"><rect x="2" y="2" width="16" height="4"/></g>
            <circle cx="10" cy="10" r="3" fill="var(--accent-color)"/>
            <rect x="4" y="15" width="12" height="3" fill="var(--secondary-color)"/>
        </svg>"#;
        let src = IconSource::Svg(SvgIconSource::semantic_static(
            svg,
            Token::ICON_PRIMARY,
            Token::ICON_ACCENT,
        ));
        let rect = Rect::new(0.0, 0.0, 20.0, 20.0);

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        IconEmitContext::new(&mut atlas, 1.0).emit_icon(
            &src,
            rect,
            IconRenderOptions::default().with_z(10),
            &mut prims,
            &mut payloads,
        );

        assert_eq!(prims.len(), 3);
        assert_eq!(prims[0].prim_type(), PrimType::Glyph);
        assert_eq!(prims[1].prim_type(), PrimType::Glyph);
        assert_eq!(prims[2].prim_type(), PrimType::Glyph);
        assert_eq!(
            prims[0].fill_token_or_uv,
            Token::ICON_PRIMARY.index() as u32
        );
        assert_eq!(prims[1].fill_token_or_uv, Token::ICON_ACCENT.index() as u32);
        assert_eq!(
            prims[2].fill_token_or_uv,
            Token::ICON_SECONDARY.index() as u32
        );
        assert_eq!(prims[0].depth_u16(), 10);
        assert_eq!(prims[1].depth_u16(), 11);
        assert_eq!(prims[2].depth_u16(), 12);

        // 禁用态三槽均衰减为 TEXT_DISABLED 且图集零重光栅化。
        atlas.begin_frame(2);
        prims.clear();
        payloads.clear();
        IconEmitContext::new(&mut atlas, 1.0).emit_icon(
            &src,
            rect,
            IconRenderOptions::default().with_disabled(true),
            &mut prims,
            &mut payloads,
        );
        assert_eq!(prims.len(), 3);
        for prim in &prims {
            assert_eq!(prim.fill_token_or_uv, Token::TEXT_DISABLED.index() as u32);
        }
        assert_eq!(atlas.stats().rasterizations, 3);
        assert_eq!(atlas.stats().cache_hits, 3);
    }

    #[test]
    fn direct_color_only_overrides_primary_foreground_glyph_and_protects_image_and_other_layers() {
        use unbound_gpu::data::{PrimFlags, PrimType};
        use unbound_icons::{
            FluentColorIcon, IconLayer, IconLayerColor, IconLayerSource, IconVariant,
            LayeredIconSource, SvgIconSource,
        };
        use unbound_math::color::Color;

        use crate::icon_renderer::{IconDrawCommand, IconEmitContext};

        let rect = Rect::new(0.0, 0.0, 24.0, 24.0);
        let direct = Color::rgb(1.0, 0.25, 0.0);
        let direct_flag = u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;

        let layered = IconSource::Layered(LayeredIconSource::new(vec![
            IconLayer::new(
                IconLayerSource::Fluent {
                    icon: FluentIcon::Home,
                    variant: IconVariant::Regular,
                },
                IconLayerColor::Foreground,
            ),
            IconLayer::new(
                IconLayerSource::Fluent {
                    icon: FluentIcon::Star,
                    variant: IconVariant::Filled,
                },
                IconLayerColor::Accent,
            ),
            IconLayer::new(
                IconLayerSource::Fluent {
                    icon: FluentIcon::Folder,
                    variant: IconVariant::Regular,
                },
                IconLayerColor::Secondary,
            ),
            IconLayer::new(
                IconLayerSource::Fluent {
                    icon: FluentIcon::Search,
                    variant: IconVariant::Regular,
                },
                IconLayerColor::AccentSoft,
            ),
            IconLayer::new(
                IconLayerSource::Fluent {
                    icon: FluentIcon::Settings,
                    variant: IconVariant::Regular,
                },
                IconLayerColor::Token(Token::WARNING),
            ),
            IconLayer::new(
                IconLayerSource::Svg(SvgIconSource::multicolor_static(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><rect x="2" y="2" width="16" height="16" fill="#00aaff"/></svg>"##,
                )),
                IconLayerColor::Foreground,
            ),
        ]));

        let mut cmds = vec![
            IconDrawCommand::centered(layered, rect, 20.0, IconRenderOptions::default())
                .with_direct_color(direct),
            IconDrawCommand::centered(
                IconSource::fluent_color(FluentColorIcon::Home),
                rect,
                20.0,
                IconRenderOptions::default(),
            )
            .with_direct_color(direct),
        ];

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        let mut transforms = vec![unbound_gpu::data::GpuTransform::IDENTITY];
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut cmds,
            &mut transforms,
            &mut prims,
            &mut payloads,
        );

        assert_eq!(prims.len(), 7);
        // Layer 0: Foreground Glyph -> 应用 direct_color。
        assert_eq!(prims[0].prim_type(), PrimType::Glyph);
        assert_ne!(prims[0].prim_type_and_flags & direct_flag, 0);

        // Layer 1..4: Accent / Secondary / AccentSoft / Token -> 保持原语义令牌，无 DIRECT_RGBA_FILL。
        assert_eq!(prims[1].prim_type_and_flags & direct_flag, 0);
        assert_eq!(prims[1].fill_token_or_uv, Token::ACCENT.index() as u32);
        assert_eq!(prims[2].prim_type_and_flags & direct_flag, 0);
        assert_eq!(
            prims[2].fill_token_or_uv,
            Token::ICON_SECONDARY.index() as u32
        );
        assert_eq!(prims[3].prim_type_and_flags & direct_flag, 0);
        assert_eq!(
            prims[3].fill_token_or_uv,
            Token::ICON_ACCENT_SOFT.index() as u32
        );
        assert_eq!(prims[4].prim_type_and_flags & direct_flag, 0);
        assert_eq!(prims[4].fill_token_or_uv, Token::WARNING.index() as u32);

        // Layer 5: Foreground 槽位内的多色 SVG（PrimType::Image）-> 严禁被 direct_color 覆写。
        assert_eq!(prims[5].prim_type(), PrimType::Image);
        assert_eq!(prims[5].prim_type_and_flags & direct_flag, 0);
        assert_eq!(prims[5].fill_token_or_uv, Token::NONE.index() as u32);

        // FluentColorIcon（PrimType::Image）-> 严禁被 direct_color 覆写。
        assert_eq!(prims[6].prim_type(), PrimType::Image);
        assert_eq!(prims[6].prim_type_and_flags & direct_flag, 0);
        assert_eq!(prims[6].fill_token_or_uv, Token::NONE.index() as u32);
    }

    #[test]
    fn layered_disabled_applies_winui_disabled_opacity_to_full_color_sublayers_with_constant_count()
    {
        use unbound_gpu::data::PrimType;
        use unbound_icons::{
            BitmapIconSource, IconImageData, IconLayer, IconLayerColor, IconLayerSource,
            IconVariant, LayeredIconSource, SvgIconSource,
        };

        use crate::WINUI_DISABLED_OPACITY;
        use crate::icon_renderer::IconEmitContext;

        let rgba_2x2 = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
        ];
        let layered = IconSource::Layered(LayeredIconSource::new(vec![
            IconLayer::new(
                IconLayerSource::Fluent {
                    icon: FluentIcon::Folder,
                    variant: IconVariant::Regular,
                },
                IconLayerColor::Foreground,
            ),
            IconLayer::new(
                IconLayerSource::Svg(SvgIconSource::multicolor_static(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><circle cx="10" cy="10" r="7" fill="#3399ff"/></svg>"##,
                )),
                IconLayerColor::Foreground,
            ),
            IconLayer::new(
                IconLayerSource::Bitmap(BitmapIconSource {
                    data: IconImageData::InlineRgba {
                        width: 2,
                        height: 2,
                        pixels: std::sync::Arc::from(rgba_2x2),
                    },
                    show_as_monochrome: false,
                }),
                IconLayerColor::Foreground,
            ),
        ]));

        let rect = Rect::new(0.0, 0.0, 20.0, 20.0);
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

        let mut enabled_prims = Vec::new();
        let mut enabled_payloads = Vec::new();
        IconEmitContext::new(&mut atlas, 1.0).emit_icon(
            &layered,
            rect,
            IconRenderOptions::default(),
            &mut enabled_prims,
            &mut enabled_payloads,
        );

        let mut disabled_prims = Vec::new();
        let mut disabled_payloads = Vec::new();
        IconEmitContext::new(&mut atlas, 1.0).emit_icon(
            &layered,
            rect,
            IconRenderOptions::default().with_disabled(true),
            &mut disabled_prims,
            &mut disabled_payloads,
        );

        // 启用态与禁用态图元数量严格恒定。
        assert_eq!(enabled_prims.len(), 3);
        assert_eq!(disabled_prims.len(), 3);

        // 单色子层走 Token::TEXT_DISABLED，不叠加额外透明度衰减。
        assert_eq!(disabled_prims[0].prim_type(), PrimType::Glyph);
        assert_eq!(
            disabled_prims[0].fill_token_or_uv,
            Token::TEXT_DISABLED.index() as u32
        );
        assert!((disabled_prims[0].opacity() - 1.0).abs() < 0.02);

        // 多色 SVG 与原彩位图子层均应用 WINUI_DISABLED_OPACITY。
        for idx in [1usize, 2usize] {
            assert_eq!(enabled_prims[idx].prim_type(), PrimType::Image);
            assert_eq!(disabled_prims[idx].prim_type(), PrimType::Image);
            assert!((enabled_prims[idx].opacity() - 1.0).abs() < 0.02);
            assert!(
                (disabled_prims[idx].opacity() - WINUI_DISABLED_OPACITY).abs() < 0.02,
                "layer {idx} disabled opacity should match WINUI_DISABLED_OPACITY, got {}",
                disabled_prims[idx].opacity()
            );
        }
    }

    #[test]
    fn icon_filter_mode_auto_switches_on_transform_and_respects_explicit_modes() {
        use unbound_gpu::data::ExternalTextureFilter;
        use unbound_icons::{FluentColorIcon, IconFilterMode};

        use crate::icon_renderer::{IconDrawCommand, IconEmitContext};

        let rect = Rect::new(0.0, 0.0, 24.0, 24.0);
        let mut cmds = vec![
            // Auto + transform_idx == 0 -> Nearest
            IconDrawCommand::centered(
                IconSource::fluent_color(FluentColorIcon::Settings),
                rect,
                20.0,
                IconRenderOptions::default().with_filter(IconFilterMode::Auto),
            ),
            // Auto + transform_idx != 0 -> Bilinear
            IconDrawCommand::centered(
                IconSource::fluent_color(FluentColorIcon::Settings),
                rect,
                20.0,
                IconRenderOptions::default().with_filter(IconFilterMode::Auto),
            )
            .with_transform(3),
            // Explicit Nearest + transform_idx != 0 -> Nearest
            IconDrawCommand::centered(
                IconSource::external_texture(7),
                rect,
                20.0,
                IconRenderOptions::default().with_filter(IconFilterMode::Nearest),
            )
            .with_transform(4),
            // Explicit Bilinear + transform_idx == 0 -> Bilinear
            IconDrawCommand::centered(
                IconSource::external_texture(8),
                rect,
                20.0,
                IconRenderOptions::default().with_filter(IconFilterMode::Bilinear),
            ),
        ];

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        let mut transforms = vec![unbound_gpu::data::GpuTransform::IDENTITY];
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut cmds,
            &mut transforms,
            &mut prims,
            &mut payloads,
        );

        assert_eq!(prims.len(), 4);
        assert_eq!(payloads.len(), 4);
        assert_eq!(payloads[0].image_filter(), ExternalTextureFilter::Nearest);
        assert_eq!(payloads[1].image_filter(), ExternalTextureFilter::Bilinear);
        assert_eq!(payloads[2].image_filter(), ExternalTextureFilter::Nearest);
        assert_eq!(payloads[3].image_filter(), ExternalTextureFilter::Bilinear);
    }

    #[test]
    fn system_file_path_icons_dedup_500_identical_bitmaps_and_recycle_on_release() {
        use std::path::PathBuf;

        use unbound_gpu::data::PrimType;
        use unbound_icons::{SystemIconKind, SystemIconSource};

        use crate::icon_renderer::IconEmitContext;

        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        let shared_pixel = [0x18u8, 0x64, 0xD2, 0xFF];
        let extractor = |kind: &SystemIconKind, phys: u32| -> Option<Vec<u8>> {
            match kind {
                SystemIconKind::FilePath(_) => {
                    let count = (phys as usize) * (phys as usize);
                    let mut rgba = Vec::with_capacity(count * 4);
                    for _ in 0..count {
                        rgba.extend_from_slice(&shared_pixel);
                    }
                    Some(rgba)
                }
                _ => None,
            }
        };

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut prims = Vec::new();
        let mut payloads = Vec::new();

        {
            let mut ctx = IconEmitContext::new(&mut atlas, 1.0).with_system_extractor(&extractor);
            for idx in 0..500usize {
                let path = PathBuf::from(format!("/packages/installer_{idx:04}.msi"));
                let src = IconSource::System(SystemIconSource::file_path(path));
                ctx.emit_icon(
                    &src,
                    rect,
                    IconRenderOptions::default(),
                    &mut prims,
                    &mut payloads,
                );
            }

            let stats = ctx.atlas_stats();
            assert_eq!(stats.rgba8_entries, 500);
            assert_eq!(stats.rgba8_physical_slots, 1);
            assert_eq!(stats.physical_slots(), 1);
            assert_eq!(stats.gpu_uploads, 1);
            assert_eq!(stats.dedup_hits, 499);
            assert_eq!(stats.page_resets, 0);
            assert!(
                stats.dedup_ratio() >= 0.99,
                "system icon dedup ratio must be >= 0.99, got {}",
                stats.dedup_ratio()
            );
        }

        assert_eq!(prims.len(), 500);
        assert_eq!(atlas.take_pending_uploads().len(), 1);
        let first_layer = prims[0].border_token_or_tex;
        let first_p0 = payloads[prims[0].extra_payload_idx as usize].p0;
        let first_p1 = payloads[prims[0].extra_payload_idx as usize].p1;
        for prim in &prims {
            assert_eq!(prim.prim_type(), PrimType::Image);
            assert_eq!(prim.border_token_or_tex, first_layer);
            let pl = payloads[prim.extra_payload_idx as usize];
            assert_eq!(pl.p0, first_p0);
            assert_eq!(pl.p1, first_p1);
        }

        // 释放全部 500 个 FilePath 请求引用后，物理槽归零并可被新像素图标原地复用。
        {
            let mut ctx = IconEmitContext::new(&mut atlas, 1.0);
            for idx in 0..500usize {
                let kind = SystemIconKind::FilePath(PathBuf::from(format!(
                    "/packages/installer_{idx:04}.msi"
                )));
                assert!(ctx.release_system_icon(&kind, rect, None));
            }
            let stats = ctx.atlas_stats();
            assert_eq!(stats.rgba8_entries, 0);
            assert_eq!(stats.rgba8_physical_slots, 0);
        }

        let new_pixel = [0xF0u8, 0x44, 0x22, 0xFF];
        let new_extractor = |_kind: &SystemIconKind, phys: u32| -> Option<Vec<u8>> {
            let count = (phys as usize) * (phys as usize);
            let mut rgba = Vec::with_capacity(count * 4);
            for _ in 0..count {
                rgba.extend_from_slice(&new_pixel);
            }
            Some(rgba)
        };
        let mut reused_prims = Vec::new();
        let mut reused_payloads = Vec::new();
        {
            let mut ctx =
                IconEmitContext::new(&mut atlas, 1.0).with_system_extractor(&new_extractor);
            let src = IconSource::System(SystemIconSource::file_path(PathBuf::from(
                "/packages/fresh_app.exe",
            )));
            ctx.emit_icon(
                &src,
                rect,
                IconRenderOptions::default(),
                &mut reused_prims,
                &mut reused_payloads,
            );
            let stats = ctx.atlas_stats();
            assert_eq!(stats.rgba8_physical_slots, 1);
            assert_eq!(stats.page_resets, 0);
        }
        assert_eq!(reused_prims.len(), 1);
        assert_eq!(reused_prims[0].border_token_or_tex, first_layer);
        let reused_pl = reused_payloads[reused_prims[0].extra_payload_idx as usize];
        assert_eq!(reused_pl.p0, first_p0);
        assert_eq!(reused_pl.p1, first_p1);
    }

    #[test]
    fn quad_bezier_stroke_emits_transparent_placeholder_at_zero_opacity() {
        use crate::primitive::quad_bezier_stroke;

        let mut prims_vis = Vec::new();
        let mut payloads_vis = Vec::new();
        quad_bezier_stroke(
            [2.0, 10.0],
            [10.0, 2.0],
            [18.0, 10.0],
            1.6,
            Token::ICON_PRIMARY,
            1.0,
            4,
            &mut prims_vis,
            &mut payloads_vis,
        );

        let mut prims_zero = Vec::new();
        let mut payloads_zero = Vec::new();
        quad_bezier_stroke(
            [2.0, 10.0],
            [10.0, 2.0],
            [18.0, 10.0],
            1.6,
            Token::ICON_PRIMARY,
            0.0,
            4,
            &mut prims_zero,
            &mut payloads_zero,
        );

        assert_eq!(prims_vis.len(), 1);
        assert_eq!(payloads_vis.len(), 1);
        assert_eq!(prims_zero.len(), prims_vis.len());
        assert_eq!(payloads_zero.len(), payloads_vis.len());
        assert!((prims_zero[0].opacity() - 0.0).abs() < 1e-4);
    }

    #[test]
    fn tier_c_all_presets_maintain_strict_stable_shape_across_24_states_and_opacity_matrix() {
        use unbound_anim::{IconMotionSlot, IconMotionTier, SemanticIconMotion};
        use unbound_gpu::data::GpuTransform;

        use crate::icon_renderer::{IconDrawCommand, IconEmitContext, IconMotionBinding};

        let presets = [
            AnimatedIconPreset::RefreshSpin,
            AnimatedIconPreset::SyncSpin,
            AnimatedIconPreset::Spinner,
            AnimatedIconPreset::ChevronRotate {
                from_deg: 0.0,
                to_deg: 180.0,
            },
            AnimatedIconPreset::CheckmarkDraw,
            AnimatedIconPreset::Pulse,
            AnimatedIconPreset::MenuToBack,
            AnimatedIconPreset::MenuToClose,
            AnimatedIconPreset::EyeBlink {
                slash_progress: 0.0,
            },
            AnimatedIconPreset::EyeBlink {
                slash_progress: 0.5,
            },
            AnimatedIconPreset::EyeBlink {
                slash_progress: 1.0,
            },
            AnimatedIconPreset::StarPop,
            AnimatedIconPreset::HeartBeat,
        ];
        let progresses = [0.0_f32, 0.005, 0.25, 0.4, 0.5, 0.85, 0.99, 1.0];
        let rect = Rect::new(8.0, 8.0, 20.0, 20.0);
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

        for preset in presets {
            let mut baseline: Option<(usize, usize)> = None;
            // 24 交互态（8 指针/焦点组合 × 3 选中/禁用变体）× progress × reduced_motion × opacity
            for state_idx in 0..24u8 {
                let disabled = (state_idx % 3) == 2;
                let color = if (state_idx % 2) == 0 {
                    Token::ICON_PRIMARY
                } else {
                    Token::ACCENT
                };
                for &progress in &progresses {
                    for reduced_motion in [false, true] {
                        for opacity in [0.0_f32, 1.0_f32] {
                            let opts = IconRenderOptions::new(color)
                                .with_disabled(disabled)
                                .with_reduced_motion(reduced_motion)
                                .with_opacity(opacity);
                            let mut cmds = vec![IconDrawCommand::centered(
                                IconSource::animated(preset, progress),
                                rect,
                                20.0,
                                opts,
                            )];
                            let mut transforms = vec![GpuTransform::IDENTITY];
                            let mut prims = Vec::new();
                            let mut payloads = Vec::new();
                            IconEmitContext::new(&mut atlas, 1.5).resolve_commands(
                                &mut cmds,
                                &mut transforms,
                                &mut prims,
                                &mut payloads,
                            );
                            let shape = (prims.len(), payloads.len());
                            if let Some(expected) = baseline {
                                assert_eq!(
                                    shape, expected,
                                    "Stable Shape violation for {preset:?} (state={state_idx}, p={progress}, rm={reduced_motion}, op={opacity})"
                                );
                            } else {
                                assert!(shape.0 > 0, "preset {preset:?} must emit primitives");
                                baseline = Some(shape);
                            }
                            assert_eq!(
                                transforms.len(),
                                1,
                                "Tier C preset {preset:?} must not push extra GpuTransform"
                            );
                        }
                    }
                }
            }

            if matches!(preset, AnimatedIconPreset::EyeBlink { .. }) {
                assert_eq!(baseline, Some((4, 3)));
            } else if matches!(preset, AnimatedIconPreset::CheckmarkDraw) {
                assert_eq!(baseline, Some((2, 2)));
            } else if matches!(preset, AnimatedIconPreset::MenuToClose) {
                assert_eq!(baseline, Some((3, 3)));
            }
        }

        // 同时验证带 `motion_slot` 的非 Animated 槽位在 `opacity == 0.0` 下也发射透明占位。
        let binding = IconMotionBinding::new(
            0,
            IconMotionSlot::new(IconMotionTier::M2),
            SemanticIconMotion::ButtonLift.default_spec(),
        );
        let mut vis_cmds = vec![
            IconDrawCommand::centered(
                IconSource::fluent(FluentIcon::Save),
                rect,
                16.0,
                IconRenderOptions::default().with_opacity(1.0),
            )
            .with_motion_slot(binding),
        ];
        let mut zero_cmds = vec![
            IconDrawCommand::centered(
                IconSource::fluent(FluentIcon::Save),
                rect,
                16.0,
                IconRenderOptions::default().with_opacity(0.0),
            )
            .with_motion_slot(binding),
        ];
        let mut transforms = vec![GpuTransform::IDENTITY];
        let (mut vis_p, mut vis_pl) = (Vec::new(), Vec::new());
        let (mut zero_p, mut zero_pl) = (Vec::new(), Vec::new());
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut vis_cmds,
            &mut transforms,
            &mut vis_p,
            &mut vis_pl,
        );
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut zero_cmds,
            &mut transforms,
            &mut zero_p,
            &mut zero_pl,
        );
        assert_eq!((zero_p.len(), zero_pl.len()), (vis_p.len(), vis_pl.len()));
        assert!((zero_p[0].opacity() - 0.0).abs() < 1e-4);
    }

    #[test]
    fn tier_a_motion_sets_animated_bit_bilinear_and_resets_to_nearest_aligned_on_convergence() {
        use unbound_gpu::data::{ExternalTextureFilter, GpuTransform, TRANSFORM_ANIMATED_BIT};
        use unbound_icons::{FluentColorIcon, IconFilterMode};
        use unbound_math::{Affine2, Vec2};

        use crate::icon_renderer::{IconDrawCommand, IconEmitContext};

        let rect = Rect::new(10.3, 20.7, 24.0, 24.0);
        let mut atlas = IconAtlas::new();

        for &dpi in &[1.0_f32, 1.25, 1.5, 2.0] {
            atlas.begin_frame(1);
            // 1. 运动期：携带 `TRANSFORM_ANIMATED_BIT` -> Auto 切为 Bilinear。
            let mut motion_transforms = vec![
                GpuTransform::IDENTITY,
                GpuTransform::from_affine(Affine2::around(
                    Vec2::new(22.3, 32.7),
                    Vec2::splat(1.05),
                    0.08,
                    Vec2::new(0.0, -1.5),
                )),
            ];
            let mut motion_cmds = vec![
                IconDrawCommand::centered(
                    IconSource::fluent_color(FluentColorIcon::Settings),
                    rect,
                    20.0,
                    IconRenderOptions::default().with_filter(IconFilterMode::Auto),
                )
                .with_transform(1 | TRANSFORM_ANIMATED_BIT),
            ];
            let (mut motion_prims, mut motion_payloads) = (Vec::new(), Vec::new());
            IconEmitContext::new(&mut atlas, dpi).resolve_commands(
                &mut motion_cmds,
                &mut motion_transforms,
                &mut motion_prims,
                &mut motion_payloads,
            );
            assert_eq!(motion_prims.len(), 1);
            assert_ne!(motion_prims[0].transform_idx & TRANSFORM_ANIMATED_BIT, 0);
            assert_eq!(
                motion_payloads[0].image_filter(),
                ExternalTextureFilter::Bilinear
            );
            let rasters_after_warmup = atlas.stats().rasterizations;

            // 2. 收敛末帧：复位 `transform_idx == 0` -> Auto 恢复 Nearest 且 1:1 物理像素对齐误差 < 1e-4。
            atlas.begin_frame(2);
            let mut rest_transforms = vec![GpuTransform::IDENTITY];
            let mut rest_cmds = vec![IconDrawCommand::centered(
                IconSource::fluent_color(FluentColorIcon::Settings),
                rect,
                20.0,
                IconRenderOptions::default().with_filter(IconFilterMode::Auto),
            )];
            let (mut rest_prims, mut rest_payloads) = (Vec::new(), Vec::new());
            IconEmitContext::new(&mut atlas, dpi).resolve_commands(
                &mut rest_cmds,
                &mut rest_transforms,
                &mut rest_prims,
                &mut rest_payloads,
            );
            assert_eq!(rest_prims.len(), 1);
            assert_eq!(rest_prims[0].transform_idx, 0);
            assert_eq!(
                rest_payloads[0].image_filter(),
                ExternalTextureFilter::Nearest
            );
            assert_eq!(
                atlas.stats().rasterizations,
                rasters_after_warmup,
                "Tier A convergence must trigger 0 extra rasterizations at dpi={dpi}"
            );

            let px_x = rest_prims[0].local_pos[0] * dpi;
            let px_y = rest_prims[0].local_pos[1] * dpi;
            let px_w = rest_prims[0].size[0] * dpi;
            let px_h = rest_prims[0].size[1] * dpi;
            assert!((px_x - px_x.round()).abs() < 1e-4);
            assert!((px_y - px_y.round()).abs() < 1e-4);
            assert!((px_w - px_w.round()).abs() < 1e-4);
            assert!((px_h - px_h.round()).abs() < 1e-4);
        }
    }

    #[test]
    fn tier_b_layered_rigid_motion_zero_reraster_single_cache_key_and_zero_extra_transform_on_reset()
     {
        use unbound_gpu::data::{GpuTransform, TRANSFORM_ANIMATED_BIT};
        use unbound_icons::{
            IconLayer, IconLayerColor, IconLayerSource, IconLayerTransform, LayeredIconSource,
            PathIconSource,
        };
        use unbound_math::Vec2;

        use crate::icon_renderer::{IconDrawCommand, IconEmitContext};

        let left_arrow = PathIconSource::new(
            "M6.5 4V16M4 13.5L6.5 16L9 13.5",
            Rect::new(0.0, 0.0, 20.0, 20.0),
        )
        .with_stroke(1.5);
        let right_arrow = PathIconSource::new(
            "M13.5 16V4M11 6.5L13.5 4L16 6.5",
            Rect::new(0.0, 0.0, 20.0, 20.0),
        )
        .with_stroke(1.5);

        let rect = Rect::new(40.0, 24.0, 16.0, 16.0);
        let mut atlas = IconAtlas::new();

        // 预热帧（静止态）：2 个子部件各光栅化 1 次，0 额外 GpuTransform。
        atlas.begin_frame(1);
        let mut warmup_cmds = vec![IconDrawCommand::centered(
            IconSource::Layered(LayeredIconSource::new(vec![
                IconLayer::new(
                    IconLayerSource::Path(left_arrow.clone()),
                    IconLayerColor::Foreground,
                ),
                IconLayer::new(
                    IconLayerSource::Path(right_arrow.clone()),
                    IconLayerColor::Secondary,
                ),
            ])),
            rect,
            16.0,
            IconRenderOptions::default(),
        )];
        let mut warmup_transforms = vec![GpuTransform::IDENTITY];
        let (mut prims, mut payloads) = (Vec::new(), Vec::new());
        IconEmitContext::new(&mut atlas, 1.5).resolve_commands(
            &mut warmup_cmds,
            &mut warmup_transforms,
            &mut prims,
            &mut payloads,
        );
        assert_eq!(prims.len(), 2);
        assert_eq!(warmup_transforms.len(), 1);
        assert_eq!(prims[0].transform_idx, 0);
        assert_eq!(prims[1].transform_idx, 0);
        let warmup_stats = atlas.stats();
        assert_eq!(warmup_stats.rasterizations, 2);
        assert_eq!(warmup_stats.r8_entries, 2);

        // 60 帧独立反相刚体错动：0 次重光栅化，始终仅占 2 个 IconCacheKey，两子层各写独立 ANIMATED 变换。
        for frame in 1..=60u64 {
            atlas.begin_frame(frame + 1);
            let t = (frame as f32 / 60.0) * std::f32::consts::PI;
            let dy = 0.1125 * t.sin();
            let mut cmds = vec![IconDrawCommand::centered(
                IconSource::Layered(LayeredIconSource::new(vec![
                    IconLayer::new(
                        IconLayerSource::Path(left_arrow.clone()),
                        IconLayerColor::Foreground,
                    )
                    .with_transform(IconLayerTransform::translation(Vec2::new(0.0, dy))),
                    IconLayer::new(
                        IconLayerSource::Path(right_arrow.clone()),
                        IconLayerColor::Secondary,
                    )
                    .with_transform(IconLayerTransform::translation(Vec2::new(0.0, -dy))),
                ])),
                rect,
                16.0,
                IconRenderOptions::default(),
            )];
            let mut transforms = vec![GpuTransform::IDENTITY];
            prims.clear();
            payloads.clear();
            IconEmitContext::new(&mut atlas, 1.5).resolve_commands(
                &mut cmds,
                &mut transforms,
                &mut prims,
                &mut payloads,
            );
            assert_eq!(prims.len(), 2);
            if frame < 60 {
                assert_eq!(transforms.len(), 3);
                assert_ne!(prims[0].transform_idx & TRANSFORM_ANIMATED_BIT, 0);
                assert_ne!(prims[1].transform_idx & TRANSFORM_ANIMATED_BIT, 0);
                assert_ne!(prims[0].transform_idx, prims[1].transform_idx);
            } else {
                // 第 60 帧 sin(pi) 归零（is_identity() == true）：0 额外 GpuTransform 且复位 0。
                assert_eq!(transforms.len(), 1);
                assert_eq!(prims[0].transform_idx, 0);
                assert_eq!(prims[1].transform_idx, 0);
            }
        }

        let final_stats = atlas.stats();
        assert_eq!(
            final_stats.rasterizations - warmup_stats.rasterizations,
            0,
            "60 frames of Tier B rigid motion must trigger 0 IconAtlas re-rasterizations"
        );
        assert_eq!(
            final_stats.r8_entries, 2,
            "each Tier B sub-part must occupy strictly 1 IconCacheKey"
        );
    }

    #[test]
    fn custom_rig_and_duotone_preserve_sub_rect_zero_reraster_and_apply_opacity_mul() {
        use crate::{IconDrawCommand, IconEmitContext};
        use unbound_gpu::data::{GpuTransform, TRANSFORM_ANIMATED_BIT};
        use unbound_icons::{
            CustomIconRig, CustomIconRigLayer, DuotonePreset, IconLayerColor, PathIconSource,
            RIG_VIEW_BOX_20, RigKeyframe, RigLayerMotion,
        };
        use unbound_math::Vec2;

        let mut atlas = IconAtlas::new();
        let rect = Rect::new(10.0, 10.0, 24.0, 24.0);

        // 1. IconSource::Duotone 在静止态直接渲染为双色 Glyph 且 transform_idx == 0。
        atlas.begin_frame(1);
        let mut d_cmds = vec![IconDrawCommand::centered(
            IconSource::duotone(DuotonePreset::Delete),
            rect,
            16.0,
            IconRenderOptions::default(),
        )];
        let mut transforms = vec![GpuTransform::IDENTITY];
        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut d_cmds,
            &mut transforms,
            &mut prims,
            &mut payloads,
        );
        assert_eq!(prims.len(), 2);
        assert_eq!(transforms.len(), 1);
        assert!(prims.iter().all(|p| p.transform_idx == 0));

        // 2. IconSource::Rig 在静止态与运动态下 sub_rect 零变更、0 次重光栅化，且 opacity_mul 透传到图元透明度。
        let bar = PathIconSource::new("M4 10H16", RIG_VIEW_BOX_20).with_stroke(1.5);
        let dot = PathIconSource::new("M10 4V16", RIG_VIEW_BOX_20).with_stroke(1.5);
        let rig = CustomIconRig::builder()
            .with_layer(
                CustomIconRigLayer::from_path(bar)
                    .with_color(IconLayerColor::Foreground)
                    .with_motion(
                        RigLayerMotion::new().with_keyframe(
                            RigKeyframe::at(0.5)
                                .with_translate(Vec2::new(0.0, -0.08))
                                .with_opacity_mul(0.5),
                        ),
                    ),
            )
            .with_layer(CustomIconRigLayer::from_path(dot).with_color(IconLayerColor::Accent));

        atlas.begin_frame(2);
        let mut r_cmds = vec![IconDrawCommand::centered(
            IconSource::rig(rig.clone()),
            rect,
            16.0,
            IconRenderOptions::default(),
        )];
        let mut transforms = vec![GpuTransform::IDENTITY];
        prims.clear();
        payloads.clear();
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut r_cmds,
            &mut transforms,
            &mut prims,
            &mut payloads,
        );
        assert_eq!(prims.len(), 2);
        assert_eq!(transforms.len(), 1);
        assert!(prims.iter().all(|p| p.transform_idx == 0));
        let rest_rects: Vec<([f32; 2], [f32; 2])> =
            prims.iter().map(|p| (p.local_pos, p.size)).collect();
        let rest_opacity = prims[0].opacity();
        let rasters_after_rest = atlas.stats().rasterizations;

        // 运动中段（p=0.5）：opacity_mul=0.5 生效，sub_rect 保持完全一致，0 次新增光栅化。
        atlas.begin_frame(3);
        let mut mid_cmds = vec![IconDrawCommand::centered(
            IconSource::Layered(rig.evaluate(0.5)),
            rect,
            16.0,
            IconRenderOptions::default(),
        )];
        let mut mid_transforms = vec![GpuTransform::IDENTITY];
        let mut mid_prims = Vec::new();
        let mut mid_payloads = Vec::new();
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut mid_cmds,
            &mut mid_transforms,
            &mut mid_prims,
            &mut mid_payloads,
        );
        assert_eq!(mid_prims.len(), 2);
        let mid_rects: Vec<([f32; 2], [f32; 2])> =
            mid_prims.iter().map(|p| (p.local_pos, p.size)).collect();
        assert_eq!(
            mid_rects, rest_rects,
            "CustomIconRig motion must never mutate sub_rect"
        );
        assert!(
            (mid_prims[0].opacity() - rest_opacity * 0.5).abs() < 0.02,
            "opacity_mul=0.5 must scale GPU primitive alpha, got {} vs {}",
            mid_prims[0].opacity(),
            rest_opacity
        );
        assert_ne!(mid_prims[0].transform_idx & TRANSFORM_ANIMATED_BIT, 0);
        assert_eq!(mid_prims[1].transform_idx, 0);
        assert_eq!(
            atlas.stats().rasterizations,
            rasters_after_rest,
            "CustomIconRig motion must cause 0 IconAtlas re-rasterizations"
        );

        // 运动终点（p=1.0）：归零 transform_idx == 0 且恢复静止不透明度。
        atlas.begin_frame(4);
        let mut end_cmds = vec![IconDrawCommand::centered(
            IconSource::Layered(rig.evaluate(1.0)),
            rect,
            16.0,
            IconRenderOptions::default(),
        )];
        let mut end_transforms = vec![GpuTransform::IDENTITY];
        let mut end_prims = Vec::new();
        let mut end_payloads = Vec::new();
        IconEmitContext::new(&mut atlas, 1.0).resolve_commands(
            &mut end_cmds,
            &mut end_transforms,
            &mut end_prims,
            &mut end_payloads,
        );
        assert_eq!(end_prims.len(), 2);
        assert_eq!(end_transforms.len(), 1);
        assert!(end_prims.iter().all(|p| p.transform_idx == 0));
        assert!((end_prims[0].opacity() - rest_opacity).abs() < 0.02);
    }
}
