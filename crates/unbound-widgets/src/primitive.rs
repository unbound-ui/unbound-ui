//! 控件输出器共用的图元构建辅助函数。
//!
//! 每个控件都绘制相同的四类元素——表面、边框、字形串与可选的焦点环——
//! 因此将构建逻辑集中于此。各输出器只需决定*画什么*和*画在哪里*；
//! 本模块决定*如何*打包图元实例。
//!

use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement,
    pack_rgba8,
};
use unbound_math::{Rect, Vec2, f16};
use unbound_text::{GlyphQuad, SpanColor};
use unbound_theme::{CornerContext, OutlineMetrics, ThemeState, Token};
use unbound_vector::cubic_to_quads;

/// 构建图元实例。
#[allow(clippy::too_many_arguments)]
pub fn instance(
    rect: Rect,
    radii: [f32; 4],
    fill: Token,
    border: Token,
    border_width: f32,
    shadow: f32,
    kind: PrimType,
    sub: SubElement,
    z: u16,
) -> GpuPrimitiveInstance {
    // 当边框令牌为 `Token::NONE` 时，必须将 `border_width` 归零：
    // 片元着色器在 `v_border_pad.x > 0.0` 时会将外环区域的填充 alpha 乘以 `inner_a`，
    // 若此时 `border == Token::NONE`（alpha = 0），外边缘会被镂空出透明暗圈。
    let effective_border_width = if kind == PrimType::RoundedRect && border == Token::NONE {
        0.0
    } else {
        border_width
    };
    GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [rect.origin.x, rect.origin.y],
        size: [rect.size.x, rect.size.y],
        corner_radii: f16::pack_radii(radii),
        border_width: f16::f32_to_f16(effective_border_width),
        shadow_blur: f16::f32_to_f16(shadow),
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(fill.raw()),
        border_token_or_tex: u32::from(border.raw()),
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(kind, BlendMode::Normal, sub as u16),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
        extra_payload_idx: 0,
    }
}

/// 填充圆角矩形。
pub fn surface(rect: Rect, radius: f32, fill: Token, z: u16) -> GpuPrimitiveInstance {
    surface_radii(rect, [radius; 4], fill, z)
}

/// 填充四角独立圆角矩形（`[TL, TR, BR, BL]`）。
pub fn surface_radii(rect: Rect, radii: [f32; 4], fill: Token, z: u16) -> GpuPrimitiveInstance {
    instance(
        rect,
        radii,
        fill,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    )
}

/// 使用 [`SpanColor`] 填充圆角矩形（支持主题 LUT 令牌或 `PrimFlags::DIRECT_RGBA_FILL` 直接 sRGB RGBA8）。
pub fn surface_colored(rect: Rect, radius: f32, fill: SpanColor, z: u16) -> GpuPrimitiveInstance {
    match fill {
        SpanColor::Token(token) => surface(rect, radius, token, z),
        SpanColor::Rgba(rgba) => {
            let mut prim = surface(rect, radius, Token::NONE, z);
            prim.fill_token_or_uv = pack_rgba8(rgba);
            prim.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
            prim
        }
    }
}

/// 外凹圆角图元（`PrimType::ConcaveCorner`）。
///
/// 实例矩形尺寸为 `radius × radius`，`circle_center` 为局部圆心坐标
/// （左下外凹角 `[0.0, 0.0]`、右下外凹角 `[radius, 0.0]`），用于壳层标签页向外平滑圆角。
pub fn concave_corner(
    rect: Rect,
    circle_center: [f32; 2],
    radius: f32,
    fill: Token,
    z: u16,
) -> GpuPrimitiveInstance {
    instance(
        rect,
        [circle_center[0], circle_center[1], radius, 0.0],
        fill,
        Token::NONE,
        0.0,
        0.0,
        PrimType::ConcaveCorner,
        SubElement::Background,
        z,
    )
}

/// 带显式不透明度的外凹圆角图元（用于保持跨状态图元数恒定，非激活态可置 `0.0`）。
pub fn concave_corner_with_opacity(
    rect: Rect,
    circle_center: [f32; 2],
    radius: f32,
    fill: Token,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    let mut prim = concave_corner(rect, circle_center, radius, fill, z);
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    prim
}

/// 带显式不透明度与超椭圆指数的外凹圆角图元。
pub fn concave_corner_with_curve(
    rect: Rect,
    circle_center: [f32; 2],
    radius: f32,
    fill: Token,
    opacity: f32,
    corner_n: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    concave_corner_with_opacity(rect, circle_center, radius, fill, opacity, z)
        .with_corner_n(corner_n)
}

