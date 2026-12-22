//! 实时动效（LiveMotion）可插拔渲染器注册表与 10 款低 GPU 开销程序化预设。
//!
//! 预设清单：
//! - AI 向量精密系列（支持 2D/3D 切换，默认 3D）：
//!   1. `vector_field` — 精密向量场（默认）
//!   2. `neural_topology` — 神经张量拓扑
//!   3. `latent_manifold` — 潜空间点云
//!   4. `attention_matrix` — 注意力微阵
//! - 极简氛围系列：
//!   5. `dot_matrix` — 点阵波场（支持 2D/3D，默认 3D）
//!   6. `topo_contours` — 等高线波纹（支持 2D/3D，默认 3D）
//!   7. `fluid_mesh` — 流体色域（纯 2D）
//!   8. `silk_ribbons` — 丝绸波浪（纯 2D）
//!   9. `prism_facets` — 棱镜折射（纯 2D）
//!   10. `ambient_drift` — 微尘景深（支持 2D/3D，默认 3D）
//!
//! 全部曲线与线条统一直接发射解析 GPU `PrimType::Curve` / `PrimType::Surface` 图元，
//! 严禁在循环内贴点近似，严格控制每帧图元数以保持极低 GPU 压力。

use unbound_gpu::data::{
    BlendMode, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_math::Rect;
use unbound_theme::{
    LiveMotionDimension, LiveMotionSettings, ThemeKind, Token,
    normalize_live_motion_preset_id,
};

use crate::primitive::instance;

/// 实时动效调色板（兼容预览卡渐变与无着色器回退路径）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LiveMotionFallbackPalette {
    /// 背景线性渐变起始色（sRGB8）。
    pub start_rgba: [u8; 4],
    /// 背景线性渐变结束色（sRGB8）。
    pub end_rgba: [u8; 4],
    /// 主线条 / 柔光层颜色（sRGB8）。
    pub glow_rgba: [u8; 4],
    /// 次级波纹 / 高光点缀色（sRGB8）。
    pub accent_rgba: [u8; 4],
    /// 装饰柔光层不透明度（`0.0..=1.0`）。
    pub deco_opacity: f32,
}

/// 实时动效每帧渲染上下文。
#[derive(Copy, Clone, Debug)]
pub struct LiveMotionRenderContext<'a> {
    /// 目标绘制区域（逻辑像素）。
    pub rect: Rect,
    /// 当前生效主题（Light / Dark / HighContrast）。
    pub theme_kind: ThemeKind,
    /// 当前主题强调色（sRGB8）。
    pub accent_rgba: [u8; 4],
    /// 用户实时动效配置。
    pub settings: &'a LiveMotionSettings,
    /// 动画时钟秒数（当 `reduced_motion == true` 时内部强制冻结为 `0.0`）。
    pub time_secs: f32,
    /// 上层背景内容不透明度（`0.0..=1.0`）。
    pub opacity: f32,
    /// 图元基础 z 顺序。
    pub z_base: u16,
    /// 是否处于减弱动态效果或装饰动画关闭状态。
    pub reduced_motion: bool,
    /// 是否为设置预览卡等小尺寸场景（适当降低采样段数保持极致轻量）。
    pub is_preview: bool,
}

impl<'a> LiveMotionRenderContext<'a> {
    /// 返回受速率与减弱动态效果约束后的生效相位时间。
    #[must_use]
    pub fn effective_time(&self) -> f32 {
        if self.reduced_motion {
            0.0
        } else {
            self.time_secs * self.settings.clamped_speed()
        }
    }

    /// 返回实际生效的维度（纯 2D 预设下强制为 `Dim2D`）。
    #[must_use]
    pub fn is_3d(&self) -> bool {
        self.settings.effective_dimension() == LiveMotionDimension::Dim3D
    }

    /// 返回实际生效的 3D 旋转开关（严格约束：2D 模式下强制返回 `false`）。
    #[must_use]
    pub fn rotate_3d(&self) -> bool {
        self.settings.effective_rotate_3d()
    }
}

/// 实时动效（LiveMotion）可插拔渲染器契约。
pub trait LiveMotionRenderer: Send + Sync {
    /// 该渲染器对应的预设标识。
    fn preset_id(&self) -> &'static str;

    /// 该预设是否支持 3D 透视维度切换。
    fn supports_3d(&self) -> bool;

    /// 生成预览卡与主窗口回退路径使用的色调化调色板。
    fn fallback_palette(
        &self,
        theme_kind: ThemeKind,
        accent_rgba: [u8; 4],
        settings: &LiveMotionSettings,
    ) -> LiveMotionFallbackPalette;

    /// 将当前预设的程序化解析矢量场景写入 GPU 图元与载荷缓冲。
    fn emit_scene(
        &self,
        ctx: &LiveMotionRenderContext<'_>,
        primitives: &mut Vec<GpuPrimitiveInstance>,
        payloads: &mut Vec<GpuPayload>,
    );
}

#[inline]
fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let k = t.clamp(0.0, 1.0);
    (f32::from(a) * (1.0 - k) + f32::from(b) * k).round() as u8
}

#[inline]
fn mix_rgba(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    [
        lerp_u8(a[0], b[0], t),
        lerp_u8(a[1], b[1], t),
        lerp_u8(a[2], b[2], t),
        lerp_u8(a[3], b[3], t),
    ]
}

/// 按色调模式与主题明暗计算统一的克制调色板（兼容深浅色与高对比度）。
fn resolve_toned_palette(
    theme_kind: ThemeKind,
    accent_rgba: [u8; 4],
    settings: &LiveMotionSettings,
    start_tint: [u8; 4],
    end_tint: [u8; 4],
) -> LiveMotionFallbackPalette {
    if theme_kind == ThemeKind::HighContrast {
        return LiveMotionFallbackPalette {
            start_rgba: [0, 0, 0, 255],
            end_rgba: [18, 18, 18, 255],
            glow_rgba: accent_rgba,
            accent_rgba: [220, 220, 220, 255],
            deco_opacity: 0.0,
        };
    }

    let is_light = theme_kind == ThemeKind::Light;
    let custom_rgba = settings
        .custom_color_rgb
        .filter(|_| !settings.sync_accent_color)
        .map(|rgb| {
            [
                ((rgb >> 16) & 0xFF) as u8,
                ((rgb >> 8) & 0xFF) as u8,
                (rgb & 0xFF) as u8,
                255,
            ]
        });
    let effective_accent = custom_rgba.unwrap_or(accent_rgba);
    let sync = if settings.sync_accent_color || custom_rgba.is_some() {
        1.0
    } else {
        0.0
    };

    let (base_start, base_end) = if is_light {
        ([244, 246, 250, 255], [230, 235, 244, 255])
    } else {
        ([18, 20, 26, 255], [28, 32, 42, 255])
    };

    let start = mix_rgba(
        mix_rgba(base_start, start_tint, 0.22),
        effective_accent,
        0.08 * sync,
    );
    let end = mix_rgba(
        mix_rgba(base_end, end_tint, 0.28),
        effective_accent,
        0.14 * sync,
    );
    let primary = if is_light {
        mix_rgba([68, 86, 114, 220], effective_accent, 0.45 * sync)
    } else {
        mix_rgba([136, 162, 204, 215], effective_accent, 0.48 * sync)
    };
    let secondary = if is_light {
        mix_rgba([112, 128, 152, 180], effective_accent, 0.30 * sync)
    } else {
        mix_rgba([108, 126, 158, 185], effective_accent, 0.32 * sync)
    };
    LiveMotionFallbackPalette {
        start_rgba: start,
        end_rgba: end,
        glow_rgba: primary,
        accent_rgba: secondary,
        deco_opacity: if is_light { 0.62 } else { 0.78 },
    }
}