/// 标记为 [`PrimFlags::CORNER_EXEMPT`] 的填充圆角矩形（用于圆形/胶囊原语，豁免全局圆角缩放与超椭圆曲率）。
pub fn surface_exempt(rect: Rect, radius: f32, fill: Token, z: u16) -> GpuPrimitiveInstance {
    surface(rect, radius, fill, z).with_corner_exempt()
}

/// 标记为 [`PrimFlags::CORNER_EXEMPT`] 的带边框圆角矩形（用于圆形/胶囊原语，豁免全局圆角缩放与超椭圆曲率）。
pub fn outlined_exempt(
    rect: Rect,
    radius: f32,
    fill: Token,
    border: Token,
    border_width: f32,
    shadow: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outlined(rect, radius, fill, border, border_width, shadow, z).with_corner_exempt()
}

/// 实心正圆/胶囊填充原语（自动标记 [`PrimFlags::CORNER_EXEMPT`]，在直角模式下仍保持圆润）。
pub fn circle(rect: Rect, fill: Token, z: u16) -> GpuPrimitiveInstance {
    surface_exempt(rect, rect.size.x.min(rect.size.y) * 0.5, fill, z)
}

/// 带细边框的圆角矩形。
pub fn outlined(
    rect: Rect,
    radius: f32,
    fill: Token,
    border: Token,
    border_width: f32,
    shadow: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outlined_radii(rect, [radius; 4], fill, border, border_width, shadow, z)
}

/// 带细边框的四角独立圆角矩形（`[TL, TR, BR, BL]`）。
pub fn outlined_radii(
    rect: Rect,
    radii: [f32; 4],
    fill: Token,
    border: Token,
    border_width: f32,
    shadow: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    instance(
        rect,
        radii,
        fill,
        border,
        border_width,
        shadow,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    )
}

/// 外扩选框宽度相对全局主外框宽度的语义角色（ADR-0124）。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum OutlineWidthRole {
    /// 主选中外框（`1.0x`，读取 [`OutlineMetrics::selection_outline_width`]）。
    #[default]
    Primary,
    /// 轻焦点/次级高亮派生外框（`0.75x`，读取 [`OutlineMetrics::light_focus_outline_width`]）。
    LightFocus,
    /// 按主外框宽度的自定义非负比例缩放（例如分段槽位 `0.5x`）。
    Scaled(f32),
}

impl OutlineWidthRole {
    /// 按当前 [`OutlineMetrics`] 解析该角色对应的逻辑描边宽度（像素）。
    #[must_use]
    pub fn resolve_width(self, metrics: OutlineMetrics) -> f32 {
        match self {
            Self::Primary => metrics.selection_outline_width.max(0.0),
            Self::LightFocus => metrics.light_focus_outline_width.max(0.0),
            Self::Scaled(ratio) => {
                if ratio.is_finite() {
                    (metrics.selection_outline_width * ratio.max(0.0)).max(0.0)
                } else {
                    metrics.selection_outline_width.max(0.0)
                }
            }
        }
    }
}

/// 声明式外扩选框规格，绑定到 `WidgetOutput::primitives[prim_index]`（ADR-0124）。
///
/// 控件发射默认度量下的 `outset_outline` 图元以维持直调兼容与图元数恒定，
/// 同时登记本规格；[`crate::SceneCollector`] 在收集与局部增量更新阶段结合当前帧
/// [`OutlineMetrics`] 与 [`CornerContext`] 重写该槽位的几何矩形、描边宽度、同心圆角与超椭圆曲率 `n`。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct OutsetOutlineSpec {
    /// 对应图元在 `WidgetOutput::primitives` 中的索引。
    pub prim_index: usize,
    /// 未外扩的内层控件逻辑矩形。
    pub inner_rect: Rect,
    /// 未缩放的内层四角圆角半径 `[top_left, top_right, bottom_right, bottom_left]`。
    pub inner_radii: [f32; 4],
    /// 外框宽度语义角色。
    pub role: OutlineWidthRole,
    /// 在全局 [`OutlineMetrics::outset_gap`] 之上额外叠加的局部贴合间距（默认 `0.0`）。
    pub extra_offset: f32,
    /// 可选的已结算内层基准图元索引；若设置，收集期直接读取该图元已通过
    /// `concentric_prim_fallbacks` 单点结算的四角圆角作为外扩基准，避免二次缩放。
    pub inner_prim_index: Option<usize>,
}

impl OutsetOutlineSpec {
    /// 创建均匀圆角的声明式外扩选框规格。
    #[must_use]
    pub const fn uniform(
        prim_index: usize,
        inner_rect: Rect,
        inner_radius: f32,
        role: OutlineWidthRole,
    ) -> Self {
        Self {
            prim_index,
            inner_rect,
            inner_radii: [inner_radius; 4],
            role,
            extra_offset: 0.0,
            inner_prim_index: None,
        }
    }

    /// 创建四角独立圆角的声明式外扩选框规格。
    #[must_use]
    pub const fn with_radii(
        prim_index: usize,
        inner_rect: Rect,
        inner_radii: [f32; 4],
        role: OutlineWidthRole,
    ) -> Self {
        Self {
            prim_index,
            inner_rect,
            inner_radii,
            role,
            extra_offset: 0.0,
            inner_prim_index: None,
        }
    }

    /// 附加额外的局部外扩间距（叠加在全局 [`OutlineMetrics::outset_gap`] 之上）。
    #[must_use]
    pub const fn with_extra_offset(mut self, extra_offset: f32) -> Self {
        self.extra_offset = extra_offset;
        self
    }

    /// 绑定已通过同心圆角单点结算的内层基准图元索引，使外扩描边与内层底板严格同心。
    #[must_use]
    pub const fn with_inner_prim_index(mut self, inner_prim_index: usize) -> Self {
        self.inner_prim_index = Some(inner_prim_index);
        self
    }
}

/// 统一同心圆角推导函数（ADR-0124）。
///
/// 给定已解析的内层圆角半径 `inner_radius`、外扩距离 `outset_distance` 与当前 [`CornerContext`]：
/// - 当 `inner_radius <= 0.0`、非有限值或 `corner` 处于直角模式
///   （`CornerPreset::Sharp` / `CornerRadiusScale::None`）时强制返回 `0.0`；
/// - 否则按 `inner_radius + outset_distance` 严格同心外扩。
#[must_use]
pub fn concentric_outset_radius(
    inner_radius: f32,
    outset_distance: f32,
    corner: CornerContext,
) -> f32 {
    if corner.settings.is_sharp() || !inner_radius.is_finite() || inner_radius <= 0.0 {
        return 0.0;
    }
    let delta = if outset_distance.is_finite() {
        outset_distance.max(0.0)
    } else {
        0.0
    };
    (inner_radius + delta).max(0.0)
}

/// 四角独立圆角版本的统一同心圆角推导函数（[`concentric_outset_radius`] 批量封装）。
#[must_use]
pub fn concentric_outset_radii(
    inner_radii: [f32; 4],
    outset_distance: f32,
    corner: CornerContext,
) -> [f32; 4] {
    inner_radii.map(|r| concentric_outset_radius(r, outset_distance, corner))
}

/// 从未缩放的内层基准四角圆角出发，先经 [`CornerContext`] 缩放内层半径，再按同心公式外扩，
/// 并返回 `(outer_radii, effective_corner_n)`，确保圆角尺度缩放与超椭圆曲率 `n` 严格继承且不发生双重乘算。
#[must_use]
pub fn resolve_concentric_outset_radii(
    base_inner_radii: [f32; 4],
    outset_distance: f32,
    corner: CornerContext,
) -> ([f32; 4], f32) {
    let effective_n = corner.settings.effective_n();
    if corner.settings.is_sharp() {
        return ([0.0; 4], effective_n);
    }
    let scaled_inner = corner.apply_to_radii(base_inner_radii, false);
    let outer = concentric_outset_radii(scaled_inner, outset_distance, corner);
    (outer, effective_n)
}

/// 均匀圆角版本的基准同心圆角解析（返回 `(outer_radius, effective_corner_n)`）。
#[must_use]
pub fn resolve_concentric_outset_radius(
    base_inner_radius: f32,
    outset_distance: f32,
    corner: CornerContext,
) -> (f32, f32) {
    let ([r, _, _, _], n) =
        resolve_concentric_outset_radii([base_inner_radius; 4], outset_distance, corner);
    (r, n)
}

/// 将可能为 `NaN`、`Inf` 或负数的浮点几何参数清洗为非负有限值。
#[inline]
fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// 经 [`OutlineMetrics`] 与 [`CornerContext`] 结算后的纯外扩选框几何结果。
struct ResolvedOutsetOutlineGeometry {
    expanded: Rect,
    outer_radii: [f32; 4],
    eff_width: f32,
    effective_n: f32,
}

/// 统一计算外扩选框的线宽、外扩矩形、同心圆角与超椭圆曲率，供发射与收集期复用。
#[inline]
fn resolve_outset_outline_geometry(
    inner_rect: Rect,
    inner_radii: [f32; 4],
    role: OutlineWidthRole,
    metrics: OutlineMetrics,
    corner: CornerContext,
    extra_offset: f32,
) -> ResolvedOutsetOutlineGeometry {
    let eff_width = role.resolve_width(metrics);
    let eff_offset =
        sanitize_non_negative(metrics.outset_gap) + sanitize_non_negative(extra_offset);
    let expand = eff_offset + eff_width;
    let expanded = Rect::new(
        inner_rect.origin.x - expand,
        inner_rect.origin.y - expand,
        (inner_rect.size.x + expand * 2.0).max(0.0),
        (inner_rect.size.y + expand * 2.0).max(0.0),
    );
    let (outer_radii, effective_n) = resolve_concentric_outset_radii(inner_radii, expand, corner);
    ResolvedOutsetOutlineGeometry {
        expanded,
        outer_radii,
        eff_width,
        effective_n,
    }
}