/// 发射单个解析圆角矩形（`PrimType::RoundedRect`）图元。
fn push_rect_rgba(
    rect: Rect,
    radius: f32,
    rgba: [u8; 4],
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let alpha = opacity.clamp(0.0, 1.0);
    if rect.width() <= 0.0 || rect.height() <= 0.0 || alpha <= 0.004 {
        return;
    }
    let payload_idx = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
    payloads.push(GpuPayload::gradient_linear_rgba(
        [0.0, 0.5],
        [1.0, 0.5],
        rgba,
        rgba,
        1.0,
    ));
    let r = radius.max(0.0);
    let mut prim = instance(
        rect,
        [r; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Background, PrimFlags::GRADIENT_LINEAR).bits(),
    );
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha);
    primitives.push(prim);
}

/// 发射单个二次贝塞尔解析描边图元（`PrimType::Curve`），使用显式 RGBA8 颜色。
#[expect(clippy::too_many_arguments)]
fn push_quad_rgba(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    thickness: f32,
    rgba: [u8; 4],
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let alpha = opacity.clamp(0.0, 1.0);
    if thickness <= 0.0 || alpha <= 0.004 {
        return;
    }
    let pad = (thickness * 0.5 + 1.5).ceil();
    let min_x = p0[0].min(p1[0]).min(p2[0]) - pad;
    let min_y = p0[1].min(p1[1]).min(p2[1]) - pad;
    let max_x = p0[0].max(p1[0]).max(p2[0]) + pad;
    let max_y = p0[1].max(p1[1]).max(p2[1]) + pad;

    let payload_idx = u32::try_from(payloads.len()).unwrap_or(u32::MAX);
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
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z,
    );
    prim.fill_token_or_uv = pack_rgba8(rgba);
    prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::Curve,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Content, PrimFlags::DIRECT_RGBA_FILL).bits(),
    );
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, alpha);
    primitives.push(prim);
}

#[inline]
fn project_point(
    x: f32,
    y: f32,
    z: f32,
    rect: Rect,
    is_3d: bool,
    yaw: f32,
    pitch: f32,
) -> ([f32; 2], f32) {
    let cx = rect.origin.x + rect.width() * 0.5;
    let cy = rect.origin.y + rect.height() * 0.5;
    let sx = rect.width() * 0.44;
    let sy = rect.height() * 0.44;
    if !is_3d {
        return ([cx + x * sx, cy + y * sy], 1.0);
    }
    let (syaw, cyaw) = yaw.sin_cos();
    let (spitch, cpitch) = pitch.sin_cos();
    let rx = x * cyaw - z * syaw;
    let rz = x * syaw + z * cyaw;
    let ry = y * cpitch - rz * spitch;
    let fz = y * spitch + rz * cpitch;
    let depth = (2.6 + fz).max(0.8);
    let persp = 2.2 / depth;
    ([cx + rx * sx * persp, cy + ry * sy * persp], persp)
}

#[inline]
fn density_count(base: usize, settings: &LiveMotionSettings, is_preview: bool) -> usize {
    let preview_factor = if is_preview { 0.72 } else { 1.0 };
    ((base as f32) * settings.clamped_density() * preview_factor)
        .round()
        .max(3.0) as usize
}

/// 统一的 10 款内置预设描述符与渲染逻辑。
#[derive(Copy, Clone, Debug)]
struct BuiltinLiveMotionPreset {
    id: &'static str,
    supports_3d: bool,
    start_tint: [u8; 4],
    end_tint: [u8; 4],
}

impl BuiltinLiveMotionPreset {
    const fn new(
        id: &'static str,
        supports_3d: bool,
        start_tint: [u8; 4],
        end_tint: [u8; 4],
    ) -> Self {
        Self {
            id,
            supports_3d,
            start_tint,
            end_tint,
        }
    }
}