/// 将已解析的外扩选框几何结果写入 `prim` 实例。
#[inline]
fn write_outset_outline_prim(prim: &mut GpuPrimitiveInstance, geom: ResolvedOutsetOutlineGeometry) {
    prim.local_pos = [geom.expanded.origin.x, geom.expanded.origin.y];
    prim.size = [geom.expanded.size.x, geom.expanded.size.y];
    prim.corner_radii = f16::pack_radii(geom.outer_radii);
    prim.border_width = f16::f32_to_f16(geom.eff_width);
    prim.set_corner_n(geom.effective_n);
    if geom.eff_width <= 0.0 || prim.border_token_or_tex == u32::from(Token::NONE.raw()) {
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), 0.0);
    }
}

/// 结合 [`OutlineMetrics`] 与 [`CornerContext`] 原地重写已发射的 `outset_outline` 图元几何与圆角。
pub fn apply_outset_outline_spec(
    prim: &mut GpuPrimitiveInstance,
    spec: OutsetOutlineSpec,
    metrics: OutlineMetrics,
    corner: CornerContext,
) {
    let geom = resolve_outset_outline_geometry(
        spec.inner_rect,
        spec.inner_radii,
        spec.role,
        metrics,
        corner,
        spec.extra_offset,
    );
    write_outset_outline_prim(prim, geom);
}

/// 使用已完成单点缩放与同心内缩结算的内层四角圆角原地重写 `outset_outline` 图元，
/// 直接在 `resolved_inner_radii` 上叠加外扩距离并保留 `effective_n()`，杜绝二次缩放。
pub fn apply_outset_outline_spec_resolved(
    prim: &mut GpuPrimitiveInstance,
    spec: OutsetOutlineSpec,
    resolved_inner_radii: [f32; 4],
    metrics: OutlineMetrics,
    corner: CornerContext,
) {
    let eff_width = spec.role.resolve_width(metrics);
    let eff_offset =
        sanitize_non_negative(metrics.outset_gap) + sanitize_non_negative(spec.extra_offset);
    let expand = eff_offset + eff_width;
    let expanded = Rect::new(
        spec.inner_rect.origin.x - expand,
        spec.inner_rect.origin.y - expand,
        (spec.inner_rect.size.x + expand * 2.0).max(0.0),
        (spec.inner_rect.size.y + expand * 2.0).max(0.0),
    );
    let outer_radii = concentric_outset_radii(resolved_inner_radii, expand, corner);
    let effective_n = corner.settings.effective_n();
    write_outset_outline_prim(
        prim,
        ResolvedOutsetOutlineGeometry {
            expanded,
            outer_radii,
            eff_width,
            effective_n,
        },
    );
}

/// 构造纯外扩动态选框描边图元（`PrimType::Stroke`，遵循 ADR-0084 / ADR-0124 几何契约）。
///
/// GPU `PrimType::Stroke` 从图元外边界向内绘制 `width` 像素；
/// 本辅助函数将 `rect` 向外扩张 `offset + width`（当 `offset == 0.0` 时内沿紧贴 `rect` 外边界），
/// 并通过 [`concentric_outset_radii`] 在 `r > 0` 时按同心圆角 `r + expand` 计算外圆角（`r == 0` 保持 `0.0`），
/// 确保动态选框完全位于内容区与静态结构边外部、绝不内侵内容区像素。
///
/// 当 `opacity == 0.0` 或 `border == Token::NONE` 时保持图元槽位存在但完全透明，
/// 便于控件在各交互态下维持图元数恒定。
#[must_use]
pub fn outset_outline_radii(
    rect: Rect,
    radii: [f32; 4],
    border: Token,
    width: f32,
    offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    let eff_width = sanitize_non_negative(width);
    let eff_offset = sanitize_non_negative(offset);
    let expand = eff_offset + eff_width;
    let expanded = Rect::new(
        rect.origin.x - expand,
        rect.origin.y - expand,
        (rect.size.x + expand * 2.0).max(0.0),
        (rect.size.y + expand * 2.0).max(0.0),
    );
    let outer_radii = concentric_outset_radii(radii, expand, CornerContext::default());
    let mut prim = instance(
        expanded,
        outer_radii,
        Token::NONE,
        border,
        eff_width,
        0.0,
        PrimType::Stroke,
        SubElement::Border,
        z,
    );
    let effective_opacity = if border == Token::NONE || eff_width <= 0.0 {
        0.0
    } else {
        opacity.clamp(0.0, 1.0)
    };
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, effective_opacity);
    prim
}

/// 均匀圆角版本的纯外扩动态选框描边图元（[`outset_outline_radii`] 便捷封装）。
#[must_use]
pub fn outset_outline(
    rect: Rect,
    radius: f32,
    border: Token,
    width: f32,
    offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outset_outline_radii(rect, [radius; 4], border, width, offset, opacity, z)
}

/// 接入全局 [`OutlineMetrics`] 与 [`CornerContext`] 的四角同心外扩选框描边图元（ADR-0124）。
#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn outset_outline_radii_with_metrics(
    rect: Rect,
    base_radii: [f32; 4],
    border: Token,
    role: OutlineWidthRole,
    metrics: OutlineMetrics,
    corner: CornerContext,
    extra_offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    let geom =
        resolve_outset_outline_geometry(rect, base_radii, role, metrics, corner, extra_offset);
    let mut prim = instance(
        geom.expanded,
        geom.outer_radii,
        Token::NONE,
        border,
        geom.eff_width,
        0.0,
        PrimType::Stroke,
        SubElement::Border,
        z,
    );
    prim.set_corner_n(geom.effective_n);
    let effective_opacity = if border == Token::NONE || geom.eff_width <= 0.0 {
        0.0
    } else {
        opacity.clamp(0.0, 1.0)
    };
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, effective_opacity);
    prim
}

/// 接入全局 [`OutlineMetrics`] 与 [`CornerContext`] 的均匀圆角外扩选框描边图元（ADR-0124）。
#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn outset_outline_with_metrics(
    rect: Rect,
    base_radius: f32,
    border: Token,
    role: OutlineWidthRole,
    metrics: OutlineMetrics,
    corner: CornerContext,
    extra_offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outset_outline_radii_with_metrics(
        rect,
        [base_radius; 4],
        border,
        role,
        metrics,
        corner,
        extra_offset,
        opacity,
        z,
    )
}

/// 直接从 [`ThemeState`] 读取外框度量并结合 [`CornerContext`] 构造四角同心外扩选框图元。
#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn outset_outline_radii_from_theme(
    rect: Rect,
    base_radii: [f32; 4],
    border: Token,
    role: OutlineWidthRole,
    theme: &ThemeState,
    corner: CornerContext,
    extra_offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outset_outline_radii_with_metrics(
        rect,
        base_radii,
        border,
        role,
        theme.outline_metrics(),
        corner,
        extra_offset,
        opacity,
        z,
    )
}

/// 直接从 [`ThemeState`] 读取外框度量并结合 [`CornerContext`] 构造均匀圆角同心外扩选框图元。
#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn outset_outline_from_theme(
    rect: Rect,
    base_radius: f32,
    border: Token,
    role: OutlineWidthRole,
    theme: &ThemeState,
    corner: CornerContext,
    extra_offset: f32,
    opacity: f32,
    z: u16,
) -> GpuPrimitiveInstance {
    outset_outline_radii_from_theme(
        rect,
        [base_radius; 4],
        border,
        role,
        theme,
        corner,
        extra_offset,
        opacity,
        z,
    )
}

/// Emit positioned glyph quads with full opacity (`1.0`).
///
/// Callers shape text with their own text engine so emitters remain decoupled
/// from font and atlas details.
pub fn glyphs(
    quads: &[GlyphQuad],
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    glyphs_with_opacity(quads, color, 1.0, z, primitives, payloads);
}

/// Emit positioned glyph quads with an explicit per-run opacity in `0.0..=1.0`.
pub fn glyphs_with_opacity(
    quads: &[GlyphQuad],
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let clamped_opacity = opacity.clamp(0.0, 1.0);
    for quad in quads {
        let payload_idx = payloads.len() as u32;
        payloads.push(GpuPayload {
            p0: [quad.uv[0], quad.uv[1]],
            p1: [quad.uv[2], quad.uv[3]],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        });
        let mut glyph = instance(
            quad.rect,
            [0.0; 4],
            color,
            Token::NONE,
            0.0,
            0.0,
            if quad.color {
                PrimType::GlyphColor
            } else {
                PrimType::Glyph
            },
            SubElement::Content,
            z,
        );
        glyph.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, clamped_opacity);
        glyph.border_token_or_tex = quad.layer;
        glyph.extra_payload_idx = payload_idx;
        if quad.msdf {
            glyph.prim_type_and_flags |= u32::from(PrimFlags::MSDF.bits()) << 16;
        }
        primitives.push(glyph);
    }
}