impl LiveMotionRenderer for BuiltinLiveMotionPreset {
    fn preset_id(&self) -> &'static str {
        self.id
    }

    fn supports_3d(&self) -> bool {
        self.supports_3d
    }

    fn fallback_palette(
        &self,
        theme_kind: ThemeKind,
        accent_rgba: [u8; 4],
        settings: &LiveMotionSettings,
    ) -> LiveMotionFallbackPalette {
        resolve_toned_palette(
            theme_kind,
            accent_rgba,
            settings,
            self.start_tint,
            self.end_tint,
        )
    }

    fn emit_scene(
        &self,
        ctx: &LiveMotionRenderContext<'_>,
        primitives: &mut Vec<GpuPrimitiveInstance>,
        payloads: &mut Vec<GpuPayload>,
    ) {
        let base_alpha = ctx.opacity.clamp(0.0, 1.0);
        if base_alpha <= 0.004 || ctx.rect.width() <= 1.0 || ctx.rect.height() <= 1.0 {
            return;
        }
        let palette = self.fallback_palette(ctx.theme_kind, ctx.accent_rgba, ctx.settings);
        let t = ctx.effective_time();
        let is_3d = self.supports_3d && ctx.is_3d();
        let yaw = if is_3d && ctx.rotate_3d() {
            0.35 + t * 0.14
        } else if is_3d {
            0.35
        } else {
            0.0
        };
        let pitch = if is_3d { 0.42 } else { 0.0 };
        let z = ctx.z_base;
        let line_w = if ctx.is_preview { 1.0 } else { 1.35 };
        let primary = palette.glow_rgba;
        let secondary = palette.accent_rgba;

        match self.id {
            "vector_field" => emit_vector_field(
                ctx, is_3d, yaw, pitch, t, line_w, primary, secondary, base_alpha, z, primitives,
                payloads,
            ),
            "neural_topology" => emit_neural_topology(
                ctx, is_3d, yaw, pitch, t, line_w, primary, secondary, base_alpha, z, primitives,
                payloads,
            ),
            "latent_manifold" => emit_latent_manifold(
                ctx, is_3d, yaw, pitch, t, line_w, primary, secondary, base_alpha, z, primitives,
                payloads,
            ),
            "attention_matrix" => emit_attention_matrix(
                ctx, is_3d, yaw, pitch, t, primary, secondary, base_alpha, z, primitives, payloads,
            ),
            "dot_matrix" => emit_dot_matrix(
                ctx, is_3d, yaw, pitch, t, line_w, primary, secondary, base_alpha, z, primitives,
                payloads,
            ),
            "topo_contours" => emit_topo_contours(
                ctx, is_3d, yaw, pitch, t, line_w, primary, secondary, base_alpha, z, primitives,
                payloads,
            ),
            "fluid_mesh" => emit_fluid_mesh(
                ctx, t, primary, secondary, base_alpha, z, primitives, payloads,
            ),
            "silk_ribbons" => emit_silk_ribbons(
                ctx, t, line_w, primary, secondary, base_alpha, z, primitives, payloads,
            ),
            "prism_facets" => emit_prism_facets(
                ctx, t, line_w, primary, secondary, base_alpha, z, primitives, payloads,
            ),
            "ambient_drift" => emit_ambient_drift(
                ctx, is_3d, yaw, pitch, t, line_w, primary, secondary, base_alpha, z, primitives,
                payloads,
            ),
            _ => emit_vector_field(
                ctx, is_3d, yaw, pitch, t, line_w, primary, secondary, base_alpha, z, primitives,
                payloads,
            ),
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_vector_field(
    ctx: &LiveMotionRenderContext<'_>,
    is_3d: bool,
    yaw: f32,
    pitch: f32,
    t: f32,
    line_w: f32,
    primary: [u8; 4],
    secondary: [u8; 4],
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let cols = density_count(7, ctx.settings, ctx.is_preview);
    let rows = density_count(5, ctx.settings, ctx.is_preview);
    let seg_len = if ctx.is_preview { 0.14 } else { 0.16 };
    for r in 0..rows {
        let ny = (r as f32 / (rows - 1).max(1) as f32) * 2.0 - 1.0;
        for c in 0..cols {
            let nx = (c as f32 / (cols - 1).max(1) as f32) * 2.0 - 1.0;
            let wave = (nx * 2.4 + t * 0.7).sin() * (ny * 2.1 - t * 0.5).cos();
            let angle = wave * 1.15 + nx * 0.35;
            let (s, co) = angle.sin_cos();
            let nz = if is_3d { wave * 0.24 } else { 0.0 };
            let (p0, d0) = project_point(nx, ny, nz, ctx.rect, is_3d, yaw, pitch);
            let (p1, _) = project_point(
                nx + co * seg_len * 0.5,
                ny + s * seg_len * 0.5 + 0.02 * wave,
                nz,
                ctx.rect,
                is_3d,
                yaw,
                pitch,
            );
            let (p2, _) = project_point(
                nx + co * seg_len,
                ny + s * seg_len,
                nz + if is_3d { 0.04 * wave } else { 0.0 },
                ctx.rect,
                is_3d,
                yaw,
                pitch,
            );
            let color = if (r + c) % 4 == 0 { secondary } else { primary };
            let op = (0.28 + 0.28 * (d0 - 0.6).clamp(0.0, 1.0)) * alpha;
            push_quad_rgba(p0, p1, p2, line_w, color, op, z, primitives, payloads);
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_neural_topology(
    ctx: &LiveMotionRenderContext<'_>,
    is_3d: bool,
    yaw: f32,
    pitch: f32,
    t: f32,
    line_w: f32,
    primary: [u8; 4],
    secondary: [u8; 4],
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let layers = density_count(4, ctx.settings, ctx.is_preview);
    let nodes = density_count(4, ctx.settings, ctx.is_preview);
    for l in 0..layers.saturating_sub(1) {
        let x0 = (l as f32 / (layers - 1) as f32) * 1.7 - 0.85;
        let x1 = ((l + 1) as f32 / (layers - 1) as f32) * 1.7 - 0.85;
        for n in 0..nodes {
            let y0 = (n as f32 / (nodes - 1).max(1) as f32) * 1.4 - 0.7;
            let target = (n + l + 1) % nodes;
            let y1 = (target as f32 / (nodes - 1).max(1) as f32) * 1.4 - 0.7;
            let z0 = if is_3d {
                (l as f32 * 0.9 + n as f32 * 0.6 + t * 0.4).sin() * 0.32
            } else {
                0.0
            };
            let z1 = if is_3d {
                ((l + 1) as f32 * 0.9 + target as f32 * 0.6 + t * 0.4).sin() * 0.32
            } else {
                0.0
            };
            let (p0, d0) = project_point(x0, y0, z0, ctx.rect, is_3d, yaw, pitch);
            let (p2, _) = project_point(x1, y1, z1, ctx.rect, is_3d, yaw, pitch);
            let bend = ((n as f32 + t * 0.5).sin() * 0.14) * ctx.rect.height() * 0.4;
            let p1 = [(p0[0] + p2[0]) * 0.5, (p0[1] + p2[1]) * 0.5 + bend];
            let color = if n % 3 == 0 { secondary } else { primary };
            push_quad_rgba(
                p0,
                p1,
                p2,
                line_w,
                color,
                (0.24 + 0.24 * d0.clamp(0.4, 1.1)) * alpha,
                z,
                primitives,
                payloads,
            );
            let r = if ctx.is_preview { 2.2 } else { 3.2 };
            push_rect_rgba(
                Rect::new(p0[0] - r, p0[1] - r, r * 2.0, r * 2.0),
                r,
                color,
                0.52 * alpha,
                z + 1,
                primitives,
                payloads,
            );
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_latent_manifold(
    ctx: &LiveMotionRenderContext<'_>,
    is_3d: bool,
    yaw: f32,
    pitch: f32,
    t: f32,
    line_w: f32,
    primary: [u8; 4],
    secondary: [u8; 4],
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let rings = density_count(6, ctx.settings, ctx.is_preview).clamp(4, 10);
    for i in 0..rings {
        let u = (i as f32 / (rings - 1).max(1) as f32) * 2.0 - 1.0;
        let radius = (1.0 - u * u * 0.62).max(0.22).sqrt() * 0.85;
        let phase = t * 0.55 + u * 2.2;
        let x_a = -radius;
        let x_b = 0.0;
        let x_c = radius;
        let y_base = u * 0.72;
        let z_mid = if is_3d { phase.sin() * 0.42 } else { 0.0 };
        let (p0, d0) = project_point(x_a, y_base, -z_mid * 0.35, ctx.rect, is_3d, yaw, pitch);
        let (p1, _) = project_point(
            x_b,
            y_base + phase.cos() * 0.16,
            z_mid,
            ctx.rect,
            is_3d,
            yaw,
            pitch,
        );
        let (p2, _) = project_point(x_c, y_base, z_mid * 0.35, ctx.rect, is_3d, yaw, pitch);
        let color = if i % 2 == 0 { primary } else { secondary };
        let op = (0.26 + 0.24 * (1.0 - u.abs())) * d0.clamp(0.55, 1.15) * alpha;
        push_quad_rgba(p0, p1, p2, line_w * 1.1, color, op, z, primitives, payloads);
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_attention_matrix(
    ctx: &LiveMotionRenderContext<'_>,
    is_3d: bool,
    yaw: f32,
    pitch: f32,
    t: f32,
    primary: [u8; 4],
    secondary: [u8; 4],
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let grid = density_count(6, ctx.settings, ctx.is_preview).clamp(4, 9);
    let cell_w = (ctx.rect.width() * 0.68 / grid as f32).max(2.0);
    let cell_h = (ctx.rect.height() * 0.62 / grid as f32).max(2.0);
    let gap = (cell_w.min(cell_h) * 0.22).max(1.0);
    let rx = (cell_w - gap).max(1.5);
    let ry = (cell_h - gap).max(1.5);
    for r in 0..grid {
        let ny = (r as f32 / (grid - 1).max(1) as f32) * 1.6 - 0.8;
        for c in 0..grid {
            let nx = (c as f32 / (grid - 1).max(1) as f32) * 1.6 - 0.8;
            let focus = ((r as f32 - c as f32) * 0.65 + t * 0.8).cos().abs();
            let nz = if is_3d { (focus - 0.5) * 0.22 } else { 0.0 };
            let (pt, persp) = project_point(nx, ny, nz, ctx.rect, is_3d, yaw, pitch);
            let w = rx * persp.clamp(0.75, 1.2);
            let h = ry * persp.clamp(0.75, 1.2);
            let is_diag = r == c;
            let color = if is_diag { secondary } else { primary };
            let op = (0.08 + 0.34 * focus * focus) * alpha;
            push_rect_rgba(
                Rect::new(pt[0] - w * 0.5, pt[1] - h * 0.5, w, h),
                w.min(h) * 0.22,
                color,
                op,
                z,
                primitives,
                payloads,
            );
        }
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_dot_matrix(
    ctx: &LiveMotionRenderContext<'_>,
    is_3d: bool,
    yaw: f32,
    pitch: f32,
    t: f32,
    line_w: f32,
    primary: [u8; 4],
    secondary: [u8; 4],
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let rows = density_count(7, ctx.settings, ctx.is_preview).clamp(4, 11);
    for r in 0..rows {
        let ny = (r as f32 / (rows - 1).max(1) as f32) * 1.6 - 0.8;
        let wave_a = (ny * 2.5 + t * 0.85).sin() * 0.22;
        let wave_b = (ny * 2.0 - t * 0.65).cos() * 0.26;
        let (p0, d0) = project_point(
            -0.92,
            ny + wave_a * 0.3,
            wave_a,
            ctx.rect,
            is_3d,
            yaw,
            pitch,
        );
        let (p1, _) = project_point(0.0, ny - wave_b * 0.55, wave_b, ctx.rect, is_3d, yaw, pitch);
        let (p2, _) = project_point(
            0.92,
            ny + wave_a * 0.3,
            -wave_a,
            ctx.rect,
            is_3d,
            yaw,
            pitch,
        );
        let color = if r % 3 == 0 { secondary } else { primary };
        let op = (0.24 + 0.24 * d0.clamp(0.45, 1.15)) * alpha;
        push_quad_rgba(
            p0,
            p1,
            p2,
            line_w * 1.15,
            color,
            op,
            z,
            primitives,
            payloads,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_topo_contours(
    ctx: &LiveMotionRenderContext<'_>,
    is_3d: bool,
    yaw: f32,
    pitch: f32,
    t: f32,
    line_w: f32,
    primary: [u8; 4],
    secondary: [u8; 4],
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let levels = density_count(8, ctx.settings, ctx.is_preview).clamp(4, 12);
    for i in 0..levels {
        let f = i as f32 / (levels - 1).max(1) as f32;
        let y = f * 1.75 - 0.875;
        let amp = 0.14 + 0.16 * (f * 3.1 + t * 0.55).sin();
        let z_off = if is_3d { (f - 0.5) * 0.45 } else { 0.0 };
        let (p0, d0) = project_point(-0.98, y - amp * 0.4, z_off, ctx.rect, is_3d, yaw, pitch);
        let (p1, _) = project_point(
            (t * 0.35 + f * 2.4).sin() * 0.22,
            y + amp,
            z_off + if is_3d { amp * 0.5 } else { 0.0 },
            ctx.rect,
            is_3d,
            yaw,
            pitch,
        );
        let (p2, _) = project_point(0.98, y - amp * 0.25, z_off, ctx.rect, is_3d, yaw, pitch);
        let color = if i == levels / 2 || i % 4 == 0 {
            secondary
        } else {
            primary
        };
        let op =
            (0.20 + 0.26 * (1.0 - (f - 0.5).abs() * 1.5).max(0.0)) * d0.clamp(0.6, 1.1) * alpha;
        push_quad_rgba(p0, p1, p2, line_w, color, op, z, primitives, payloads);
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_fluid_mesh(
    ctx: &LiveMotionRenderContext<'_>,
    t: f32,
    primary: [u8; 4],
    secondary: [u8; 4],
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let w = ctx.rect.width();
    let h = ctx.rect.height();
    let ox = ctx.rect.origin.x;
    let oy = ctx.rect.origin.y;
    let blobs = density_count(4, ctx.settings, ctx.is_preview).clamp(3, 6);
    for i in 0..blobs {
        let fi = i as f32;
        let cx = ox + w * (0.22 + 0.56 * ((fi * 1.7 + t * 0.28).sin() * 0.5 + 0.5));
        let cy = oy + h * (0.22 + 0.56 * ((fi * 1.3 + t * 0.24).cos() * 0.5 + 0.5));
        let bw = w * (0.34 + 0.14 * (fi * 0.9 + t * 0.2).sin());
        let bh = h * (0.38 + 0.16 * (fi * 1.1 + t * 0.22).cos());
        let color = if i % 2 == 0 { primary } else { secondary };
        push_rect_rgba(
            Rect::new(cx - bw * 0.5, cy - bh * 0.5, bw, bh),
            bw.min(bh) * 0.5,
            color,
            0.22 * alpha,
            z,
            primitives,
            payloads,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_silk_ribbons(
    ctx: &LiveMotionRenderContext<'_>,
    t: f32,
    line_w: f32,
    primary: [u8; 4],
    secondary: [u8; 4],
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let ribbons = density_count(6, ctx.settings, ctx.is_preview).clamp(4, 10);
    let ox = ctx.rect.origin.x;
    let oy = ctx.rect.origin.y;
    let w = ctx.rect.width();
    let h = ctx.rect.height();
    for i in 0..ribbons {
        let f = i as f32 / (ribbons - 1).max(1) as f32;
        let y_start = oy + h * (0.18 + f * 0.64);
        let drift = (t * 0.55 + f * 2.1).sin() * h * 0.22;
        let p0 = [ox - w * 0.04, y_start + drift * 0.5];
        let p1 = [ox + w * 0.5, y_start - drift];
        let p2 = [ox + w * 1.04, y_start + drift * 0.4];
        let color = if i % 3 == 0 { secondary } else { primary };
        let ribbon_w = line_w * (2.6 - f * 0.8).max(1.2);
        push_quad_rgba(
            p0,
            p1,
            p2,
            ribbon_w,
            color,
            (0.18 + 0.18 * (1.0 - f)) * alpha,
            z,
            primitives,
            payloads,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_prism_facets(
    ctx: &LiveMotionRenderContext<'_>,
    t: f32,
    line_w: f32,
    primary: [u8; 4],
    secondary: [u8; 4],
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let facets = density_count(6, ctx.settings, ctx.is_preview).clamp(4, 10);
    let ox = ctx.rect.origin.x;
    let oy = ctx.rect.origin.y;
    let w = ctx.rect.width();
    let h = ctx.rect.height();
    for i in 0..facets {
        let f = i as f32 / (facets - 1).max(1) as f32;
        let x0 = ox + w * (0.05 + f * 0.9 + (t * 0.25 + f * 1.4).sin() * 0.04);
        let y0 = oy + h * 0.04;
        let x2 = x0 - w * 0.26;
        let y2 = oy + h * 0.96;
        let p1 = [(x0 + x2) * 0.5 + w * 0.04, (y0 + y2) * 0.5];
        let color = if i % 2 == 0 { primary } else { secondary };
        push_quad_rgba(
            [x0, y0],
            p1,
            [x2, y2],
            line_w * 1.4,
            color,
            (0.18 + 0.16 * (1.0 - (f - 0.5).abs() * 1.4).max(0.0)) * alpha,
            z,
            primitives,
            payloads,
        );
    }
}

#[expect(clippy::too_many_arguments)]
fn emit_ambient_drift(
    ctx: &LiveMotionRenderContext<'_>,
    is_3d: bool,
    yaw: f32,
    pitch: f32,
    t: f32,
    line_w: f32,
    primary: [u8; 4],
    secondary: [u8; 4],
    alpha: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    let count = density_count(10, ctx.settings, ctx.is_preview).clamp(5, 16);
    for i in 0..count {
        let fi = i as f32;
        let nx = ((fi * 1.618).fract() * 2.0 - 1.0) + (t * 0.18 + fi).sin() * 0.08;
        let ny = ((fi * 2.236).fract() * 2.0 - 1.0) + (t * 0.14 + fi * 0.7).cos() * 0.08;
        let nz = if is_3d {
            (fi * 0.9 + t * 0.22).sin() * 0.55
        } else {
            0.0
        };
        let (pt, persp) = project_point(nx, ny, nz, ctx.rect, is_3d, yaw, pitch);
        let color = if i % 3 == 0 { secondary } else { primary };
        let r = (if ctx.is_preview { 1.8 } else { 3.0 }) * persp.clamp(0.65, 1.45);
        push_rect_rgba(
            Rect::new(pt[0] - r, pt[1] - r, r * 2.0, r * 2.0),
            r,
            color,
            (0.22 + 0.26 * (persp - 0.6).clamp(0.0, 1.0)) * alpha,
            z,
            primitives,
            payloads,
        );
        if i % 2 == 0 {
            let tail = [pt[0] + r * 3.8, pt[1] - r * 1.2];
            let mid = [(pt[0] + tail[0]) * 0.5, (pt[1] + tail[1]) * 0.5 - r * 0.6];
            push_quad_rgba(
                pt,
                mid,
                tail,
                line_w * 0.85,
                color,
                0.16 * alpha,
                z,
                primitives,
                payloads,
            );
        }
    }
}

static VECTOR_FIELD: BuiltinLiveMotionPreset =
    BuiltinLiveMotionPreset::new("vector_field", true, [64, 96, 148, 255], [40, 62, 102, 255]);
static NEURAL_TOPOLOGY: BuiltinLiveMotionPreset = BuiltinLiveMotionPreset::new(
    "neural_topology",
    true,
    [72, 84, 138, 255],
    [48, 56, 98, 255],
);
static LATENT_MANIFOLD: BuiltinLiveMotionPreset = BuiltinLiveMotionPreset::new(
    "latent_manifold",
    true,
    [54, 92, 126, 255],
    [78, 72, 118, 255],
);
static ATTENTION_MATRIX: BuiltinLiveMotionPreset = BuiltinLiveMotionPreset::new(
    "attention_matrix",
    true,
    [68, 86, 116, 255],
    [46, 58, 86, 255],
);
static DOT_MATRIX: BuiltinLiveMotionPreset =
    BuiltinLiveMotionPreset::new("dot_matrix", true, [58, 78, 108, 255], [38, 54, 80, 255]);
static TOPO_CONTOURS: BuiltinLiveMotionPreset =
    BuiltinLiveMotionPreset::new("topo_contours", true, [52, 84, 92, 255], [42, 62, 78, 255]);
static FLUID_MESH: BuiltinLiveMotionPreset =
    BuiltinLiveMotionPreset::new("fluid_mesh", false, [72, 92, 134, 255], [88, 76, 120, 255]);
static SILK_RIBBONS: BuiltinLiveMotionPreset = BuiltinLiveMotionPreset::new(
    "silk_ribbons",
    false,
    [82, 88, 122, 255],
    [64, 78, 104, 255],
);
static PRISM_FACETS: BuiltinLiveMotionPreset = BuiltinLiveMotionPreset::new(
    "prism_facets",
    false,
    [78, 92, 116, 255],
    [108, 98, 112, 255],
);
static AMBIENT_DRIFT: BuiltinLiveMotionPreset =
    BuiltinLiveMotionPreset::new("ambient_drift", true, [62, 76, 106, 255], [46, 58, 82, 255]);

/// 全部 10 款内置实时动效渲染器注册表。
pub const ALL_LIVE_MOTION_RENDERERS: [&'static dyn LiveMotionRenderer; 10] = [
    &VECTOR_FIELD,
    &NEURAL_TOPOLOGY,
    &LATENT_MANIFOLD,
    &ATTENTION_MATRIX,
    &DOT_MATRIX,
    &TOPO_CONTOURS,
    &FLUID_MESH,
    &SILK_RIBBONS,
    &PRISM_FACETS,
    &AMBIENT_DRIFT,
];

/// 按 `preset_id` 解析对应的实时动效渲染器（未知或旧 `"placeholder"` 回退为 `"vector_field"`）。
#[must_use]
pub fn resolve_live_motion_renderer(preset_id: &str) -> &'static dyn LiveMotionRenderer {
    let normalized = normalize_live_motion_preset_id(preset_id);
    for &renderer in &ALL_LIVE_MOTION_RENDERERS {
        if renderer.preset_id() == normalized {
            return renderer;
        }
    }
    &VECTOR_FIELD
}

/// 量化后的缓存键：字段未变化时直接复用上帧图元与载荷缓冲，实现 O(1) 零分配零重算。
#[derive(Clone, Debug, PartialEq, Eq)]
struct LiveMotionCacheKey {
    preset_id: &'static str,
    density_q: u16,
    sync_accent_color: bool,
    custom_color_rgb: Option<u32>,
    dimension: LiveMotionDimension,
    rotate_3d: bool,
    theme_kind: ThemeKind,
    accent_rgba: [u8; 4],
    opacity_q: u16,
    scrim_q: u16,
    rect_q: [i32; 4],
    time_q: i32,
    reduced_motion: bool,
}

/// 实时动效主窗口背景层的帧调度策略（严格协同 `FramePacer` 与 `reduced_motion`）。
pub struct LiveMotionFrameSchedule;

impl LiveMotionFrameSchedule {
    /// 前台与失焦均保持流畅步进间隔（约 60 FPS）；失焦时由 [`LiveMotionClock`] 平滑放慢播放速度，
    /// 而非降低帧率导致观感卡顿。
    pub const ACTIVE_STEP: core::time::Duration = core::time::Duration::from_millis(16);

    /// 返回下一次离散唤醒的间隔；`None` 表示定格静态帧并停止连续重绘。
    #[must_use]
    pub const fn next_step_delay(
        reduced_motion: bool,
        anim_decorative: bool,
        window_minimized: bool,
    ) -> Option<core::time::Duration> {
        if reduced_motion || !anim_decorative || window_minimized {
            None
        } else {
            Some(Self::ACTIVE_STEP)
        }
    }
}

/// 实时动效增量相位时钟（防跳变积分）。
///
/// 采用 `phase += dt * base_speed * smoothed_factor` 进行增量积分，并对聚焦/失焦倍率做
/// 指数平滑插值（失焦时平滑过渡至 `UNFOCUSED_SPEED_FACTOR`，聚焦时平滑恢复至 `1.0`），
/// 彻底避免 `elapsed_time * current_speed` 在失焦/聚焦切换瞬间导致的画面回跳或瞬移。
#[derive(Clone, Debug)]
pub struct LiveMotionClock {
    phase_secs: f64,
    smoothed_factor: f64,
    last_elapsed_secs: Option<f64>,
}

impl Default for LiveMotionClock {
    fn default() -> Self {
        Self {
            phase_secs: 0.0,
            smoothed_factor: 1.0,
            last_elapsed_secs: None,
        }
    }
}

impl LiveMotionClock {
    /// 窗口失焦且开启 `slow_when_unfocused` 时的目标速度倍率。
    pub const UNFOCUSED_SPEED_FACTOR: f64 = 0.28;
    /// 聚焦/失焦速度倍率指数平滑衰减率（每秒）。
    pub const FACTOR_DECAY_RATE: f64 = 4.5;
    /// 单步最大积分 `dt`（防止休眠/断点唤醒时相位暴跳）。
    pub const MAX_DT_SECS: f64 = 0.1;

    /// 当前累计的平滑相位时间（秒）。
    #[must_use]
    pub const fn phase_secs(&self) -> f64 {
        self.phase_secs
    }

    /// 当前平滑过渡后的聚焦/失焦速度倍率（`0.28..=1.0`）。
    #[must_use]
    pub const fn smoothed_factor(&self) -> f64 {
        self.smoothed_factor
    }

    /// 推进相位并返回当前用于渲染的平滑相位时间（已包含用户 `speed` 倍率）。
    pub fn advance(
        &mut self,
        elapsed_secs: f64,
        base_speed: f32,
        slow_when_unfocused: bool,
        window_focused: bool,
        reduced_motion: bool,
        anim_decorative: bool,
    ) -> f64 {
        let now = if elapsed_secs.is_finite() {
            elapsed_secs.max(0.0)
        } else {
            0.0
        };
        let dt = match self.last_elapsed_secs {
            Some(prev) => (now - prev).clamp(0.0, Self::MAX_DT_SECS),
            None => 0.0,
        };
        self.last_elapsed_secs = Some(now);

        if reduced_motion || !anim_decorative {
            return 0.0;
        }

        let target_factor = if slow_when_unfocused && !window_focused {
            Self::UNFOCUSED_SPEED_FACTOR
        } else {
            1.0
        };
        if dt > 0.0 {
            let alpha = 1.0 - (-dt * Self::FACTOR_DECAY_RATE).exp();
            self.smoothed_factor += (target_factor - self.smoothed_factor) * alpha;
            let clamped_speed = if base_speed.is_finite() {
                f64::from(base_speed.clamp(
                    unbound_theme::MIN_LIVE_MOTION_SPEED,
                    unbound_theme::MAX_LIVE_MOTION_SPEED,
                ))
            } else {
                1.0
            };
            self.phase_secs += dt * clamped_speed * self.smoothed_factor;
        }
        self.phase_secs
    }
}

/// 主窗口「实时动效」背景层的零拷贝复用缓存。
///
/// 内部预分配并复用 `primitives` / `payloads` 缓冲，避免每帧堆分配；
/// 仅在参数、视口尺寸或量化相位变化时重新生成解析矢量场景与薄纱层。
#[derive(Clone, Debug, Default)]
pub struct LiveMotionLayerCache {
    primitives: Vec<GpuPrimitiveInstance>,
    payloads: Vec<GpuPayload>,
    last_key: Option<LiveMotionCacheKey>,
    rebuild_count: u64,
}

impl LiveMotionLayerCache {
    /// 创建带预留容量的空缓存，避免首帧与切换档位时频繁扩容。
    #[must_use]
    pub fn with_default_capacity() -> Self {
        Self {
            primitives: Vec::with_capacity(96),
            payloads: Vec::with_capacity(96),
            last_key: None,
            rebuild_count: 0,
        }
    }

    /// 累计实际重建场景的次数（用于测试与遥测验证缓存命中）。
    #[must_use]
    pub const fn rebuild_count(&self) -> u64 {
        self.rebuild_count
    }

    /// 释放缓存内容并重置键（保留堆容量）。
    pub fn clear(&mut self) {
        self.primitives.clear();
        self.payloads.clear();
        self.last_key = None;
    }

    /// 更新并在必要时重建主窗口背景层（含 `opacity` 与可读性薄纱 `scrim`）。
    ///
    /// - `phase_secs` 应来自 [`LiveMotionClock::advance`]，已内含速率与失焦平滑放慢倍率，
    ///   避免在渲染层二次乘以 `speed` 造成失焦切换跳变。
    /// - 当 `reduced_motion == true` 或 `!anim_decorative` 时，相位强制冻结为 `0.0`。
    /// - 命中缓存键时直接返回借用切片，CPU 开销为 O(1) 且零堆分配。
    #[expect(
        clippy::too_many_arguments,
        reason = "explicit frame parameters avoid heap-allocated request structs on hot path"
    )]
    pub fn update_and_get(
        &mut self,
        rect: Rect,
        theme_kind: ThemeKind,
        accent_rgba: [u8; 4],
        settings: &LiveMotionSettings,
        phase_secs: f64,
        opacity: f32,
        scrim_strength: f32,
        z_base: u16,
        reduced_motion: bool,
        anim_decorative: bool,
    ) -> (&[GpuPrimitiveInstance], &[GpuPayload]) {
        let clamped_opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let clamped_scrim = if scrim_strength.is_finite() {
            scrim_strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if rect.width() <= 0.0 || rect.height() <= 0.0 || clamped_opacity <= 0.001 {
            self.clear();
            return (&[], &[]);
        }

        let freeze = reduced_motion || !anim_decorative;
        let renderer = resolve_live_motion_renderer(&settings.preset_id);
        let eff_dim = settings.effective_dimension();
        let eff_rot = settings.effective_rotate_3d();
        // 统一 60Hz 量化相位（失焦放慢速度由 LiveMotionClock 的增量积分平滑控制）。
        let time_q = if freeze {
            0
        } else {
            (phase_secs.max(0.0) * 60.0).floor() as i32
        };
        let key = LiveMotionCacheKey {
            preset_id: renderer.preset_id(),
            density_q: (settings.clamped_density() * 100.0).round() as u16,
            sync_accent_color: settings.sync_accent_color,
            custom_color_rgb: settings.custom_color_rgb,
            dimension: eff_dim,
            rotate_3d: eff_rot,
            theme_kind,
            accent_rgba,
            opacity_q: (clamped_opacity * 1000.0).round() as u16,
            scrim_q: (clamped_scrim * 1000.0).round() as u16,
            rect_q: [
                rect.origin.x.round() as i32,
                rect.origin.y.round() as i32,
                rect.size.x.round() as i32,
                rect.size.y.round() as i32,
            ],
            time_q,
            reduced_motion: freeze,
        };

        if self.last_key.as_ref() == Some(&key) {
            return (&self.primitives, &self.payloads);
        }

        self.primitives.clear();
        self.payloads.clear();

        let render_phase = if freeze {
            0.0
        } else {
            (time_q as f64 / 60.0) as f32
        };
        // 相位已包含 speed 与失焦平滑倍率，此处临时将 speed 设为 1.0 避免二次相乘。
        let unit_speed_settings = LiveMotionSettings {
            speed: 1.0,
            ..settings.clone()
        };
        let ctx = LiveMotionRenderContext {
            rect,
            theme_kind,
            accent_rgba,
            settings: &unit_speed_settings,
            time_secs: render_phase,
            opacity: clamped_opacity,
            z_base,
            reduced_motion: freeze,
            is_preview: false,
        };
        renderer.emit_scene(&ctx, &mut self.primitives, &mut self.payloads);

        // 双层叠加可读性薄纱（scrim）：置于实时动效之上、业务 UI 之下。
        if clamped_scrim > 0.001 {
            let scrim_rgb = match theme_kind {
                ThemeKind::Light => [244, 246, 250],
                ThemeKind::Dark | ThemeKind::HighContrast => [14, 17, 23],
            };
            let scrim_alpha = clamped_scrim * clamped_opacity * 0.65;
            push_rect_rgba(
                rect,
                0.0,
                [scrim_rgb[0], scrim_rgb[1], scrim_rgb[2], 255],
                scrim_alpha,
                z_base.saturating_add(1),
                &mut self.primitives,
                &mut self.payloads,
            );
        }

        self.last_key = Some(key);
        self.rebuild_count = self.rebuild_count.saturating_add(1);
        (&self.primitives, &self.payloads)
    }
}

/// 将 [`LiveMotionSettings`]、时钟相位与主题参数编码为 48 字节 Vulkan [`unbound_gpu::LiveMotionPushConstants`]。
///
/// 供主窗口渲染管线直接提交全屏程序化片元着色器 Pass（零顶点缓冲、零描述符集、零每帧缓冲分配）。
#[must_use]
#[expect(clippy::too_many_arguments)]
pub fn build_live_motion_push_constants(
    resolution: [f32; 2],
    phase_secs: f32,
    opacity: f32,
    scrim: f32,
    theme_kind: ThemeKind,
    accent_rgba: [u8; 4],
    settings: &LiveMotionSettings,
    reduced_motion: bool,
) -> unbound_gpu::LiveMotionPushConstants {
    let preset_id =
        unbound_gpu::LiveMotionPushConstants::preset_index(settings.normalized_preset_id());
    let density = settings.clamped_density();
    let custom_rgb = settings
        .custom_color_rgb
        .filter(|_| !settings.sync_accent_color);
    let effective_accent_rgb = if let Some(rgb) = custom_rgb {
        [
            f32::from(((rgb >> 16) & 0xFF) as u8) / 255.0,
            f32::from(((rgb >> 8) & 0xFF) as u8) / 255.0,
            f32::from((rgb & 0xFF) as u8) / 255.0,
        ]
    } else {
        [
            f32::from(accent_rgba[0]) / 255.0,
            f32::from(accent_rgba[1]) / 255.0,
            f32::from(accent_rgba[2]) / 255.0,
        ]
    };
    let mut flags = 0u32;
    if matches!(theme_kind, ThemeKind::Dark | ThemeKind::HighContrast) {
        flags |= unbound_gpu::LIVE_MOTION_FLAG_DARK;
    }
    if theme_kind == ThemeKind::HighContrast {
        flags |= unbound_gpu::LIVE_MOTION_FLAG_HIGH_CONTRAST;
    }
    if settings.effective_dimension() == LiveMotionDimension::Dim3D {
        flags |= unbound_gpu::LIVE_MOTION_FLAG_3D;
        if settings.effective_rotate_3d() {
            flags |= unbound_gpu::LIVE_MOTION_FLAG_ROTATE_3D;
        }
    }
    if settings.sync_accent_color || custom_rgb.is_some() {
        flags |= unbound_gpu::LIVE_MOTION_FLAG_SYNC_ACCENT;
    }
    let phase = if reduced_motion || !phase_secs.is_finite() {
        0.0
    } else {
        phase_secs
    };
    unbound_gpu::LiveMotionPushConstants {
        resolution: [resolution[0].max(1.0), resolution[1].max(1.0)],
        phase,
        opacity: opacity.clamp(0.0, 1.0),
        scrim: scrim.clamp(0.0, 1.0),
        preset_id,
        density,
        reserved: 0,
        accent_rgb: effective_accent_rgb,
        flags,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_theme::LIVE_MOTION_PRESET_IDS;

    #[test]
    fn all_ten_presets_emit_bounded_analytic_primitives_and_respect_2d_rotation_gate() {
        let rect = Rect::new(0.0, 0.0, 320.0, 180.0);
        for &id in &LIVE_MOTION_PRESET_IDS {
            let renderer = resolve_live_motion_renderer(id);
            assert_eq!(renderer.preset_id(), id);

            // 2D 模式下即使 rotate_3d=true 也必须强制不旋转。
            let s_2d_rot = LiveMotionSettings {
                preset_id: id.to_owned(),
                dimension: LiveMotionDimension::Dim2D,
                rotate_3d: true,
                density: 1.0,
                ..Default::default()
            };
            let s_2d_no_rot = LiveMotionSettings {
                rotate_3d: false,
                ..s_2d_rot.clone()
            };
            assert!(!s_2d_rot.effective_rotate_3d());

            let ctx_a = LiveMotionRenderContext {
                rect,
                theme_kind: ThemeKind::Dark,
                accent_rgba: [0, 120, 212, 255],
                settings: &s_2d_rot,
                time_secs: 2.5,
                opacity: 0.75,
                z_base: 1,
                reduced_motion: false,
                is_preview: false,
            };
            let ctx_b = LiveMotionRenderContext {
                settings: &s_2d_no_rot,
                ..ctx_a
            };
            let (mut pa, mut pya) = (Vec::new(), Vec::new());
            let (mut pb, mut pyb) = (Vec::new(), Vec::new());
            renderer.emit_scene(&ctx_a, &mut pa, &mut pya);
            renderer.emit_scene(&ctx_b, &mut pb, &mut pyb);
            assert!(!pa.is_empty(), "preset {id} must emit primitives");
            assert_eq!(pa.len(), pb.len());
            assert_eq!(pya.len(), pyb.len());
            for (a, b) in pya.iter().zip(pyb.iter()) {
                assert_eq!(a.p0, b.p0, "preset {id} rotated while in 2D mode");
            }
        }
    }

    #[test]
    fn placeholder_migrates_to_vector_field() {
        let renderer = resolve_live_motion_renderer("placeholder");
        assert_eq!(renderer.preset_id(), "vector_field");
        assert!(renderer.supports_3d());
    }

    #[test]
    fn cache_reuses_buffers_and_caps_ultradense_primitives_across_all_presets() {
        let rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let mut cache = LiveMotionLayerCache::with_default_capacity();
        for &id in &LIVE_MOTION_PRESET_IDS {
            let settings = LiveMotionSettings {
                preset_id: id.to_owned(),
                density: 1.38,
                ..Default::default()
            };
            let (p1, py1) = cache.update_and_get(
                rect,
                ThemeKind::Dark,
                [0, 120, 212, 255],
                &settings,
                1.0,
                0.8,
                0.35,
                0,
                false,
                true,
            );
            assert!(
                !p1.is_empty(),
                "preset {id} produced empty UltraDense scene"
            );
            assert!(
                p1.len() <= 160,
                "preset {id} exceeded UltraDense primitive budget: {}",
                p1.len()
            );
            for prim in p1 {
                if crate::WidgetOutput::primitive_uses_payload(prim) {
                    assert!((prim.extra_payload_idx as usize) < py1.len());
                }
            }
            let p1_len = p1.len();
            let rebuilds_after_first = cache.rebuild_count();
            // 相同量化帧再次查询必须命中缓存且零重建。
            let (p2, _) = cache.update_and_get(
                rect,
                ThemeKind::Dark,
                [0, 120, 212, 255],
                &settings,
                1.001,
                0.8,
                0.35,
                0,
                false,
                true,
            );
            let p2_len = p2.len();
            assert_eq!(cache.rebuild_count(), rebuilds_after_first);
            assert_eq!(p2_len, p1_len);
        }
    }

    #[test]
    fn neural_topology_cpu_fallback_scales_past_legacy_clamp() {
        let rect = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let renderer = resolve_live_motion_renderer("neural_topology");
        let emit_len = |density: f32| {
            let settings = LiveMotionSettings {
                preset_id: "neural_topology".to_owned(),
                density,
                ..Default::default()
            };
            let ctx = LiveMotionRenderContext {
                rect,
                theme_kind: ThemeKind::Dark,
                accent_rgba: [0, 120, 212, 255],
                settings: &settings,
                time_secs: 1.0,
                opacity: 0.8,
                z_base: 0,
                reduced_motion: false,
                is_preview: false,
            };
            let (mut prims, mut payloads) = (Vec::new(), Vec::new());
            renderer.emit_scene(&ctx, &mut prims, &mut payloads);
            prims.len()
        };
        let d_legacy_max = emit_len(1.38);
        let d_high = emit_len(2.5);
        assert!(
            d_high > d_legacy_max,
            "expected density 2.5 ({d_high}) > 1.38 ({d_legacy_max}) after removing hard clamp"
        );
    }

    #[test]
    fn push_constants_uses_continuous_density_and_custom_color_override() {
        let base_settings = LiveMotionSettings {
            preset_id: "neural_topology".to_owned(),
            density: 2.25,
            sync_accent_color: false,
            custom_color_rgb: Some(0x33_66_CC),
            ..Default::default()
        };
        let pc = build_live_motion_push_constants(
            [1920.0, 1080.0],
            3.0,
            0.8,
            0.2,
            ThemeKind::Dark,
            [255, 0, 0, 255],
            &base_settings,
            false,
        );
        assert!((pc.density - 2.25).abs() < 1e-6);
        assert_eq!(pc.reserved, 0);
        assert_eq!(pc.preset_id, 1);
        assert!((pc.accent_rgb[0] - (0x33 as f32 / 255.0)).abs() < 1e-5);
        assert!((pc.accent_rgb[1] - (0x66 as f32 / 255.0)).abs() < 1e-5);
        assert!((pc.accent_rgb[2] - (0xCC as f32 / 255.0)).abs() < 1e-5);
        assert_ne!(pc.flags & unbound_gpu::LIVE_MOTION_FLAG_SYNC_ACCENT, 0);

        // 同步主题强调色开启时必须忽略 custom_color_rgb。
        let synced = LiveMotionSettings {
            sync_accent_color: true,
            ..base_settings
        };
        let pc_synced = build_live_motion_push_constants(
            [1920.0, 1080.0],
            3.0,
            0.8,
            0.2,
            ThemeKind::Dark,
            [255, 0, 0, 255],
            &synced,
            false,
        );
        assert!((pc_synced.accent_rgb[0] - 1.0).abs() < 1e-5);
        assert!((pc_synced.accent_rgb[1] - 0.0).abs() < 1e-5);
        assert!((pc_synced.accent_rgb[2] - 0.0).abs() < 1e-5);
    }

    #[test]
    fn frame_schedule_freezes_when_reduced_or_disabled_or_minimized() {
        assert_eq!(
            LiveMotionFrameSchedule::next_step_delay(true, true, false),
            None
        );
        assert_eq!(
            LiveMotionFrameSchedule::next_step_delay(false, false, false),
            None
        );
        assert_eq!(
            LiveMotionFrameSchedule::next_step_delay(false, true, true),
            None
        );
        assert_eq!(
            LiveMotionFrameSchedule::next_step_delay(false, true, false),
            Some(LiveMotionFrameSchedule::ACTIVE_STEP)
        );
    }

    #[test]
    fn clock_integrates_smoothly_without_jump_on_focus_transitions() {
        let mut clock = LiveMotionClock::default();
        let mut t = 0.0;
        let dt = 1.0 / 60.0;
        // 聚焦运行 1 秒。
        for _ in 0..60 {
            t += dt;
            clock.advance(t, 1.0, true, true, false, true);
        }
        let phase_before_blur = clock.phase_secs();
        assert!((clock.smoothed_factor() - 1.0).abs() < 1e-6);

        // 失焦瞬间相位必须单调递增且无回跳/瞬移。
        t += dt;
        let phase_first_blur = clock.advance(t, 1.0, true, false, false, true);
        let first_delta = phase_first_blur - phase_before_blur;
        assert!(first_delta > 0.0 && first_delta <= dt + 1e-6);

        // 继续失焦 2 秒，速度倍率应平滑收敛至约 0.28x。
        for _ in 0..120 {
            t += dt;
            let p = clock.advance(t, 1.0, true, false, false, true);
            assert!(p >= phase_before_blur);
        }
        assert!(
            (clock.smoothed_factor() - LiveMotionClock::UNFOCUSED_SPEED_FACTOR).abs() < 0.01,
            "smoothed factor did not converge: {}",
            clock.smoothed_factor()
        );

        // 关闭 slow_when_unfocused 时，失焦倍率应平滑恢复到 1.0。
        for _ in 0..120 {
            t += dt;
            clock.advance(t, 1.0, false, false, false, true);
        }
        assert!((clock.smoothed_factor() - 1.0).abs() < 0.01);

        // 减弱动态效果时必须冻结并返回 0.0。
        let frozen = clock.advance(t + dt, 1.0, true, true, true, true);
        assert_eq!(frozen, 0.0);
    }

    #[test]
    #[ignore = "manual CPU benchmark: run with --ignored --nocapture"]
    fn bench_ultradense_all_presets() {
        use std::hint::black_box;
        use std::time::Instant;

        let rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let mut cache = LiveMotionLayerCache::with_default_capacity();
        let miss_iters = 500_u32;
        let hit_iters = 5_000_u32;

        println!("preset_id,prims,payloads,miss_us_per_frame,hit_ns_per_frame");
        for &id in &LIVE_MOTION_PRESET_IDS {
            let settings = LiveMotionSettings {
                preset_id: id.to_owned(),
                density: 1.38,
                ..Default::default()
            };
            // Warm up buffer capacity.
            let (p0, py0) = cache.update_and_get(
                rect,
                ThemeKind::Dark,
                [0, 120, 212, 255],
                &settings,
                0.0,
                0.8,
                0.35,
                0,
                false,
                true,
            );
            let prims = p0.len();
            let payloads = py0.len();

            let t0 = Instant::now();
            for i in 1..=miss_iters {
                let phase = f64::from(i) / 60.0;
                let (p, _) = cache.update_and_get(
                    rect,
                    ThemeKind::Dark,
                    [0, 120, 212, 255],
                    &settings,
                    phase,
                    0.8,
                    0.35,
                    0,
                    false,
                    true,
                );
                black_box(p.len());
            }
            let miss_us = t0.elapsed().as_secs_f64() * 1e6 / f64::from(miss_iters);

            let fixed_phase = 1.0;
            let _ = cache.update_and_get(
                rect,
                ThemeKind::Dark,
                [0, 120, 212, 255],
                &settings,
                fixed_phase,
                0.8,
                0.35,
                0,
                false,
                true,
            );
            let t1 = Instant::now();
            for _ in 0..hit_iters {
                let (p, _) = cache.update_and_get(
                    rect,
                    ThemeKind::Dark,
                    [0, 120, 212, 255],
                    &settings,
                    fixed_phase,
                    0.8,
                    0.35,
                    0,
                    false,
                    true,
                );
                black_box(p.len());
            }
            let hit_ns = t1.elapsed().as_secs_f64() * 1e9 / f64::from(hit_iters);

            println!("{id},{prims},{payloads},{miss_us:.2},{hit_ns:.1}");
        }
    }
}