/// 使用 [`SpanColor`] 与显式不透明度发射已定位字形四边形（同一 GPU 批次支持直接 RGBA8 着色）。
pub fn glyphs_colored(
    quads: &[GlyphQuad],
    color: SpanColor,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    match color {
        SpanColor::Token(token) => {
            glyphs_with_opacity(quads, token, opacity, z, primitives, payloads);
        }
        SpanColor::Rgba(rgba) => {
            let start = primitives.len();
            glyphs_with_opacity(quads, Token::NONE, opacity, z, primitives, payloads);
            let packed = pack_rgba8(rgba);
            let flag = u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
            for prim in &mut primitives[start..] {
                prim.fill_token_or_uv = packed;
                prim.prim_type_and_flags |= flag;
            }
        }
    }
}

/// 以退化二次贝塞尔曲线编码的直线描边（用于斜线、箭头与关闭叉号，避免 `PrimType::Line` 被绘制为实心矩形）。
///
/// 包围盒向外扩充 `half_thickness + 1.5px`，确保水平/垂直直线与斜线端点的半宽及抗锯齿过渡带
/// 绝不会被光栅化四边形边界截断。
#[allow(clippy::too_many_arguments)]
pub fn curve_stroke(
    start: [f32; 2],
    end: [f32; 2],
    thickness: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let pad = (thickness * 0.5 + 1.5).ceil();
    let origin_x = start[0].min(end[0]) - pad;
    let origin_y = start[1].min(end[1]) - pad;
    let w = (start[0] - end[0]).abs() + pad * 2.0;
    let h = (start[1] - end[1]).abs() + pad * 2.0;
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::curve(
        [start[0] - origin_x, start[1] - origin_y],
        [
            (start[0] + end[0]) * 0.5 - origin_x,
            (start[1] + end[1]) * 0.5 - origin_y,
        ],
        [end[0] - origin_x, end[1] - origin_y],
        thickness,
    ));
    let mut prim = instance(
        Rect::new(origin_x, origin_y, w, h),
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    prim.extra_payload_idx = payload_idx;
    primitives.push(prim);
}

/// 在同一共享包围盒内发射由三点 `a -> apex -> b` 组成的两条连续二次曲线描边。
///
/// 两条线段共用同一图元原点与尺寸，确保顶点着色器在任意坐标与 DPI 缩放下执行完全一致的
/// 像素网格对齐，避免左右两翼独立取整导致粗细不均或顶点错位。
#[allow(clippy::too_many_arguments)]
pub fn chevron_strokes_shared_bbox(
    a: [f32; 2],
    apex: [f32; 2],
    b: [f32; 2],
    thickness: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let pad = (thickness * 0.5 + 1.5).ceil();
    let min_x = a[0].min(apex[0]).min(b[0]) - pad;
    let min_y = a[1].min(apex[1]).min(b[1]) - pad;
    let max_x = a[0].max(apex[0]).max(b[0]) + pad;
    let max_y = a[1].max(apex[1]).max(b[1]) + pad;
    let rect = Rect::new(min_x, min_y, max_x - min_x, max_y - min_y);

    for (start, end) in [(a, apex), (apex, b)] {
        let payload_idx = payloads.len() as u32;
        payloads.push(GpuPayload::curve(
            [start[0] - min_x, start[1] - min_y],
            [
                (start[0] + end[0]) * 0.5 - min_x,
                (start[1] + end[1]) * 0.5 - min_y,
            ],
            [end[0] - min_x, end[1] - min_y],
            thickness,
        ));
        let mut prim = instance(
            rect,
            [0.0; 4],
            color,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Curve,
            SubElement::Content,
            z,
        );
        prim.extra_payload_idx = payload_idx;
        primitives.push(prim);
    }
}

/// 发射完全左右对称的向下箭头（chevron）两条曲线描边。
///
/// 中心坐标先对齐至整数逻辑像素，左右两翼共享同一居中包围盒与严格镜像的局部坐标，
/// 保证在 100%/125%/150%/200% DPI 下左右笔画粗细完全一致。
#[allow(clippy::too_many_arguments)]
pub fn chevron_down_strokes(
    center: Vec2,
    half_width: f32,
    half_height: f32,
    thickness: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let cx = center.x.round();
    let cy = center.y.round();
    let hw = half_width.max(1.0);
    let hh = half_height.max(1.0);
    let left = [cx - hw, cy - hh];
    let apex = [cx, cy + hh];
    let right = [cx + hw, cy - hh];
    chevron_strokes_shared_bbox(left, apex, right, thickness, color, z, primitives, payloads);
}

/// 发射单图元解析圆弧描边（无分段接缝，天然支持圆头端帽与半透明混合）。
#[allow(clippy::too_many_arguments)]
pub fn arc_stroke(
    center: [f32; 2],
    radius: f32,
    start_angle: f32,
    sweep_angle: f32,
    thickness: f32,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let pad = (thickness * 0.5 + 1.5).ceil();
    let half = radius + pad;
    let origin_x = center[0] - half;
    let origin_y = center[1] - half;
    let size = half * 2.0;
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::arc(
        [half, half],
        radius,
        start_angle,
        sweep_angle,
        thickness,
    ));
    let mut prim = instance(
        Rect::new(origin_x, origin_y, size, size),
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Arc,
        SubElement::Content,
        z,
    );
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
    primitives.push(prim);
}

/// 发射带硬件线性渐变的圆角矩形表面。
#[allow(clippy::too_many_arguments)]
pub fn gradient_surface(
    rect: Rect,
    radius: f32,
    from_uv: [f32; 2],
    to_uv: [f32; 2],
    token_start: Token,
    token_end: Token,
    border: Token,
    border_width: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::gradient_linear(
        from_uv,
        to_uv,
        u32::from(token_start.raw()),
        u32::from(token_end.raw()),
        1.0,
    ));
    let mut prim = outlined(rect, radius, token_start, border, border_width, 0.0, z);
    prim.prim_type_and_flags |= u32::from(PrimFlags::GRADIENT_LINEAR.bits()) << 16;
    prim.extra_payload_idx = payload_idx;
    primitives.push(prim);
}

/// 发射单段二次贝塞尔解析描边（自动按 `thickness * 0.5 + 1.5` 外扩包围盒防止边缘与抗锯齿裁切）。
///
/// 遵循 Stable Shape 不变量：`opacity <= 0.0` 时仍恒定发射 `opacity = 0.0` 透明占位图元与载荷，
/// 避免动画淡出或隐藏段跳过发射触发 CPU Tier 2 DirectPatch 回滚。
#[allow(clippy::too_many_arguments)]
pub fn quad_bezier_stroke(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    thickness: f32,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    if thickness <= 0.0 {
        return;
    }
    let pad = (thickness * 0.5 + 1.5).ceil();
    let min_x = p0[0].min(p1[0]).min(p2[0]) - pad;
    let min_y = p0[1].min(p1[1]).min(p2[1]) - pad;
    let max_x = p0[0].max(p1[0]).max(p2[0]) + pad;
    let max_y = p0[1].max(p1[1]).max(p2[1]) + pad;
    let payload_idx = payloads.len() as u32;
    payloads.push(GpuPayload::curve(
        [p0[0] - min_x, p0[1] - min_y],
        [p1[0] - min_x, p1[1] - min_y],
        [p2[0] - min_x, p2[1] - min_y],
        thickness,
    ));
    let mut prim = instance(
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(1.0),
            (max_y - min_y).max(1.0),
        ),
        [0.0; 4],
        color,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    primitives.push(prim);
}

/// 发射三次贝塞尔解析描边（通过 `unbound_vector::cubic_to_quads` 按 0.25px 容限转为连续二次贝塞尔 `PrimType::Curve`）。
#[allow(clippy::too_many_arguments)]
pub fn cubic_bezier_stroke(
    p0: Vec2,
    p1: Vec2,
    p2: Vec2,
    p3: Vec2,
    thickness: f32,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    if thickness <= 0.0 || opacity <= 0.0 {
        return;
    }
    for quad in cubic_to_quads(p0, p1, p2, p3, 0.25) {
        quad_bezier_stroke(
            [quad.p0.x, quad.p0.y],
            [quad.p1.x, quad.p1.y],
            [quad.p2.x, quad.p2.y],
            thickness,
            color,
            opacity,
            z,
            primitives,
            payloads,
        );
    }
}

/// 发射连续折线解析描边（逐段发射 `PrimType::Curve`，带圆头端帽与抗锯齿）。
#[allow(clippy::too_many_arguments)]
pub fn polyline_stroke(
    points: &[[f32; 2]],
    thickness: f32,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    if points.len() < 2 || thickness <= 0.0 || opacity <= 0.0 {
        return;
    }
    for seg in points.windows(2) {
        let a = seg[0];
        let b = seg[1];
        let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        quad_bezier_stroke(
            a, mid, b, thickness, color, opacity, z, primitives, payloads,
        );
    }
}

/// 按真实欧氏弧长切分发射任意角度虚线描边（基于 `PrimType::Curve`，避免点阵近似）。
#[allow(clippy::too_many_arguments)]
pub fn dashed_line_stroke(
    start: [f32; 2],
    end: [f32; 2],
    thickness: f32,
    dash_len: f32,
    gap_len: f32,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    if thickness <= 0.0 || opacity <= 0.0 {
        return;
    }
    let dx = end[0] - start[0];
    let dy = end[1] - start[1];
    let total_len = dx.hypot(dy);
    if total_len <= 1e-4 {
        return;
    }
    let dash = dash_len.max(1.0);
    let gap = gap_len.max(0.0);
    let period = dash + gap;
    let ux = dx / total_len;
    let uy = dy / total_len;
    let mut dist = 0.0;
    while dist < total_len {
        let seg_end = (dist + dash).min(total_len);
        let a = [start[0] + ux * dist, start[1] + uy * dist];
        let b = [start[0] + ux * seg_end, start[1] + uy * seg_end];
        let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        quad_bezier_stroke(
            a, mid, b, thickness, color, opacity, z, primitives, payloads,
        );
        dist += period;
    }
}

#[cfg(test)]
mod stroke_tests {
    use super::*;

    #[test]
    fn cubic_bezier_stroke_emits_padded_curve_primitives() {
        let mut primitives = Vec::new();
        let mut payloads = Vec::new();
        cubic_bezier_stroke(
            Vec2::new(0.0, 100.0),
            Vec2::new(40.0, 0.0),
            Vec2::new(60.0, 100.0),
            Vec2::new(100.0, 0.0),
            2.0,
            Token::PRIMARY,
            1.0,
            10,
            &mut primitives,
            &mut payloads,
        );
        assert!(!primitives.is_empty());
        assert_eq!(primitives.len(), payloads.len());
        assert!(primitives.iter().all(|p| p.prim_type() == PrimType::Curve));
    }

    #[test]
    fn polyline_and_dashed_line_emit_curve_primitives() {
        let mut primitives = Vec::new();
        let mut payloads = Vec::new();
        polyline_stroke(
            &[[0.0, 0.0], [20.0, 10.0], [40.0, 0.0]],
            1.5,
            Token::PRIMARY,
            1.0,
            10,
            &mut primitives,
            &mut payloads,
        );
        assert_eq!(primitives.len(), 2);
        assert_eq!(payloads.len(), 2);

        let before = primitives.len();
        dashed_line_stroke(
            [0.0, 0.0],
            [30.0, 0.0],
            1.0,
            6.0,
            4.0,
            Token::WARNING,
            0.9,
            11,
            &mut primitives,
            &mut payloads,
        );
        assert_eq!(primitives.len() - before, 3);
        assert_eq!(primitives.len(), payloads.len());
    }

    #[test]
    fn glyphs_with_opacity_packs_and_clamps_opacity() {
        let quad = GlyphQuad {
            rect: Rect::new(4.0, 6.0, 8.0, 12.0),
            uv: [0.0, 0.0, 0.5, 0.5],
            layer: 0,
            msdf: false,
            color: false,
            phase: 0,
        };
        let mut prims = Vec::new();
        let mut payloads = Vec::new();
        glyphs(&[quad], Token::TEXT_PRIMARY, 10, &mut prims, &mut payloads);
        glyphs_with_opacity(
            &[quad],
            Token::TEXT_PRIMARY,
            0.45,
            10,
            &mut prims,
            &mut payloads,
        );
        glyphs_with_opacity(
            &[quad],
            Token::TEXT_PRIMARY,
            1.5,
            10,
            &mut prims,
            &mut payloads,
        );
        assert_eq!(prims.len(), 3);
        assert!((prims[0].opacity() - 1.0).abs() < 0.01);
        assert!((prims[1].opacity() - 0.45).abs() < 0.02);
        assert!((prims[2].opacity() - 1.0).abs() < 0.01);
    }

    #[test]
    fn is_filled_with_ignores_same_sized_focus_ring() {
        let rect = Rect::new(10.0, 20.0, 140.0, 32.0);
        let bg = surface(rect, 4.0, Token::ACCENT, 10);
        let ring_focused = instance(
            rect,
            [4.0; 4],
            Token::NONE,
            Token::FOCUS_RING,
            2.0,
            0.0,
            PrimType::Stroke,
            SubElement::FocusRing,
            11,
        );
        let mut ring_unfocused = ring_focused;
        ring_unfocused.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(11, 0.0);
        let prims = [ring_focused, ring_unfocused, bg];

        let matched: Vec<_> = prims
            .iter()
            .filter(|p| p.size == [rect.width(), rect.height()] && p.is_filled_with(Token::ACCENT))
            .collect();
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].prim_type(), PrimType::RoundedRect);
        assert!(!ring_focused.is_filled_with(Token::FOCUS_RING));
        assert!(!ring_focused.is_filled_with(Token::NONE));
        assert!(!ring_unfocused.is_filled_with(Token::FOCUS_RING));
    }
}
