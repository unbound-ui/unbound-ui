//! 轻量级 2D 批量绘制原语列表。
//!
//! 面向高频 2D 矢量图元（波形柱、刻度线、网格、折线、圆点等）提供零 Taffy 子节点开销的
//! 批量发射通道：所有命令坐标均以宿主容器 `bounds.origin` 为原点，经 [`emit_draw_list`]
//! 直接打包为 [`GpuPrimitiveInstance`] 与 [`GpuPayload`] 并可选挂载单一 AABB 裁剪节点。

use std::borrow::Cow;
use unbound_canvas::ResolvedTileDraw;
use unbound_gpu::HdrInspectorParams;
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, ExternalTextureFilter, GpuClipNode, GpuPayload, GpuPrimitiveInstance,
    GpuTransform, ImageChannelMask, PassLayer, PrimFlags, PrimType, SubElement, TRIANGLE_EDGE_AA_0,
    TRIANGLE_EDGE_AA_1, TRIANGLE_EDGE_AA_2, pack_rgba8,
};

use unbound_math::{Affine2, Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::elided_text::{ElideMode, elide_text_with_measure};
use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::surface_fill::GradientDirection;
use crate::{WidgetOutput, primitive};

/// Color source for 2D draw list commands (geometry, glyphs, and text).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Draw2dColor {
    /// Theme palette token resolved dynamically on the GPU.
    Token(Token),
    /// Direct sRGB RGBA8 color passed via `PrimFlags::DIRECT_RGBA_FILL` / `DIRECT_RGBA_BORDER`.
    Rgba([u8; 4]),
}

impl Draw2dColor {
    /// Returns `true` if this color is fully transparent and produces no visible output.
    #[must_use]
    pub const fn is_transparent(self) -> bool {
        match self {
            Self::Token(token) => token.raw() == Token::NONE.raw(),
            Self::Rgba(rgba) => rgba[3] == 0,
        }
    }
}

impl From<Token> for Draw2dColor {
    fn from(token: Token) -> Self {
        Self::Token(token)
    }
}

impl From<[u8; 4]> for Draw2dColor {
    fn from(rgba: [u8; 4]) -> Self {
        Self::Rgba(rgba)
    }
}

/// 单条 2D 批量绘制命令（坐标均相对于容器 `bounds.origin`）。
#[derive(Clone, Debug, PartialEq)]
pub enum Draw2dCommand {
    /// 直角矩形（支持填充、描边或纯描边）。
    Rect {
        rect: Rect,
        fill: Draw2dColor,
        stroke: Draw2dColor,
        stroke_width: f32,
        opacity: f32,
    },
    /// 四角独立圆角矩形（支持填充、描边或纯描边）。
    RoundedRect {
        rect: Rect,
        radii: [f32; 4],
        fill: Draw2dColor,
        stroke: Draw2dColor,
        stroke_width: f32,
        opacity: f32,
    },
    /// 单段直线（通过退化二次 Bézier 曲线解析抗锯齿渲染）。
    Line {
        start: Vec2,
        end: Vec2,
        color: Draw2dColor,
        width: f32,
        opacity: f32,
    },
    /// 折线或多边形轮廓（支持可选闭合）。
    Polyline {
        points: Vec<Vec2>,
        color: Draw2dColor,
        width: f32,
        closed: bool,
        opacity: f32,
    },
    /// 圆形（支持填充、描边或纯描边）。
    Circle {
        center: Vec2,
        radius: f32,
        fill: Draw2dColor,
        stroke: Draw2dColor,
        stroke_width: f32,
        opacity: f32,
    },
    /// 半透明任意简单多边形填充（支持凸/凹多边形与直接 sRGB RGBA8 颜色）。
    FillPolygon {
        points: Vec<Vec2>,
        color: [u8; 4],
        opacity: f32,
    },
    /// 四向自定义双色 GPU 渐变矩形。
    GradientRect {
        rect: Rect,
        direction: GradientDirection,
        start_rgba: [u8; 4],
        end_rgba: [u8; 4],
        exponent: f32,
        radii: [f32; 4],
        opacity: f32,
    },
    /// 严格像素级正方形程序化棋盘格矩形。
    CheckerboardRect {
        rect: Rect,
        cell_size: f32,
        color_a: [u8; 4],
        color_b: [u8; 4],
        origin_offset: Vec2,
        radii: [f32; 4],
        opacity: f32,
    },
    /// 任意直接 RGBA8 实心圆角矩形（经 `DIRECT_RGBA_FILL` 直传颜色通道，零额外 Taffy 子节点）。
    SolidRectRgba {
        rect: Rect,
        rgba: [u8; 4],
        radius: f32,
    },
    /// 任意直接 RGBA8 四角独立圆角实心矩形（`[TL, TR, BR, BL]`）。
    SolidRectRgbaRadii {
        rect: Rect,
        rgba: [u8; 4],
        radii: [f32; 4],
    },
    /// 外部纹理批量绘制命令（支持归一化 UV 裁切 `[u_min, v_min, u_max, v_max]`、圆角、不透明度、
    /// 可选局部 2D 仿射变换、通道隔离掩码、Alpha 开关、7 档重建采样滤波与 Halo UV 内缩标志）。
    ///
    /// 在 `unbound-app` 视图管线中传入 `ExternalTextureHandle.0` 时，运行时会在发射前自动解析为
    /// GPU Bindless 纹理槽位；直接调用 [`emit_draw_list`] 时 `handle` 作为已解析槽位索引发射。
    ExternalImage {
        rect: Rect,
        handle: u64,
        uv_rect: [f32; 4],
        radius: f32,
        opacity: f32,
        transform: Option<Affine2>,
        channel_mask: ImageChannelMask,
        enable_alpha: bool,
        filter: ExternalTextureFilter,
        halo_uv: bool,
        rotate_ccw90: bool,
        hdr_inspector: Option<HdrInspectorParams>,
    },
    /// 异步资源图集图像批量绘制命令（传入 `AssetId.0`，支持归一化 UV 裁切、圆角与不透明度）。
    ///
    /// 在 `unbound-app` 视图管线中会在发射前通过 `ImageAssetResolver` 解析为图集槽位与子区域 UV；
    /// 资源尚未就绪时自动跳过，直接调用 [`emit_draw_list`] 时亦安全忽略。
    AssetImage {
        rect: Rect,
        asset_id: u64,
        uv_rect: [f32; 4],
        radius: f32,
        opacity: f32,
    },
    /// Single glyph or symbol string rendered through the shared glyph atlas.
    ///
    /// Coordinates in `bounds` are relative to the host container's `bounds.origin`.
    /// When emitted via [`emit_draw_list_with_text`] or `unbound-app`'s `CanvasDrawList`,
    /// identical `(glyph, font_size, phase)` entries reuse a single atlas slot and batch
    /// into the existing MDI pipeline without allocating extra layout nodes.
    Glyph {
        bounds: Rect,
        glyph: String,
        font_size: f32,
        color: Draw2dColor,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
        family: Option<String>,
        opacity: f32,
    },
    /// Single-line text rendered through the shared text shaper and glyph atlas.
    ///
    /// Coordinates in `bounds` are relative to the host container's `bounds.origin`.
    /// Supports horizontal/vertical alignment inside `bounds` and optional width elision.
    Text {
        bounds: Rect,
        text: String,
        font_size: f32,
        color: Draw2dColor,
        weight: u16,
        align_x: AlignX,
        align_y: AlignY,
        elide: Option<ElideMode>,
        family: Option<String>,
        opacity: f32,
    },
}

impl Draw2dCommand {
    /// 构造默认不透明度 `1.0`、无描边的填充直角矩形命令。
    #[must_use]
    pub fn rect(rect: Rect, fill: impl Into<Draw2dColor>) -> Self {
        Self::Rect {
            rect,
            fill: fill.into(),
            stroke: Draw2dColor::Token(Token::NONE),
            stroke_width: 0.0,
            opacity: 1.0,
        }
    }

    /// 构造默认不透明度 `1.0`、无描边的填充圆角矩形命令。
    #[must_use]
    pub fn rounded_rect(rect: Rect, radii: [f32; 4], fill: impl Into<Draw2dColor>) -> Self {
        Self::RoundedRect {
            rect,
            radii,
            fill: fill.into(),
            stroke: Draw2dColor::Token(Token::NONE),
            stroke_width: 0.0,
            opacity: 1.0,
        }
    }

    /// 构造默认不透明度 `1.0` 的直线命令。
    #[must_use]
    pub fn line(start: Vec2, end: Vec2, color: impl Into<Draw2dColor>, width: f32) -> Self {
        Self::Line {
            start,
            end,
            color: color.into(),
            width,
            opacity: 1.0,
        }
    }

    /// 构造默认不透明度 `1.0` 的折线命令。
    #[must_use]
    pub fn polyline(
        points: Vec<Vec2>,
        color: impl Into<Draw2dColor>,
        width: f32,
        closed: bool,
    ) -> Self {
        Self::Polyline {
            points,
            color: color.into(),
            width,
            closed,
            opacity: 1.0,
        }
    }

    /// 构造默认不透明度 `1.0`、无描边的填充圆命令。
    #[must_use]
    pub fn circle(center: Vec2, radius: f32, fill: impl Into<Draw2dColor>) -> Self {
        Self::Circle {
            center,
            radius,
            fill: fill.into(),
            stroke: Draw2dColor::Token(Token::NONE),
            stroke_width: 0.0,
            opacity: 1.0,
        }
    }

    /// 构造默认不透明度 `1.0` 的任意多边形填充命令（支持直接 RGBA8 半透明颜色）。
    #[must_use]
    pub fn fill_polygon(points: Vec<Vec2>, color: [u8; 4]) -> Self {
        Self::FillPolygon {
            points,
            color,
            opacity: 1.0,
        }
    }

    /// 构造默认不透明度 `1.0` 的四向自定义双色渐变矩形命令。
    #[must_use]
    pub const fn gradient_rect(
        rect: Rect,
        direction: GradientDirection,
        start_rgba: [u8; 4],
        end_rgba: [u8; 4],
    ) -> Self {
        Self::GradientRect {
            rect,
            direction,
            start_rgba,
            end_rgba,
            exponent: 1.0,
            radii: [0.0; 4],
            opacity: 1.0,
        }
    }

    /// 构造默认不透明度 `1.0` 的像素级正方形程序化棋盘格矩形命令。
    #[must_use]
    pub const fn checkerboard_rect(
        rect: Rect,
        cell_size: f32,
        color_a: [u8; 4],
        color_b: [u8; 4],
    ) -> Self {
        Self::CheckerboardRect {
            rect,
            cell_size,
            color_a,
            color_b,
            origin_offset: Vec2::ZERO,
            radii: [0.0; 4],
            opacity: 1.0,
        }
    }

    /// 构造任意直接 RGBA8 实心圆角矩形命令。
    #[must_use]
    pub const fn solid_rect_rgba(rect: Rect, rgba: [u8; 4], radius: f32) -> Self {
        Self::SolidRectRgba { rect, rgba, radius }
    }

    /// 构造任意直接 RGBA8 四角独立圆角实心矩形命令（`[TL, TR, BR, BL]`）。
    #[must_use]
    pub const fn solid_rect_rgba_radii(rect: Rect, rgba: [u8; 4], radii: [f32; 4]) -> Self {
        Self::SolidRectRgbaRadii { rect, rgba, radii }
    }

    /// 构造外部纹理批量绘制命令（`uv_rect` 为 `[u_min, v_min, u_max, v_max]`）。
    #[must_use]
    pub const fn external_image(
        rect: Rect,
        handle: u64,
        uv_rect: [f32; 4],
        radius: f32,
        opacity: f32,
    ) -> Self {
        Self::ExternalImage {
            rect,
            handle,
            uv_rect,
            radius,
            opacity,
            transform: None,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            filter: ExternalTextureFilter::Bilinear,
            halo_uv: false,
            rotate_ccw90: false,
            hdr_inspector: None,
        }
    }

    /// 构造异步资源图集图像批量绘制命令（`uv_rect` 为 `[u_min, v_min, u_max, v_max]`）。
    #[must_use]
    pub const fn asset_image(
        rect: Rect,
        asset_id: u64,
        uv_rect: [f32; 4],
        radius: f32,
        opacity: f32,
    ) -> Self {
        Self::AssetImage {
            rect,
            asset_id,
            uv_rect,
            radius,
            opacity,
        }
    }

    /// Constructs a centered glyph command with default weight `400` and opacity `1.0`.
    #[must_use]
    pub fn glyph(
        bounds: Rect,
        glyph: impl Into<String>,
        font_size: f32,
        color: impl Into<Draw2dColor>,
    ) -> Self {
        Self::Glyph {
            bounds,
            glyph: glyph.into(),
            font_size,
            color: color.into(),
            weight: 400,
            align_x: AlignX::Center,
            align_y: AlignY::Middle,
            family: None,
            opacity: 1.0,
        }
    }

    /// Constructs a centered single-codepoint glyph command with default weight `400` and opacity `1.0`.
    #[must_use]
    pub fn glyph_char(
        bounds: Rect,
        codepoint: char,
        font_size: f32,
        color: impl Into<Draw2dColor>,
    ) -> Self {
        Self::glyph(bounds, codepoint.to_string(), font_size, color)
    }

    /// Constructs a single-line text command aligned `(Left, Middle)` with default weight `400` and opacity `1.0`.
    #[must_use]
    pub fn text(
        bounds: Rect,
        text: impl Into<String>,
        font_size: f32,
        color: impl Into<Draw2dColor>,
    ) -> Self {
        Self::Text {
            bounds,
            text: text.into(),
            font_size,
            color: color.into(),
            weight: 400,
            align_x: AlignX::Left,
            align_y: AlignY::Middle,
            elide: None,
            family: None,
            opacity: 1.0,
        }
    }

    /// 为矩形、圆角矩形或圆形附加描边颜色与线宽（其他命令保持不变）。
    #[must_use]
    pub fn with_stroke(mut self, stroke: impl Into<Draw2dColor>, stroke_width: f32) -> Self {
        let stroke = stroke.into();
        match &mut self {
            Self::Rect {
                stroke: s,
                stroke_width: w,
                ..
            }
            | Self::RoundedRect {
                stroke: s,
                stroke_width: w,
                ..
            }
            | Self::Circle {
                stroke: s,
                stroke_width: w,
                ..
            } => {
                *s = stroke;
                *w = stroke_width;
            }
            Self::Line { .. }
            | Self::Polyline { .. }
            | Self::FillPolygon { .. }
            | Self::GradientRect { .. }
            | Self::CheckerboardRect { .. }
            | Self::SolidRectRgba { .. }
            | Self::SolidRectRgbaRadii { .. }
            | Self::ExternalImage { .. }
            | Self::AssetImage { .. }
            | Self::Glyph { .. }
            | Self::Text { .. } => {}
        }
        self
    }

    /// 覆写当前命令的不透明度（发射时钳制到 `[0.0, 1.0]`）。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        match &mut self {
            Self::Rect { opacity: o, .. }
            | Self::RoundedRect { opacity: o, .. }
            | Self::Line { opacity: o, .. }
            | Self::Polyline { opacity: o, .. }
            | Self::Circle { opacity: o, .. }
            | Self::FillPolygon { opacity: o, .. }
            | Self::GradientRect { opacity: o, .. }
            | Self::CheckerboardRect { opacity: o, .. }
            | Self::ExternalImage { opacity: o, .. }
            | Self::AssetImage { opacity: o, .. }
            | Self::Glyph { opacity: o, .. }
            | Self::Text { opacity: o, .. } => {
                *o = opacity;
            }
            Self::SolidRectRgba { rgba, .. } | Self::SolidRectRgbaRadii { rgba, .. } => {
                let scale = if opacity.is_finite() {
                    opacity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                rgba[3] = (f32::from(rgba[3]) * scale).round().clamp(0.0, 255.0) as u8;
            }
        }
        self
    }

    /// 为 [`Self::ExternalImage`] 设置可选局部 2D 仿射变换（作用于容器局部坐标系；其他命令保持不变）。
    #[must_use]
    pub fn with_transform(mut self, transform: Affine2) -> Self {
        if let Self::ExternalImage {
            transform: slot, ..
        } = &mut self
        {
            *slot = Some(transform);
        }
        self
    }

    /// 为 [`Self::ExternalImage`] 设置绕矩形中心的顺时针旋转（弧度）与水平/垂直镜像。
    #[must_use]
    pub fn with_rotation_flip(mut self, rotation: f32, flip_x: bool, flip_y: bool) -> Self {
        if let Self::ExternalImage {
            rect,
            transform: slot,
            ..
        } = &mut self
        {
            let angle = if rotation.is_finite() { rotation } else { 0.0 };
            if angle.abs() > 1e-6 || flip_x || flip_y {
                let scale = Vec2::new(
                    if flip_x { -1.0 } else { 1.0 },
                    if flip_y { -1.0 } else { 1.0 },
                );
                *slot = Some(Affine2::around(rect.center(), scale, angle, Vec2::ZERO));
            } else {
                *slot = None;
            }
        }
        self
    }

    /// 为 [`Self::ExternalImage`] 设置 RGBA 通道隔离掩码。
    #[must_use]
    pub fn with_channel_mask(mut self, channel_mask: ImageChannelMask) -> Self {
        if let Self::ExternalImage {
            channel_mask: slot, ..
        } = &mut self
        {
            *slot = channel_mask;
        }
        self
    }

    /// 为 [`Self::ExternalImage`] 设置是否启用源纹理 Alpha 混合。
    #[must_use]
    pub fn with_enable_alpha(mut self, enable_alpha: bool) -> Self {
        if let Self::ExternalImage {
            enable_alpha: slot, ..
        } = &mut self
        {
            *slot = enable_alpha;
        }
        self
    }

    /// 为 [`Self::ExternalImage`] 设置 7 档采样重建滤波模式。
    #[must_use]
    pub fn with_filter(mut self, filter: ExternalTextureFilter) -> Self {
        if let Self::ExternalImage { filter: slot, .. } = &mut self {
            *slot = filter;
        }
        self
    }

    /// 为 [`Self::ExternalImage`] 设置 Halo UV 内缩标志（启用时允许高阶重建核采样至物理 Halo 区）。
    #[must_use]
    pub fn with_halo_uv(mut self, halo_uv: bool) -> Self {
        if let Self::ExternalImage { halo_uv: slot, .. } = &mut self {
            *slot = halo_uv;
        }
        self
    }

    /// 为 [`Self::ExternalImage`] 设置逆时针 90° UV 还原标志（用于顺时针 90° 预旋转纹理）。
    #[must_use]
    pub fn with_rotate_ccw90(mut self, rotate_ccw90: bool) -> Self {
        if let Self::ExternalImage {
            rotate_ccw90: slot, ..
        } = &mut self
        {
            *slot = rotate_ccw90;
        }
        self
    }

    /// 为 [`Self::ExternalImage`] 设置 64B 扩展 HDR 检视参数。
    #[must_use]
    pub fn with_hdr_inspector(mut self, params: HdrInspectorParams) -> Self {
        if let Self::ExternalImage {
            hdr_inspector: slot,
            ..
        } = &mut self
        {
            *slot = Some(params);
        }
        self
    }

    /// 为 [`Self::ExternalImage`] 设置可选 64B 扩展 HDR 检视参数（传入 `None` 关闭扩展检视）。
    #[must_use]
    pub fn hdr_inspector(mut self, params: Option<HdrInspectorParams>) -> Self {
        if let Self::ExternalImage {
            hdr_inspector: slot,
            ..
        } = &mut self
        {
            *slot = params;
        }
        self
    }

    /// Sets horizontal and vertical alignment for [`Self::Glyph`] and [`Self::Text`] commands.
    #[must_use]
    pub fn with_align(mut self, align_x: AlignX, align_y: AlignY) -> Self {
        match &mut self {
            Self::Glyph {
                align_x: ax,
                align_y: ay,
                ..
            }
            | Self::Text {
                align_x: ax,
                align_y: ay,
                ..
            } => {
                *ax = align_x;
                *ay = align_y;
            }
            _ => {}
        }
        self
    }

    /// Sets font weight for [`Self::Glyph`] and [`Self::Text`] commands.
    #[must_use]
    pub fn with_weight(mut self, weight: u16) -> Self {
        match &mut self {
            Self::Glyph { weight: w, .. } | Self::Text { weight: w, .. } => {
                *w = weight;
            }
            _ => {}
        }
        self
    }

    /// Sets optional width elision mode for [`Self::Text`] commands.
    #[must_use]
    pub fn with_elide(mut self, elide: Option<ElideMode>) -> Self {
        if let Self::Text { elide: slot, .. } = &mut self {
            *slot = elide;
        }
        self
    }

    /// Sets an explicit font family override for [`Self::Glyph`] and [`Self::Text`] commands.
    #[must_use]
    pub fn with_font_family(mut self, family: impl Into<String>) -> Self {
        match &mut self {
            Self::Glyph { family: slot, .. } | Self::Text { family: slot, .. } => {
                *slot = Some(family.into());
            }
            _ => {}
        }
        self
    }
}

/// 画布瓦片直通层的纹理来源。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CanvasTileTexture {
    /// 外部托管纹理句柄（`ExternalTextureHandle.0`；在纯控件层直接作为 GPU 槽位索引）。
    External(u64),
    /// 异步资源图集句柄（`AssetId.0`；在 `unbound-app` 运行时解析为图集页与子区域 UV）。
    Asset(u64),
    /// 已绑定的 GPU Bindless 纹理槽位索引（如 `TileAtlasPool` 返回的 `bindless_slot`），
    /// 直接透传给渲染管线而无需二次句柄解析。
    BindlessSlot(u32),
}

/// 单张画布瓦片的直通绘制描述符（ADR-0020 / ADR-0063）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CanvasTileDraw {
    /// 瓦片纹理来源（外部托管纹理或异步资源图集）。
    pub texture: CanvasTileTexture,
    /// 瓦片在宿主容器局部坐标系（或世界坐标系）中的目标矩形。
    pub rect: Rect,
    /// 归一化采样 UV 矩形 `[u_min, v_min, u_max, v_max]`（通常已包含 Halo 内缩或祖先回退子区）。
    pub uv_rect: [f32; 4],
    /// 是否启用 Halo UV 内缩标志（默认 `true`）。
    pub halo_uv: bool,
    /// 可选局部 2D 仿射变换（旋转或镜像）；`None` 表示单位变换。
    pub transform: Option<Affine2>,
    /// 7 档采样重建滤波模式（默认 [`ExternalTextureFilter::Bilinear`]）。
    pub filter: ExternalTextureFilter,
    /// RGBA 通道隔离掩码（默认 [`ImageChannelMask::Rgba`]）。
    pub channel_mask: ImageChannelMask,
    /// 是否启用源纹理 Alpha 混合（默认 `true`）。
    pub enable_alpha: bool,
    /// 瓦片不透明度（`0.0..=1.0`，默认 `1.0`）。
    pub opacity: f32,
    /// 是否由粗级祖先瓦片回退或处于过期加载状态。
    pub is_fallback: bool,
    /// 可选过期/加载中半透明暗罩 RGBA8（`Some(rgba)` 且 `rgba[3] > 0` 时在瓦片上方叠加一层同变换暗罩）。
    pub stale_dim_rgba: Option<[u8; 4]>,
}

impl CanvasTileDraw {
    /// 构造指向外部纹理句柄的瓦片绘制描述符（默认启用 `halo_uv = true`）。
    #[must_use]
    pub const fn external(handle: u64, rect: Rect, uv_rect: [f32; 4]) -> Self {
        Self {
            texture: CanvasTileTexture::External(handle),
            rect,
            uv_rect,
            halo_uv: true,
            transform: None,
            filter: ExternalTextureFilter::Bilinear,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            opacity: 1.0,
            is_fallback: false,
            stale_dim_rgba: None,
        }
    }

    /// 构造指向异步资源图集 `AssetId` 的瓦片绘制描述符（默认 `halo_uv = false`）。
    #[must_use]
    pub const fn asset(asset_id: u64, rect: Rect, uv_rect: [f32; 4]) -> Self {
        Self {
            texture: CanvasTileTexture::Asset(asset_id),
            rect,
            uv_rect,
            halo_uv: false,
            transform: None,
            filter: ExternalTextureFilter::Bilinear,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            opacity: 1.0,
            is_fallback: false,
            stale_dim_rgba: None,
        }
    }

    /// 构造直接指向已绑定 GPU Bindless 槽位的瓦片绘制描述符（默认 `halo_uv = false`）。
    #[must_use]
    pub const fn bindless_slot(slot: u32, rect: Rect, uv_rect: [f32; 4]) -> Self {
        Self {
            texture: CanvasTileTexture::BindlessSlot(slot),
            rect,
            uv_rect,
            halo_uv: false,
            transform: None,
            filter: ExternalTextureFilter::Bilinear,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            opacity: 1.0,
            is_fallback: false,
            stale_dim_rgba: None,
        }
    }

    /// 直接从 [`unbound_canvas::ResolvedTileDraw`] 与纹理来源构造瓦片绘制描述符。
    #[must_use]
    pub fn from_resolved(resolved: &ResolvedTileDraw, texture: CanvasTileTexture) -> Self {
        let uv_max = resolved.sample_uv.max();
        Self {
            texture,
            rect: resolved.target_world_rect,
            uv_rect: [
                resolved.sample_uv.origin.x,
                resolved.sample_uv.origin.y,
                uv_max.x,
                uv_max.y,
            ],
            halo_uv: matches!(texture, CanvasTileTexture::External(_)),
            transform: None,
            filter: ExternalTextureFilter::Bilinear,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            opacity: 1.0,
            is_fallback: resolved.is_fallback,
            stale_dim_rgba: None,
        }
    }

    /// 设置可选局部 2D 仿射变换。
    #[must_use]
    pub const fn with_transform(mut self, transform: Affine2) -> Self {
        self.transform = Some(transform);
        self
    }

    /// 设置绕瓦片矩形中心的旋转（弧度）与水平/垂直镜像。
    #[must_use]
    pub fn with_rotation_flip(mut self, rotation: f32, flip_x: bool, flip_y: bool) -> Self {
        let angle = if rotation.is_finite() { rotation } else { 0.0 };
        if angle.abs() > 1e-6 || flip_x || flip_y {
            let scale = Vec2::new(
                if flip_x { -1.0 } else { 1.0 },
                if flip_y { -1.0 } else { 1.0 },
            );
            self.transform = Some(Affine2::around(
                self.rect.center(),
                scale,
                angle,
                Vec2::ZERO,
            ));
        } else {
            self.transform = None;
        }
        self
    }

    /// 设置 7 档采样重建滤波模式。
    #[must_use]
    pub const fn with_filter(mut self, filter: ExternalTextureFilter) -> Self {
        self.filter = filter;
        self
    }

    /// 设置 RGBA 通道隔离掩码。
    #[must_use]
    pub const fn with_channel_mask(mut self, channel_mask: ImageChannelMask) -> Self {
        self.channel_mask = channel_mask;
        self
    }

    /// 设置是否启用源纹理 Alpha 混合。
    #[must_use]
    pub const fn with_enable_alpha(mut self, enable_alpha: bool) -> Self {
        self.enable_alpha = enable_alpha;
        self
    }

    /// 设置瓦片不透明度（发射时钳制到 `0.0..=1.0`）。
    #[must_use]
    pub const fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    /// 设置是否启用 Halo UV 内缩标志。
    #[must_use]
    pub const fn with_halo_uv(mut self, halo_uv: bool) -> Self {
        self.halo_uv = halo_uv;
        self
    }

    /// 标记当前瓦片是否为粗级回退/过期占位瓦片。
    #[must_use]
    pub const fn with_fallback(mut self, is_fallback: bool) -> Self {
        self.is_fallback = is_fallback;
        self
    }

    /// 为当前瓦片显式附加过期/加载中半透明暗罩 RGBA8。
    #[must_use]
    pub const fn with_stale_dim(mut self, rgba: [u8; 4]) -> Self {
        self.stale_dim_rgba = Some(rgba);
        self
    }

    /// 仅当 `is_fallback == true` 时附加过期/加载中半透明暗罩 RGBA8。
    #[must_use]
    pub const fn with_fallback_dim(mut self, rgba: [u8; 4]) -> Self {
        if self.is_fallback {
            self.stale_dim_rgba = Some(rgba);
        }
        self
    }
}

/// 轻量级 2D 批量绘制列表描述（支持显式路由至 [`PassLayer::Canvas`] 与世界 chunk 原点）。
#[derive(Clone, Debug, PartialEq)]
pub struct Draw2dListDesc {
    pub commands: Vec<Draw2dCommand>,
    pub bounds_hint: Option<Vec2>,
    pub clip: bool,
    pub pass_layer: PassLayer,
    pub chunk_id: [i32; 2],
    /// 可选显式相对深度偏移（为 `None` 时沿用容器层级默认 `depth_z`）。
    pub z: Option<u16>,
}

impl Default for Draw2dListDesc {
    fn default() -> Self {
        Self {
            commands: Vec::new(),
            bounds_hint: None,
            clip: true,
            pass_layer: PassLayer::Ui,
            chunk_id: [0, 0],
            z: None,
        }
    }
}

impl Draw2dListDesc {
    /// 构造默认归属 [`PassLayer::Ui`] 的 2D 绘制列表描述。
    #[must_use]
    pub fn new(commands: Vec<Draw2dCommand>) -> Self {
        Self {
            commands,
            ..Self::default()
        }
    }

    /// 构造直接归属 [`PassLayer::Canvas`] 世界空间通道的 2D 绘制列表描述（默认关闭 UI 容器裁剪）。
    #[must_use]
    pub fn canvas(commands: Vec<Draw2dCommand>) -> Self {
        Self {
            commands,
            bounds_hint: None,
            clip: false,
            pass_layer: PassLayer::Canvas,
            chunk_id: [0, 0],
            z: None,
        }
    }

    #[must_use]
    pub const fn with_bounds_hint(mut self, bounds_hint: Option<Vec2>) -> Self {
        self.bounds_hint = bounds_hint;
        self
    }

    #[must_use]
    pub const fn with_clip(mut self, clip: bool) -> Self {
        self.clip = clip;
        self
    }

    #[must_use]
    pub const fn with_pass_layer(mut self, pass_layer: PassLayer) -> Self {
        self.pass_layer = pass_layer;
        if matches!(pass_layer, PassLayer::Canvas) {
            self.clip = false;
        }
        self
    }

    #[must_use]
    pub const fn with_chunk_id(mut self, chunk_id: [i32; 2]) -> Self {
        self.chunk_id = chunk_id;
        self
    }

    /// 显式指定相对当前堆叠上下文 `z_base` 的深度偏移。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = Some(z);
        self
    }
}

/// 零 Taffy 节点的画布瓦片直通层描述（支持显式路由至 [`PassLayer::Canvas`] 与世界 chunk 原点）。
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasTileLayerDesc {
    pub tiles: Vec<CanvasTileDraw>,
    pub clip: bool,
    pub pass_layer: PassLayer,
    pub chunk_id: [i32; 2],
    /// 可选显式相对深度偏移（为 `None` 时沿用容器层级默认 `depth_z`）。
    pub z: Option<u16>,
}

impl Default for CanvasTileLayerDesc {
    fn default() -> Self {
        Self {
            tiles: Vec::new(),
            clip: true,
            pass_layer: PassLayer::Ui,
            chunk_id: [0, 0],
            z: None,
        }
    }
}

impl CanvasTileLayerDesc {
    /// 构造默认归属 [`PassLayer::Ui`] 的瓦片直通层描述。
    #[must_use]
    pub fn new(tiles: Vec<CanvasTileDraw>) -> Self {
        Self {
            tiles,
            ..Self::default()
        }
    }

    /// 构造直接归属 [`PassLayer::Canvas`] 世界空间通道的瓦片直通层描述（默认关闭 UI 容器裁剪）。
    #[must_use]
    pub fn canvas(tiles: Vec<CanvasTileDraw>) -> Self {
        Self {
            tiles,
            clip: false,
            pass_layer: PassLayer::Canvas,
            chunk_id: [0, 0],
            z: None,
        }
    }

    #[must_use]
    pub const fn with_clip(mut self, clip: bool) -> Self {
        self.clip = clip;
        self
    }

    #[must_use]
    pub const fn with_pass_layer(mut self, pass_layer: PassLayer) -> Self {
        self.pass_layer = pass_layer;
        if matches!(pass_layer, PassLayer::Canvas) {
            self.clip = false;
        }
        self
    }

    #[must_use]
    pub const fn with_chunk_id(mut self, chunk_id: [i32; 2]) -> Self {
        self.chunk_id = chunk_id;
        self
    }

    /// 显式指定相对当前堆叠上下文 `z_base` 的深度偏移。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = Some(z);
        self
    }
}

/// 将 2D 绘制命令批次发射到指定渲染通道与 chunk 原点的 [`WidgetOutput`]。
#[must_use]
pub fn emit_draw_list_in_layer(
    bounds: Rect,
    commands: &[Draw2dCommand],
    z_base: u16,
    clip: bool,
    pass_layer: PassLayer,
    chunk_id: [i32; 2],
) -> WidgetOutput {
    let mut output = emit_draw_list(bounds, commands, z_base, clip);
    output.pass_layer = pass_layer;
    if chunk_id != [0, 0] {
        for prim in &mut output.primitives {
            prim.chunk_id = chunk_id;
        }
    }
    output
}

/// Emits a 2D draw list into the specified pass layer and chunk origin, shaping any
/// [`Draw2dCommand::Glyph`] and [`Draw2dCommand::Text`] commands through `text_ctx`.
#[must_use]
pub fn emit_draw_list_in_layer_with_text(
    bounds: Rect,
    commands: &[Draw2dCommand],
    z_base: u16,
    clip: bool,
    pass_layer: PassLayer,
    chunk_id: [i32; 2],
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let mut output = emit_draw_list_with_text(bounds, commands, z_base, clip, text_ctx);
    output.pass_layer = pass_layer;
    if chunk_id != [0, 0] {
        for prim in &mut output.primitives {
            prim.chunk_id = chunk_id;
        }
    }
    output
}

/// 将画布瓦片直通层批次发射到指定渲染通道与 chunk 原点的 [`WidgetOutput`]。
#[must_use]
pub fn emit_canvas_tile_layer_in_layer(
    bounds: Rect,
    tiles: &[CanvasTileDraw],
    z_base: u16,
    clip: bool,
    pass_layer: PassLayer,
    chunk_id: [i32; 2],
) -> WidgetOutput {
    let mut output = emit_canvas_tile_layer(bounds, tiles, z_base, clip);
    output.pass_layer = pass_layer;
    if chunk_id != [0, 0] {
        for prim in &mut output.primitives {
            prim.chunk_id = chunk_id;
        }
    }
    output
}

#[must_use]
pub fn emit_draw_list(
    bounds: Rect,
    commands: &[Draw2dCommand],
    z_base: u16,
    clip: bool,
) -> WidgetOutput {
    emit_draw_list_inner(bounds, commands, z_base, clip, None)
}

/// Emits a 2D draw list while shaping [`Draw2dCommand::Glyph`] and [`Draw2dCommand::Text`]
/// commands through the shared [`TextCtx`] (reusing its `TextEngine` and `GlyphCache`).
#[must_use]
pub fn emit_draw_list_with_text(
    bounds: Rect,
    commands: &[Draw2dCommand],
    z_base: u16,
    clip: bool,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    emit_draw_list_inner(bounds, commands, z_base, clip, Some(text_ctx))
}

fn emit_draw_list_inner(
    bounds: Rect,
    commands: &[Draw2dCommand],
    z_base: u16,
    clip: bool,
    mut text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    if bounds.width() <= 0.0 || bounds.height() <= 0.0 || commands.is_empty() {
        return WidgetOutput::default();
    }

    let mut output = WidgetOutput::default();
    let clip_idx = if clip {
        let min = bounds.min();
        let max = bounds.max();
        output.push_clip(GpuClipNode::from_aabb([min.x, min.y, max.x, max.y]))
    } else {
        CLIP_NONE
    };
    output.primitives.reserve(commands.len());

    let origin = bounds.origin;
    for cmd in commands {
        match cmd {
            Draw2dCommand::Rect {
                rect,
                fill,
                stroke,
                stroke_width,
                opacity,
            } => {
                if rect.width() <= 0.0 || rect.height() <= 0.0 || *opacity <= 0.0 {
                    continue;
                }
                let world_rect = Rect::new(
                    origin.x + rect.origin.x,
                    origin.y + rect.origin.y,
                    rect.width(),
                    rect.height(),
                );
                emit_box_primitive(
                    &mut output,
                    world_rect,
                    [0.0; 4],
                    *fill,
                    *stroke,
                    *stroke_width,
                    *opacity,
                    z_base,
                    clip_idx,
                );
            }
            Draw2dCommand::RoundedRect {
                rect,
                radii,
                fill,
                stroke,
                stroke_width,
                opacity,
            } => {
                if rect.width() <= 0.0 || rect.height() <= 0.0 || *opacity <= 0.0 {
                    continue;
                }
                let world_rect = Rect::new(
                    origin.x + rect.origin.x,
                    origin.y + rect.origin.y,
                    rect.width(),
                    rect.height(),
                );
                emit_box_primitive(
                    &mut output,
                    world_rect,
                    *radii,
                    *fill,
                    *stroke,
                    *stroke_width,
                    *opacity,
                    z_base,
                    clip_idx,
                );
            }
            Draw2dCommand::Circle {
                center,
                radius,
                fill,
                stroke,
                stroke_width,
                opacity,
            } => {
                if *radius <= 0.0 || *opacity <= 0.0 {
                    continue;
                }
                let diameter = *radius * 2.0;
                let world_rect = Rect::new(
                    origin.x + center.x - *radius,
                    origin.y + center.y - *radius,
                    diameter,
                    diameter,
                );
                emit_box_primitive(
                    &mut output,
                    world_rect,
                    [*radius; 4],
                    *fill,
                    *stroke,
                    *stroke_width,
                    *opacity,
                    z_base,
                    clip_idx,
                );
            }
            Draw2dCommand::Line {
                start,
                end,
                color,
                width,
                opacity,
            } => {
                emit_segment(
                    &mut output,
                    origin + *start,
                    origin + *end,
                    *color,
                    *width,
                    *opacity,
                    z_base,
                    clip_idx,
                );
            }
            Draw2dCommand::Polyline {
                points,
                color,
                width,
                closed,
                opacity,
            } => {
                if points.len() < 2 || *width <= 0.0 || color.is_transparent() || *opacity <= 0.0 {
                    continue;
                }
                for pair in points.windows(2) {
                    emit_segment(
                        &mut output,
                        origin + pair[0],
                        origin + pair[1],
                        *color,
                        *width,
                        *opacity,
                        z_base,
                        clip_idx,
                    );
                }
                if *closed && points.len() >= 3 {
                    let last = points[points.len() - 1];
                    let first = points[0];
                    emit_segment(
                        &mut output,
                        origin + last,
                        origin + first,
                        *color,
                        *width,
                        *opacity,
                        z_base,
                        clip_idx,
                    );
                }
            }
            Draw2dCommand::FillPolygon {
                points,
                color,
                opacity,
            } => {
                emit_filled_polygon(
                    &mut output,
                    origin,
                    points,
                    *color,
                    *opacity,
                    z_base,
                    clip_idx,
                );
            }
            Draw2dCommand::GradientRect {
                rect,
                direction,
                start_rgba,
                end_rgba,
                exponent,
                radii,
                opacity,
            } => {
                if rect.width() <= 0.0 || rect.height() <= 0.0 || *opacity <= 0.0 {
                    continue;
                }
                let world_rect = Rect::new(
                    origin.x + rect.origin.x,
                    origin.y + rect.origin.y,
                    rect.width(),
                    rect.height(),
                );
                let (p0, p1) = direction.normalized_endpoints();
                let exp = if exponent.is_finite() && *exponent > 0.0 {
                    *exponent
                } else {
                    1.0
                };
                let payload = match direction {
                    GradientDirection::Radial => {
                        GpuPayload::gradient_radial_rgba(p0, p1, *start_rgba, *end_rgba, exp)
                    }
                    GradientDirection::Horizontal
                    | GradientDirection::Vertical
                    | GradientDirection::Diagonal => {
                        GpuPayload::gradient_linear_rgba(p0, p1, *start_rgba, *end_rgba, exp)
                    }
                };
                let payload_idx = u32::try_from(output.payloads.len()).unwrap_or(u32::MAX);
                output.payloads.push(payload);
                let mut prim = primitive::instance(
                    world_rect,
                    *radii,
                    Token::NONE,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::RoundedRect,
                    SubElement::Background,
                    z_base,
                );
                prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
                    PrimType::RoundedRect,
                    BlendMode::Normal,
                    PrimFlags::with_sub(SubElement::Background, direction.prim_flag()).bits(),
                );
                prim.extra_payload_idx = payload_idx;
                prim.clip_idx = clip_idx;
                prim.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(z_base, opacity.clamp(0.0, 1.0));
                output.primitives.push(prim);
            }
            Draw2dCommand::CheckerboardRect {
                rect,
                cell_size,
                color_a,
                color_b,
                origin_offset,
                radii,
                opacity,
            } => {
                if rect.width() <= 0.0 || rect.height() <= 0.0 || *opacity <= 0.0 {
                    continue;
                }
                let world_rect = Rect::new(
                    origin.x + rect.origin.x,
                    origin.y + rect.origin.y,
                    rect.width(),
                    rect.height(),
                );
                let payload_idx = u32::try_from(output.payloads.len()).unwrap_or(u32::MAX);
                output.payloads.push(GpuPayload::checkerboard(
                    [origin_offset.x, origin_offset.y],
                    *cell_size,
                    *color_a,
                    *color_b,
                ));
                let mut prim = primitive::instance(
                    world_rect,
                    *radii,
                    Token::NONE,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::RoundedRect,
                    SubElement::Background,
                    z_base,
                );
                prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
                    PrimType::RoundedRect,
                    BlendMode::Normal,
                    PrimFlags::with_sub(SubElement::Background, PrimFlags::CHECKERBOARD).bits(),
                );
                prim.extra_payload_idx = payload_idx;
                prim.clip_idx = clip_idx;
                prim.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(z_base, opacity.clamp(0.0, 1.0));
                output.primitives.push(prim);
            }
            Draw2dCommand::SolidRectRgba { rect, rgba, radius } => {
                if rect.width() <= 0.0 || rect.height() <= 0.0 || rgba[3] == 0 {
                    continue;
                }
                let clamped_radius = if radius.is_finite() {
                    radius.max(0.0)
                } else {
                    0.0
                };
                let world_rect = Rect::new(
                    origin.x + rect.origin.x,
                    origin.y + rect.origin.y,
                    rect.width(),
                    rect.height(),
                );
                let mut prim = primitive::instance(
                    world_rect,
                    [clamped_radius; 4],
                    Token::NONE,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::RoundedRect,
                    SubElement::Background,
                    z_base,
                );
                prim.fill_token_or_uv = pack_rgba8(*rgba);
                prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
                    PrimType::RoundedRect,
                    BlendMode::Normal,
                    PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL).bits(),
                );
                prim.clip_idx = clip_idx;
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_base, 1.0);
                output.primitives.push(prim);
            }
            Draw2dCommand::SolidRectRgbaRadii { rect, rgba, radii } => {
                if rect.width() <= 0.0 || rect.height() <= 0.0 || rgba[3] == 0 {
                    continue;
                }
                let clamped_radii = radii.map(|r| if r.is_finite() { r.max(0.0) } else { 0.0 });
                let world_rect = Rect::new(
                    origin.x + rect.origin.x,
                    origin.y + rect.origin.y,
                    rect.width(),
                    rect.height(),
                );
                let mut prim = primitive::instance(
                    world_rect,
                    clamped_radii,
                    Token::NONE,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::RoundedRect,
                    SubElement::Background,
                    z_base,
                );
                prim.fill_token_or_uv = pack_rgba8(*rgba);
                prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
                    PrimType::RoundedRect,
                    BlendMode::Normal,
                    PrimFlags::with_sub(SubElement::Background, PrimFlags::DIRECT_RGBA_FILL).bits(),
                );
                prim.clip_idx = clip_idx;
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_base, 1.0);
                output.primitives.push(prim);
            }
            Draw2dCommand::ExternalImage {
                rect,
                handle,
                uv_rect,
                radius,
                opacity,
                transform,
                channel_mask,
                enable_alpha,
                filter,
                halo_uv,
                rotate_ccw90,
                hdr_inspector,
            } => {
                let clamped_opacity = if opacity.is_finite() {
                    opacity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if rect.width() <= 0.0 || rect.height() <= 0.0 || clamped_opacity <= 0.0 {
                    continue;
                }
                let Ok(tex_slot) = u32::try_from(*handle) else {
                    continue;
                };
                let clamped_radius = if radius.is_finite() {
                    radius.max(0.0)
                } else {
                    0.0
                };
                let [u0, v0, u1, v1] = sanitize_uv_rect(*uv_rect);
                let world_rect = Rect::new(
                    origin.x + rect.origin.x,
                    origin.y + rect.origin.y,
                    rect.width(),
                    rect.height(),
                );
                let payload_idx = u32::try_from(output.payloads.len()).unwrap_or(u32::MAX);
                let mut payload = GpuPayload::image_sampled(
                    [u0, v0],
                    [u1, v1],
                    *channel_mask,
                    *enable_alpha,
                    *filter,
                    *halo_uv,
                )
                .with_image_rotate_ccw90(*rotate_ccw90);
                if let Some(hdr) = hdr_inspector {
                    let idx = output.push_inspector_params(hdr.to_gpu_params());
                    payload = payload
                        .with_image_linear_input(!hdr.source_srgb)
                        .with_extended_inspector_idx(idx);
                }
                output.payloads.push(payload);
                let transform_idx = resolve_local_affine_to_world(origin, *transform)
                    .map_or(0, |gpu_tf| output.push_transform(gpu_tf));
                let mut prim = primitive::instance(
                    world_rect,
                    [clamped_radius; 4],
                    Token::NONE,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::Image,
                    SubElement::Content,
                    z_base,
                );
                prim.border_token_or_tex = tex_slot;
                prim.extra_payload_idx = payload_idx;
                prim.clip_idx = clip_idx;
                prim.transform_idx = transform_idx;
                prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_base, clamped_opacity);
                output.primitives.push(prim);
            }
            Draw2dCommand::AssetImage { .. } => {
                // 未经运行时解析的异步资产引用在纯控件层安全忽略。
                continue;
            }
            Draw2dCommand::Glyph {
                bounds: glyph_bounds,
                glyph,
                font_size,
                color,
                weight,
                align_x,
                align_y,
                family,
                opacity,
            } => {
                let clamped_opacity = if opacity.is_finite() {
                    opacity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if glyph.is_empty()
                    || glyph_bounds.width() <= 0.0
                    || glyph_bounds.height() <= 0.0
                    || !font_size.is_finite()
                    || *font_size <= 0.0
                    || clamped_opacity <= 0.0
                    || color.is_transparent()
                {
                    continue;
                }
                let Some(ctx) = text_ctx.as_deref_mut() else {
                    continue;
                };
                let effective_size = font_size.max(1.0);
                let world_rect = Rect::new(
                    origin.x + glyph_bounds.origin.x,
                    origin.y + glyph_bounds.origin.y,
                    glyph_bounds.width(),
                    glyph_bounds.height(),
                );
                let is_pua_symbol = glyph
                    .chars()
                    .all(|ch| ('\u{E000}'..='\u{F8FF}').contains(&ch));
                let quads = if family.is_none() && is_pua_symbol {
                    if *align_x == AlignX::Center && *align_y == AlignY::Middle && *weight == 400 {
                        ctx.shape_symbol_glyph(glyph, world_rect, effective_size)
                            .unwrap_or_else(|| {
                                ctx.shape_line_styled(
                                    glyph,
                                    world_rect,
                                    effective_size,
                                    *weight,
                                    None,
                                    *align_x,
                                    *align_y,
                                )
                            })
                    } else {
                        let sym_family = ctx.symbol_font_family().map(str::to_owned);
                        ctx.shape_line_styled(
                            glyph,
                            world_rect,
                            effective_size,
                            *weight,
                            sym_family.as_deref(),
                            *align_x,
                            *align_y,
                        )
                    }
                } else {
                    ctx.shape_line_styled(
                        glyph,
                        world_rect,
                        effective_size,
                        *weight,
                        family.as_deref(),
                        *align_x,
                        *align_y,
                    )
                };
                emit_draw_list_glyph_quads(
                    &mut output,
                    &quads,
                    *color,
                    clamped_opacity,
                    z_base,
                    clip_idx,
                );
            }
            Draw2dCommand::Text {
                bounds: text_bounds,
                text,
                font_size,
                color,
                weight,
                align_x,
                align_y,
                elide,
                family,
                opacity,
            } => {
                let clamped_opacity = if opacity.is_finite() {
                    opacity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                if text.is_empty()
                    || text_bounds.width() <= 0.0
                    || text_bounds.height() <= 0.0
                    || !font_size.is_finite()
                    || *font_size <= 0.0
                    || clamped_opacity <= 0.0
                    || color.is_transparent()
                {
                    continue;
                }
                let Some(ctx) = text_ctx.as_deref_mut() else {
                    continue;
                };
                let effective_size = font_size.max(1.0);
                let display: Cow<'_, str> = if let Some(mode) = *elide {
                    let elided =
                        elide_text_with_measure(text, text_bounds.width(), mode, |candidate| {
                            if let Some(fam) = family.as_deref() {
                                let scale = ctx.effective_raster_scale();
                                let mut style =
                                    unbound_text::TextStyle::sized(effective_size * scale);
                                style.weight = *weight;
                                style.family = Some(fam.to_owned());
                                ctx.engine.shape(candidate, &style).width / scale
                            } else {
                                ctx.measure_line(candidate, effective_size, *weight).x
                            }
                        });
                    Cow::Owned(elided.display)
                } else {
                    Cow::Borrowed(text.as_str())
                };
                if display.is_empty() {
                    continue;
                }
                let world_rect = Rect::new(
                    origin.x + text_bounds.origin.x,
                    origin.y + text_bounds.origin.y,
                    text_bounds.width(),
                    text_bounds.height(),
                );
                let quads = ctx.shape_line_styled(
                    display.as_ref(),
                    world_rect,
                    effective_size,
                    *weight,
                    family.as_deref(),
                    *align_x,
                    *align_y,
                );
                emit_draw_list_glyph_quads(
                    &mut output,
                    &quads,
                    *color,
                    clamped_opacity,
                    z_base,
                    clip_idx,
                );
            }
        }
    }

    output
}

/// Emits shaped glyph quads into `output` with draw-list clipping, opacity, and optional direct RGBA color.
fn emit_draw_list_glyph_quads(
    output: &mut WidgetOutput,
    quads: &[GlyphQuad],
    color: Draw2dColor,
    opacity: f32,
    z_base: u16,
    clip_idx: u32,
) {
    if quads.is_empty() {
        return;
    }
    let start_idx = output.primitives.len();
    let token = match color {
        Draw2dColor::Token(token) => token,
        Draw2dColor::Rgba(_) => Token::NONE,
    };
    primitive::glyphs(
        quads,
        token,
        z_base,
        &mut output.primitives,
        &mut output.payloads,
    );
    for prim in &mut output.primitives[start_idx..] {
        prim.clip_idx = clip_idx;
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_base, opacity);
        if let Draw2dColor::Rgba(rgba) = color {
            prim.fill_token_or_uv = pack_rgba8(rgba);
            prim.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
        }
    }
}

/// 将 [`CanvasTileDraw`] 瓦片直通列表直接批量发射为 [`WidgetOutput`]（零 Taffy 子节点开销）。
///
/// - 发射已解析的 [`CanvasTileTexture::External`] 与 [`CanvasTileTexture::BindlessSlot`] 槽位（未解析的 [`CanvasTileTexture::Asset`] 在纯控件层安全跳过）；
/// - 携带 `stale_dim_rgba: Some(rgba)`（且 `rgba[3] > 0`）的瓦片会在同一变换与裁剪作用域下叠加一层 `z_base + 1` 的半透明暗罩。
#[must_use]
pub fn emit_canvas_tile_layer(
    bounds: Rect,
    tiles: &[CanvasTileDraw],
    z_base: u16,
    clip: bool,
) -> WidgetOutput {
    if bounds.width() <= 0.0 || bounds.height() <= 0.0 || tiles.is_empty() {
        return WidgetOutput::default();
    }

    let mut output = WidgetOutput::default();
    let clip_idx = if clip {
        let min = bounds.min();
        let max = bounds.max();
        output.push_clip(GpuClipNode::from_aabb([min.x, min.y, max.x, max.y]))
    } else {
        CLIP_NONE
    };
    output.primitives.reserve(tiles.len());
    output.payloads.reserve(tiles.len());

    let origin = bounds.origin;
    let dim_z = z_base.saturating_add(1);
    // 瓦片图元紧密拼接：显式禁用 SDF 边缘抗锯齿（NO_AA），防止相邻瓦片在非整数屏幕边界处
    // 因双侧半透明覆盖叠乘导致覆盖率跌至 ~0.75 并透出 1px 背景缝隙。
    let tile_type_flags = GpuPrimitiveInstance::pack_type(
        PrimType::Image,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Content, PrimFlags::NO_AA).bits(),
    );
    for tile in tiles {
        let tex_slot = match tile.texture {
            CanvasTileTexture::External(handle) => {
                let Ok(slot) = u32::try_from(handle) else {
                    continue;
                };
                slot
            }
            CanvasTileTexture::BindlessSlot(slot) => slot,
            CanvasTileTexture::Asset(_) => continue,
        };
        let clamped_opacity = if tile.opacity.is_finite() {
            tile.opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if tile.rect.width() <= 0.0 || tile.rect.height() <= 0.0 || clamped_opacity <= 0.0 {
            continue;
        }
        let [u0, v0, u1, v1] = sanitize_mirrored_uv_rect(tile.uv_rect);
        let world_rect = Rect::new(
            origin.x + tile.rect.origin.x,
            origin.y + tile.rect.origin.y,
            tile.rect.width(),
            tile.rect.height(),
        );
        let payload_idx = u32::try_from(output.payloads.len()).unwrap_or(u32::MAX);
        output.payloads.push(GpuPayload::image_sampled(
            [u0, v0],
            [u1, v1],
            tile.channel_mask,
            tile.enable_alpha,
            tile.filter,
            tile.halo_uv,
        ));
        let transform_idx = resolve_local_affine_to_world(origin, tile.transform)
            .map_or(0, |gpu_tf| output.push_transform(gpu_tf));

        let mut prim = primitive::instance(
            world_rect,
            [0.0; 4],
            Token::NONE,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Image,
            SubElement::Content,
            z_base,
        );
        prim.prim_type_and_flags = tile_type_flags;
        prim.border_token_or_tex = tex_slot;
        prim.extra_payload_idx = payload_idx;
        prim.clip_idx = clip_idx;
        prim.transform_idx = transform_idx;
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_base, clamped_opacity);
        output.primitives.push(prim);

        if let Some(dim_rgba) = tile.stale_dim_rgba {
            if dim_rgba[3] > 0 {
                let mut dim = primitive::instance(
                    world_rect,
                    [0.0; 4],
                    Token::NONE,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::RoundedRect,
                    SubElement::Content,
                    dim_z,
                );
                dim.fill_token_or_uv = pack_rgba8(dim_rgba);
                dim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
                    PrimType::RoundedRect,
                    BlendMode::Normal,
                    PrimFlags::with_sub(SubElement::Content, PrimFlags::DIRECT_RGBA_FILL).bits(),
                );
                dim.clip_idx = clip_idx;
                dim.transform_idx = transform_idx;
                dim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(dim_z, clamped_opacity);
                output.primitives.push(dim);
            }
        }
    }

    output
}

#[inline]
fn sanitize_uv_rect(uv_rect: [f32; 4]) -> [f32; 4] {
    if uv_rect.iter().all(|v| v.is_finite()) {
        let min_u = uv_rect[0].clamp(0.0, 1.0);
        let min_v = uv_rect[1].clamp(0.0, 1.0);
        let max_u = uv_rect[2].clamp(0.0, 1.0).max(min_u);
        let max_v = uv_rect[3].clamp(0.0, 1.0).max(min_v);
        [min_u, min_v, max_u, max_v]
    } else {
        [0.0, 0.0, 1.0, 1.0]
    }
}

#[inline]
fn sanitize_mirrored_uv_rect(uv_rect: [f32; 4]) -> [f32; 4] {
    if uv_rect.iter().all(|v| v.is_finite()) {
        // 保留 `u0 > u1` / `v0 > v1` 反向镜像 UV（片元着色器 `min/max(p0, p1)` 原生支持），
        // 避免将周期镜像瓦片塌缩为单纹素拉伸条带。
        [
            uv_rect[0].clamp(0.0, 1.0),
            uv_rect[1].clamp(0.0, 1.0),
            uv_rect[2].clamp(0.0, 1.0),
            uv_rect[3].clamp(0.0, 1.0),
        ]
    } else {
        [0.0, 0.0, 1.0, 1.0]
    }
}

#[inline]
fn affine_is_finite(m: Affine2) -> bool {
    m.m00.is_finite()
        && m.m10.is_finite()
        && m.m01.is_finite()
        && m.m11.is_finite()
        && m.tx.is_finite()
        && m.ty.is_finite()
}

#[inline]
fn affine_is_identity(m: Affine2) -> bool {
    (m.m00 - 1.0).abs() <= 1e-6
        && m.m10.abs() <= 1e-6
        && m.m01.abs() <= 1e-6
        && (m.m11 - 1.0).abs() <= 1e-6
        && m.tx.abs() <= 1e-6
        && m.ty.abs() <= 1e-6
}

fn resolve_local_affine_to_world(origin: Vec2, transform: Option<Affine2>) -> Option<GpuTransform> {
    let local = transform?;
    if !affine_is_finite(local) || affine_is_identity(local) {
        return None;
    }
    let world = if origin.x.abs() <= 1e-6 && origin.y.abs() <= 1e-6 {
        local
    } else {
        Affine2::translation(origin)
            .then(&local)
            .then(&Affine2::translation(Vec2::new(-origin.x, -origin.y)))
    };
    Some(GpuTransform::from_affine(world))
}

#[inline]
fn apply_fill_color(prim: &mut GpuPrimitiveInstance, color: Draw2dColor) {
    match color {
        Draw2dColor::Token(token) => {
            prim.fill_token_or_uv = u32::from(token.raw());
        }
        Draw2dColor::Rgba(rgba) => {
            prim.fill_token_or_uv = pack_rgba8(rgba);
            prim.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_FILL.bits()) << 16;
        }
    }
}

#[inline]
fn apply_border_color(prim: &mut GpuPrimitiveInstance, color: Draw2dColor) {
    match color {
        Draw2dColor::Token(token) => {
            prim.border_token_or_tex = u32::from(token.raw());
        }
        Draw2dColor::Rgba(rgba) => {
            prim.border_token_or_tex = pack_rgba8(rgba);
            prim.prim_type_and_flags |= u32::from(PrimFlags::DIRECT_RGBA_BORDER.bits()) << 16;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_box_primitive(
    output: &mut WidgetOutput,
    world_rect: Rect,
    radii: [f32; 4],
    fill: Draw2dColor,
    stroke: Draw2dColor,
    stroke_width: f32,
    opacity: f32,
    z_base: u16,
    clip_idx: u32,
) {
    let clamped_opacity = opacity.clamp(0.0, 1.0);
    if !fill.is_transparent() {
        let effective_stroke = if stroke.is_transparent() {
            0.0
        } else {
            stroke_width.max(0.0)
        };
        let mut prim = primitive::instance(
            world_rect,
            radii,
            Token::NONE,
            Token::NONE,
            0.0,
            0.0,
            PrimType::RoundedRect,
            SubElement::Background,
            z_base,
        );
        apply_fill_color(&mut prim, fill);
        if effective_stroke > 0.0 {
            apply_border_color(&mut prim, stroke);
            // Set border_width directly because `primitive::instance` zeroes it when `border == Token::NONE`.
            prim.border_width = unbound_math::f16::f32_to_f16(effective_stroke);
        }
        prim.clip_idx = clip_idx;
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_base, clamped_opacity);
        output.primitives.push(prim);
    } else if !stroke.is_transparent() && stroke_width > 0.0 {
        let mut prim = primitive::instance(
            world_rect,
            radii,
            Token::NONE,
            Token::NONE,
            stroke_width,
            0.0,
            PrimType::Stroke,
            SubElement::Border,
            z_base,
        );
        apply_border_color(&mut prim, stroke);
        prim.clip_idx = clip_idx;
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_base, clamped_opacity);
        output.primitives.push(prim);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_segment(
    output: &mut WidgetOutput,
    a: Vec2,
    b: Vec2,
    color: Draw2dColor,
    width: f32,
    opacity: f32,
    z_base: u16,
    clip_idx: u32,
) {
    if width <= 0.0 || color.is_transparent() || opacity <= 0.0 {
        return;
    }
    let pad = width * 0.5 + 1.0;
    let aabb_min = Vec2::new(a.x.min(b.x) - pad, a.y.min(b.y) - pad);
    let aabb_max = Vec2::new(a.x.max(b.x) + pad, a.y.max(b.y) + pad);
    let size = aabb_max - aabb_min;
    if size.x <= 0.0 || size.y <= 0.0 {
        return;
    }
    let p0 = a - aabb_min;
    let p2 = b - aabb_min;
    let p1 = (p0 + p2) * 0.5;
    let payload_idx = u32::try_from(output.payloads.len()).unwrap_or(u32::MAX);
    output.payloads.push(GpuPayload::curve(
        [p0.x, p0.y],
        [p1.x, p1.y],
        [p2.x, p2.y],
        width,
    ));
    let mut prim = primitive::instance(
        Rect::new(aabb_min.x, aabb_min.y, size.x, size.y),
        [0.0; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Curve,
        SubElement::Content,
        z_base,
    );
    apply_fill_color(&mut prim, color);
    prim.clip_idx = clip_idx;
    prim.extra_payload_idx = payload_idx;
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_base, opacity.clamp(0.0, 1.0));
    output.primitives.push(prim);
}

/// 2D 向量叉积 `(b - a) × (c - a)`。
#[inline]
fn cross2d(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

/// 计算简单多边形的 2 倍有向面积（逆时针为正、顺时针为负）。
#[must_use]
fn signed_area2(points: &[Vec2]) -> f32 {
    let n = points.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0f32;
    for i in 0..n {
        let p = points[i];
        let q = points[(i + 1) % n];
        sum += p.x * q.y - q.x * p.y;
    }
    sum
}

/// 判断点 `p` 是否严格位于或落于逆时针三角形 `(a, b, c)` 内部（排除顶点重合）。
#[inline]
fn point_in_ccw_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let c0 = cross2d(a, b, p);
    let c1 = cross2d(b, c, p);
    let c2 = cross2d(c, a, p);
    c0 >= -1e-5 && c1 >= -1e-5 && c2 >= -1e-5
}

/// 使用耳切法（Ear Clipping）将任意简单多边形（凸或凹）剖分为互不重叠的三角形索引列表。
///
/// 自动清理相邻重复点并兼容顺时针与逆时针绕序；退化（少于 3 个有效顶点或面积近似为零）时返回空。
#[must_use]
pub fn triangulate_polygon(points: &[Vec2]) -> Vec<[usize; 3]> {
    // 过滤非有限坐标与相邻重复顶点。
    let mut ring: Vec<usize> = Vec::with_capacity(points.len());
    for (idx, pt) in points.iter().enumerate() {
        if !pt.x.is_finite() || !pt.y.is_finite() {
            continue;
        }
        if let Some(&prev_idx) = ring.last() {
            let prev = points[prev_idx];
            if (pt.x - prev.x).hypot(pt.y - prev.y) < 1e-5 {
                continue;
            }
        }
        ring.push(idx);
    }
    while ring.len() > 1 {
        let first = points[ring[0]];
        let Some(&last_idx) = ring.last() else {
            break;
        };
        let last = points[last_idx];
        if (first.x - last.x).hypot(first.y - last.y) < 1e-5 {
            ring.pop();
        } else {
            break;
        }
    }
    if ring.len() < 3 {
        return Vec::new();
    }

    let cleaned_pts: Vec<Vec2> = ring.iter().map(|&i| points[i]).collect();
    let area2 = signed_area2(&cleaned_pts);
    if area2.abs() < 1e-5 {
        return Vec::new();
    }
    if area2 < 0.0 {
        ring.reverse();
    }

    let mut triangles = Vec::with_capacity(ring.len().saturating_sub(2));
    let mut guard = ring.len() * ring.len() + 8;

    while ring.len() > 3 && guard > 0 {
        guard -= 1;
        let len = ring.len();
        let mut ear_found = false;
        for i in 0..len {
            let prev = ring[(i + len - 1) % len];
            let curr = ring[i];
            let next = ring[(i + 1) % len];
            let a = points[prev];
            let b = points[curr];
            let c = points[next];
            if cross2d(a, b, c) <= 1e-5 {
                continue;
            }
            let mut has_interior_vertex = false;
            for &other in &ring {
                if other == prev || other == curr || other == next {
                    continue;
                }
                if point_in_ccw_triangle(points[other], a, b, c) {
                    has_interior_vertex = true;
                    break;
                }
            }
            if !has_interior_vertex {
                triangles.push([prev, curr, next]);
                ring.remove(i);
                ear_found = true;
                break;
            }
        }
        if !ear_found {
            // 存在共线顶点时剥离一个面积接近零的顶点以继续推进。
            let mut removed_collinear = false;
            for i in 0..len {
                let prev = ring[(i + len - 1) % len];
                let curr = ring[i];
                let next = ring[(i + 1) % len];
                if cross2d(points[prev], points[curr], points[next]).abs() <= 1e-5 {
                    ring.remove(i);
                    removed_collinear = true;
                    break;
                }
            }
            if !removed_collinear {
                // 极端自交输入回退为扇形收尾，避免死循环。
                break;
            }
        }
    }

    if ring.len() == 3 {
        let [i0, i1, i2] = [ring[0], ring[1], ring[2]];
        if cross2d(points[i0], points[i1], points[i2]).abs() > 1e-5 {
            triangles.push([i0, i1, i2]);
        }
    }
    triangles
}

/// 判断无向边 `(u, v)` 是否位于原始闭合多边形的外轮廓上。
#[inline]
fn is_polygon_boundary_edge(u: usize, v: usize, vertex_count: usize) -> bool {
    if vertex_count < 3 {
        return false;
    }
    let diff = u.abs_diff(v);
    diff == 1 || diff == vertex_count - 1
}

#[allow(clippy::too_many_arguments)]
fn emit_filled_polygon(
    output: &mut WidgetOutput,
    origin: Vec2,
    points: &[Vec2],
    color: [u8; 4],
    opacity: f32,
    z_base: u16,
    clip_idx: u32,
) {
    if points.len() < 3 || color[3] == 0 || opacity <= 0.0 {
        return;
    }
    let triangles = triangulate_polygon(points);
    if triangles.is_empty() {
        return;
    }
    let packed_rgba = pack_rgba8(color);
    let clamped_opacity = opacity.clamp(0.0, 1.0);
    let vertex_count = points.len();
    output.primitives.reserve(triangles.len());
    output.payloads.reserve(triangles.len());

    for [i0, i1, i2] in triangles {
        let a = origin + points[i0];
        let b = origin + points[i1];
        let c = origin + points[i2];
        let min_x = a.x.min(b.x).min(c.x) - 1.0;
        let min_y = a.y.min(b.y).min(c.y) - 1.0;
        let max_x = a.x.max(b.x).max(c.x) + 1.0;
        let max_y = a.y.max(b.y).max(c.y) + 1.0;
        let size_x = max_x - min_x;
        let size_y = max_y - min_y;
        if size_x <= 0.0 || size_y <= 0.0 {
            continue;
        }
        let mut edge_mask = 0u32;
        if is_polygon_boundary_edge(i0, i1, vertex_count) {
            edge_mask |= TRIANGLE_EDGE_AA_0;
        }
        if is_polygon_boundary_edge(i1, i2, vertex_count) {
            edge_mask |= TRIANGLE_EDGE_AA_1;
        }
        if is_polygon_boundary_edge(i2, i0, vertex_count) {
            edge_mask |= TRIANGLE_EDGE_AA_2;
        }
        let payload_idx = u32::try_from(output.payloads.len()).unwrap_or(u32::MAX);
        output.payloads.push(GpuPayload::triangle(
            [a.x - min_x, a.y - min_y],
            [b.x - min_x, b.y - min_y],
            [c.x - min_x, c.y - min_y],
            edge_mask,
        ));
        let mut prim = primitive::instance(
            Rect::new(min_x, min_y, size_x, size_y),
            [0.0; 4],
            Token::NONE,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Triangle,
            SubElement::Content,
            z_base,
        );
        prim.fill_token_or_uv = packed_rgba;
        prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
            PrimType::Triangle,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Content, PrimFlags::DIRECT_RGBA_FILL).bits(),
        );
        prim.clip_idx = clip_idx;
        prim.extra_payload_idx = payload_idx;
        prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z_base, clamped_opacity);
        output.primitives.push(prim);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_all_five_command_variants_with_local_coordinates_and_clip() {
        let bounds = Rect::new(100.0, 50.0, 400.0, 200.0);
        let commands = vec![
            Draw2dCommand::rect(Rect::new(10.0, 20.0, 30.0, 40.0), Token::ACCENT),
            Draw2dCommand::rounded_rect(
                Rect::new(50.0, 10.0, 60.0, 25.0),
                [4.0, 4.0, 4.0, 4.0],
                Token::NONE,
            )
            .with_stroke(Token::CARD_BORDER, 2.0),
            Draw2dCommand::line(
                Vec2::new(0.0, 100.0),
                Vec2::new(100.0, 120.0),
                Token::TEXT_PRIMARY,
                2.0,
            ),
            Draw2dCommand::polyline(
                vec![
                    Vec2::new(10.0, 10.0),
                    Vec2::new(40.0, 20.0),
                    Vec2::new(70.0, 15.0),
                ],
                Token::ACCENT,
                1.5,
                true,
            ),
            Draw2dCommand::circle(Vec2::new(200.0, 100.0), 12.0, Token::ACCENT).with_opacity(0.5),
        ];

        let out = emit_draw_list(bounds, &commands, 120, true);
        // 1 个矩形 + 1 个纯描边圆角矩形 + 1 条直线 + 3 段闭合折线 + 1 个圆形 = 7
        assert_eq!(out.primitives.len(), 7);
        assert_eq!(out.payloads.len(), 4);
        assert_eq!(out.clips.len(), 1);
        assert_eq!(out.clips[0].aabb_clip, [100.0, 50.0, 500.0, 250.0]);
        for prim in &out.primitives {
            assert_eq!(prim.clip_idx, 0);
            assert_eq!(prim.depth_u16(), 120);
        }

        // Rect 坐标偏移到世界空间。
        assert_eq!(out.primitives[0].prim_type(), PrimType::RoundedRect);
        assert_eq!(out.primitives[0].local_pos, [110.0, 70.0]);
        assert_eq!(out.primitives[0].size, [30.0, 40.0]);

        // 纯描边圆角矩形应走 PrimType::Stroke。
        assert_eq!(out.primitives[1].prim_type(), PrimType::Stroke);
        assert_eq!(
            out.primitives[1].border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );

        // 直线与折线均走 PrimType::Curve 且使用 fill_token_or_uv 着色。
        assert_eq!(out.primitives[2].prim_type(), PrimType::Curve);
        assert_eq!(
            out.primitives[2].fill_token_or_uv,
            u32::from(Token::TEXT_PRIMARY.raw())
        );
        assert_eq!(out.primitives[2].extra_payload_idx, 0);
        assert_eq!(out.primitives[5].extra_payload_idx, 3);

        // 圆形尺寸为 2r x 2r。
        assert_eq!(out.primitives[6].prim_type(), PrimType::RoundedRect);
        assert_eq!(out.primitives[6].local_pos, [288.0, 138.0]);
        assert_eq!(out.primitives[6].size, [24.0, 24.0]);
    }

    #[test]
    fn skips_empty_and_degenerate_inputs_and_supports_unclipped_mode() {
        let empty = emit_draw_list(Rect::new(0.0, 0.0, 100.0, 100.0), &[], 10, true);
        assert!(empty.primitives.is_empty());
        assert!(empty.clips.is_empty());

        let zero_bounds = emit_draw_list(
            Rect::new(0.0, 0.0, 0.0, 100.0),
            &[Draw2dCommand::rect(
                Rect::new(0.0, 0.0, 10.0, 10.0),
                Token::ACCENT,
            )],
            10,
            true,
        );
        assert!(zero_bounds.primitives.is_empty());

        let commands = vec![
            Draw2dCommand::rect(Rect::new(0.0, 0.0, 0.0, 10.0), Token::ACCENT),
            Draw2dCommand::circle(Vec2::new(5.0, 5.0), 0.0, Token::ACCENT),
            Draw2dCommand::line(Vec2::ZERO, Vec2::new(10.0, 10.0), Token::NONE, 2.0),
            Draw2dCommand::polyline(vec![Vec2::ZERO], Token::ACCENT, 2.0, true),
            Draw2dCommand::rect(Rect::new(2.0, 3.0, 8.0, 9.0), Token::ACCENT),
        ];
        let out = emit_draw_list(Rect::new(10.0, 20.0, 100.0, 100.0), &commands, 15, false);
        assert_eq!(out.primitives.len(), 1);
        assert!(out.clips.is_empty());
        assert_eq!(out.primitives[0].clip_idx, CLIP_NONE);
    }

    #[test]
    fn handles_high_volume_batch_of_over_1000_primitives() {
        let mut commands = Vec::with_capacity(1100);
        // 800 条柱状图矩形 + 200 条刻度线 + 1 条 101 点折线（100 段）= 1100 图元。
        for i in 0..800 {
            let x = i as f32 * 2.0;
            let h = 10.0 + ((i % 50) as f32);
            commands.push(Draw2dCommand::rect(
                Rect::new(x, 100.0 - h, 1.5, h),
                Token::ACCENT,
            ));
        }
        for i in 0..200 {
            let x = i as f32 * 8.0;
            commands.push(Draw2dCommand::line(
                Vec2::new(x, 100.0),
                Vec2::new(x, 108.0),
                Token::CARD_BORDER,
                1.0,
            ));
        }
        let poly_points: Vec<Vec2> = (0..101)
            .map(|i| Vec2::new(i as f32 * 16.0, 20.0 + ((i % 7) as f32) * 5.0))
            .collect();
        commands.push(Draw2dCommand::polyline(
            poly_points,
            Token::TEXT_PRIMARY,
            1.5,
            false,
        ));

        let out = emit_draw_list(Rect::new(0.0, 0.0, 1600.0, 120.0), &commands, 50, true);
        assert_eq!(out.primitives.len(), 1100);
        assert_eq!(out.payloads.len(), 300);
        assert_eq!(out.clips.len(), 1);
    }

    #[test]
    fn fill_polygon_triangulates_convex_and_concave_shapes_with_direct_rgba() {
        let bounds = Rect::new(10.0, 20.0, 200.0, 200.0);
        // 凹 L 形 6 边形（顺时针绕序），应剖分为 4 个互不重叠三角形。
        let l_shape = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(80.0, 0.0),
            Vec2::new(80.0, 20.0),
            Vec2::new(20.0, 20.0),
            Vec2::new(20.0, 80.0),
            Vec2::new(0.0, 80.0),
        ];
        let tris = triangulate_polygon(&l_shape);
        assert_eq!(tris.len(), 4);
        // 校验三角剖分总面积精确等于 L 形真实面积：80*20 + 20*60 = 2800。
        let total_area: f32 = tris
            .iter()
            .map(|&[i0, i1, i2]| cross2d(l_shape[i0], l_shape[i1], l_shape[i2]).abs() * 0.5)
            .sum();
        assert!((total_area - 2800.0).abs() < 1e-2);

        let rgba = [255, 64, 128, 128];
        let cmds = vec![Draw2dCommand::fill_polygon(l_shape, rgba).with_opacity(0.6)];
        let out = emit_draw_list(bounds, &cmds, 77, true);
        assert_eq!(out.primitives.len(), 4);
        assert_eq!(out.payloads.len(), 4);
        for (idx, prim) in out.primitives.iter().enumerate() {
            assert_eq!(prim.prim_type(), PrimType::Triangle);
            assert!(WidgetOutput::primitive_uses_payload(prim));
            assert_eq!(prim.fill_token_or_uv, pack_rgba8(rgba));
            let (_, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
            assert_ne!(flags & PrimFlags::DIRECT_RGBA_FILL.bits(), 0);
            assert_eq!(prim.extra_payload_idx, idx as u32);
            assert_eq!(prim.clip_idx, 0);
            assert_eq!(prim.depth_u16(), 77);
        }

        // 退化多边形（少于 3 点或透明色）应跳过发射。
        let degenerate = vec![
            Draw2dCommand::fill_polygon(vec![Vec2::ZERO, Vec2::new(10.0, 0.0)], rgba),
            Draw2dCommand::fill_polygon(
                vec![Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(0.0, 10.0)],
                [255, 0, 0, 0],
            ),
        ];
        assert!(
            emit_draw_list(bounds, &degenerate, 10, false)
                .primitives
                .is_empty()
        );
    }

    #[test]
    fn emits_gradient_rect_and_checkerboard_rect_commands_in_draw_list() {
        let bounds = Rect::new(0.0, 0.0, 300.0, 200.0);
        let cmds = vec![
            Draw2dCommand::gradient_rect(
                Rect::new(0.0, 0.0, 120.0, 80.0),
                GradientDirection::Diagonal,
                [10, 20, 30, 255],
                [240, 230, 220, 255],
            ),
            Draw2dCommand::checkerboard_rect(
                Rect::new(130.0, 0.0, 120.0, 80.0),
                12.0,
                [200, 200, 200, 255],
                [140, 140, 140, 255],
            ),
        ];
        let out = emit_draw_list(bounds, &cmds, 50, false);
        assert_eq!(out.primitives.len(), 2);
        assert_eq!(out.payloads.len(), 2);
        assert!(out.payloads[0].is_direct_rgba_gradient());
        assert_eq!(out.payloads[1].p1[0], 12.0);
        assert!(WidgetOutput::primitive_uses_payload(&out.primitives[0]));
        assert!(WidgetOutput::primitive_uses_payload(&out.primitives[1]));
    }

    #[test]
    fn external_image_emits_affine_transform_channel_mask_alpha_filter_and_halo() {
        let bounds = Rect::new(100.0, 50.0, 500.0, 400.0);
        let cmd = Draw2dCommand::external_image(
            Rect::new(20.0, 30.0, 100.0, 80.0),
            48,
            [4.0 / 520.0, 4.0 / 520.0, 516.0 / 520.0, 516.0 / 520.0],
            6.0,
            0.9,
        )
        .with_rotation_flip(std::f32::consts::FRAC_PI_2, true, false)
        .with_channel_mask(ImageChannelMask::Alpha)
        .with_enable_alpha(false)
        .with_filter(ExternalTextureFilter::Lanczos3)
        .with_halo_uv(true);

        let out = emit_draw_list(bounds, &[cmd], 90, true);
        assert_eq!(out.primitives.len(), 1);
        assert_eq!(out.payloads.len(), 1);
        assert_eq!(out.transforms.len(), 1);

        let prim = &out.primitives[0];
        assert_eq!(prim.prim_type(), PrimType::Image);
        assert_eq!(prim.border_token_or_tex, 48);
        assert_eq!(prim.transform_idx, 1);

        let pl = &out.payloads[0];
        assert_eq!(pl.flags & 0x7, ImageChannelMask::Alpha as u32);
        assert_ne!(pl.flags & unbound_gpu::data::IMAGE_FLAG_DISABLE_ALPHA, 0);
        assert_eq!(pl.image_filter(), ExternalTextureFilter::Lanczos3);
        assert!(pl.image_has_halo_uv());

        // 推入 SceneCollector 后，局部变换索引必须映射到全局变换表并保留旋转/镜像矩阵。
        let mut collector = crate::SceneCollector::new(1);
        collector.push(10, out);
        assert_eq!(collector.primitives.len(), 1);
        assert_eq!(collector.transforms.len(), 2);
        assert_eq!(collector.primitives[0].transform_idx, 1);
    }

    #[test]
    fn canvas_tile_layer_emits_tiles_with_halo_filter_affine_and_stale_dim() {
        let bounds = Rect::new(0.0, 0.0, 1024.0, 1024.0);
        let resolved = ResolvedTileDraw {
            target_world_rect: Rect::new(0.0, 0.0, 512.0, 512.0),
            resident_key: unbound_canvas::TileKey::new(1, 0, 0),
            sample_uv: Rect::new(4.0 / 520.0, 4.0 / 520.0, 512.0 / 520.0, 512.0 / 520.0),
            is_fallback: true,
        };
        let tile0 = CanvasTileDraw::from_resolved(&resolved, CanvasTileTexture::External(50))
            .with_filter(ExternalTextureFilter::Mitchell)
            .with_channel_mask(ImageChannelMask::Luma)
            .with_enable_alpha(false)
            .with_rotation_flip(0.25, false, true)
            .with_fallback_dim([0, 0, 0, 72]);
        let tile1 = CanvasTileDraw::external(
            51,
            Rect::new(512.0, 0.0, 512.0, 512.0),
            [0.0, 0.0, 1.0, 1.0],
        )
        .with_filter(ExternalTextureFilter::Bicubic);

        let mut collector = crate::SceneCollector::new(1);
        collector.push_canvas_tile_layer(0, bounds, &[tile0, tile1], 120, true);
        // tile0 (Image + stale dim RoundedRect) + tile1 (Image) = 3 primitives
        assert_eq!(collector.primitives.len(), 3);
        assert_eq!(collector.payloads.len(), 2);
        assert_eq!(collector.transforms.len(), 2);
        assert_eq!(collector.primitives[0].prim_type(), PrimType::Image);
        assert_eq!(collector.primitives[0].transform_idx, 1);
        assert_eq!(collector.primitives[1].prim_type(), PrimType::RoundedRect);
        assert_eq!(collector.primitives[1].transform_idx, 1);
        assert_eq!(
            collector.primitives[1].fill_token_or_uv,
            pack_rgba8([0, 0, 0, 72])
        );
        assert_eq!(collector.primitives[2].prim_type(), PrimType::Image);
        assert_eq!(collector.primitives[2].transform_idx, 0);
        assert_eq!(
            collector.payloads[0].image_filter(),
            ExternalTextureFilter::Mitchell
        );
        assert!(collector.payloads[0].image_has_halo_uv());
        assert_eq!(
            collector.payloads[1].image_filter(),
            ExternalTextureFilter::Bicubic
        );
    }

    #[test]
    fn canvas_tile_layer_emits_bindless_slot_directly_as_image_primitive() {
        let bounds = Rect::new(10.0, 20.0, 1024.0, 1024.0);
        let uv = [0.002, 0.004, 0.248, 0.250];
        let tile = CanvasTileDraw::bindless_slot(64, Rect::new(0.0, 0.0, 512.0, 512.0), uv);
        assert!(!tile.halo_uv);
        assert_eq!(tile.texture, CanvasTileTexture::BindlessSlot(64));

        let output = emit_canvas_tile_layer(bounds, &[tile], 42, false);
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.payloads.len(), 1);
        assert_eq!(output.primitives[0].prim_type(), PrimType::Image);
        assert_eq!(output.primitives[0].border_token_or_tex, 64);
        assert!(!output.payloads[0].image_has_halo_uv());
        let (_, _, flags) =
            GpuPrimitiveInstance::unpack_type(output.primitives[0].prim_type_and_flags);
        assert_ne!(flags & PrimFlags::NO_AA.bits(), 0);
    }

    #[test]
    fn canvas_tile_layer_sets_no_aa_flag_on_all_tile_image_primitives() {
        let bounds = Rect::new(0.0, 0.0, 512.0, 512.0);
        let tiles = vec![
            CanvasTileDraw::external(
                7,
                Rect::new(12.37, 15.37, 87.68, 87.68),
                [0.0, 0.0, 1.0, 1.0],
            )
            .with_halo_uv(true),
            CanvasTileDraw::bindless_slot(
                64,
                Rect::new(100.05, 15.37, 87.68, 87.68),
                [0.01, 0.01, 0.25, 0.25],
            )
            .with_halo_uv(true)
            .with_stale_dim([0, 0, 0, 96]),
        ];

        let output = emit_canvas_tile_layer(bounds, &tiles, 20, true);
        let image_prims: Vec<&GpuPrimitiveInstance> = output
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .collect();
        assert_eq!(image_prims.len(), 2);
        for prim in image_prims {
            let (_, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
            assert_ne!(
                flags & PrimFlags::NO_AA.bits(),
                0,
                "CanvasTileLayer image primitive must carry PrimFlags::NO_AA"
            );
        }

        // 验证 emit_canvas_tile_layer_in_layer 透传时保留 NO_AA 标志位
        let layered =
            emit_canvas_tile_layer_in_layer(bounds, &tiles, 20, true, PassLayer::Canvas, [1, -2]);
        let layered_images: Vec<&GpuPrimitiveInstance> = layered
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .collect();
        assert_eq!(layered_images.len(), 2);
        for prim in layered_images {
            let (_, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
            assert_ne!(flags & PrimFlags::NO_AA.bits(), 0);
            assert_eq!(prim.chunk_id, [1, -2]);
        }
    }

    #[test]
    fn emit_canvas_tile_layer_preserves_mirrored_uv_rect() {
        let bounds = Rect::new(0.0, 0.0, 512.0, 512.0);
        let tile =
            CanvasTileDraw::external(7, Rect::new(0.0, 0.0, 256.0, 256.0), [0.9, 0.8, 0.1, 0.2]);
        let output = emit_canvas_tile_layer(bounds, &[tile], 20, true);
        assert_eq!(output.payloads.len(), 1);
        assert_eq!(output.payloads[0].p0, [0.9, 0.8]);
        assert_eq!(output.payloads[0].p1, [0.1, 0.2]);
    }

    #[test]
    fn emits_glyph_and_text_commands_with_color_modes_elision_and_degenerate_skip() {
        let bounds = Rect::new(20.0, 10.0, 400.0, 200.0);
        let direct_rgba = [240, 128, 32, 255];
        let commands = vec![
            Draw2dCommand::glyph_char(Rect::new(0.0, 0.0, 24.0, 24.0), 'A', 16.0, Token::ACCENT),
            Draw2dCommand::glyph(Rect::new(30.0, 0.0, 24.0, 24.0), "B", 16.0, direct_rgba)
                .with_align(AlignX::Left, AlignY::Top)
                .with_opacity(0.75),
            Draw2dCommand::text(
                Rect::new(0.0, 40.0, 240.0, 24.0),
                "Hello",
                14.0,
                Token::TEXT_PRIMARY,
            )
            .with_weight(600),
            Draw2dCommand::text(
                Rect::new(0.0, 72.0, 32.0, 24.0),
                "VeryLongSingleLineLabelForElision",
                14.0,
                direct_rgba,
            )
            .with_elide(Some(ElideMode::End)),
            // Degenerate commands must be skipped safely.
            Draw2dCommand::glyph(Rect::new(0.0, 0.0, 20.0, 20.0), "", 16.0, Token::ACCENT),
            Draw2dCommand::glyph_char(Rect::new(0.0, 0.0, 20.0, 20.0), 'X', 0.0, Token::ACCENT),
            Draw2dCommand::text(
                Rect::new(0.0, 0.0, 100.0, 20.0),
                "Hidden",
                14.0,
                Token::NONE,
            ),
            Draw2dCommand::text(
                Rect::new(0.0, 0.0, 100.0, 20.0),
                "ZeroAlpha",
                14.0,
                [255, 255, 255, 0],
            ),
        ];

        // Plain emit_draw_list without TextCtx must safely skip Glyph and Text.
        let without_text = emit_draw_list(bounds, &commands, 60, true);
        assert!(without_text.primitives.is_empty());

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = emit_draw_list_with_text(bounds, &commands, 60, true, &mut text_ctx);
        assert!(!out.primitives.is_empty());
        assert_eq!(out.clips.len(), 1);
        for prim in &out.primitives {
            assert!(
                matches!(prim.prim_type(), PrimType::Glyph | PrimType::GlyphColor),
                "expected glyph primitive, got {:?}",
                prim.prim_type()
            );
            assert_eq!(prim.clip_idx, 0);
            assert_eq!(prim.depth_u16(), 60);
        }
        let has_token_accent = out
            .primitives
            .iter()
            .any(|p| p.fill_token_or_uv == u32::from(Token::ACCENT.raw()));
        let has_direct_rgba = out.primitives.iter().any(|p| {
            let (_, _, flags) = GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags);
            (flags & PrimFlags::DIRECT_RGBA_FILL.bits()) != 0
                && p.fill_token_or_uv == pack_rgba8(direct_rgba)
        });
        assert!(has_token_accent);
        assert!(has_direct_rgba);
    }

    #[test]
    fn mixed_batch_of_over_1000_rects_glyphs_and_text_reuses_single_atlas_slot() {
        let mut commands = Vec::with_capacity(1100);
        for i in 0..400 {
            commands.push(Draw2dCommand::rounded_rect(
                Rect::new((i % 40) as f32 * 20.0, (i / 40) as f32 * 20.0, 18.0, 18.0),
                [4.0; 4],
                Token::SURFACE_RAISED,
            ));
        }
        for i in 0..200 {
            commands.push(Draw2dCommand::solid_rect_rgba(
                Rect::new(
                    (i % 40) as f32 * 20.0,
                    220.0 + (i / 40) as f32 * 20.0,
                    16.0,
                    16.0,
                ),
                [64, 160, 255, 220],
                3.0,
            ));
        }
        for i in 0..300 {
            commands.push(Draw2dCommand::glyph_char(
                Rect::new(
                    (i % 30) as f32 * 24.0,
                    340.0 + (i / 30) as f32 * 24.0,
                    20.0,
                    20.0,
                ),
                'A',
                16.0,
                Token::TEXT_PRIMARY,
            ));
        }
        for i in 0..200 {
            commands.push(Draw2dCommand::text(
                Rect::new(
                    (i % 20) as f32 * 40.0,
                    600.0 + (i / 20) as f32 * 18.0,
                    36.0,
                    16.0,
                ),
                "OK",
                12.0,
                Token::TEXT_SECONDARY,
            ));
        }

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = emit_draw_list_with_text(
            Rect::new(0.0, 0.0, 1000.0, 900.0),
            &commands,
            80,
            true,
            &mut text_ctx,
        );
        assert!(out.primitives.len() > 1000, "got {}", out.primitives.len());

        // All 300 identical 'A' glyphs (placed at integer-aligned bounds with identical font_size)
        // must hit the exact same atlas layer and UV slot.
        let a_glyphs: Vec<&GpuPrimitiveInstance> = out
            .primitives
            .iter()
            .filter(|p| {
                matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor)
                    && p.fill_token_or_uv == u32::from(Token::TEXT_PRIMARY.raw())
            })
            .collect();
        assert_eq!(a_glyphs.len(), 300);
        let first_layer = a_glyphs[0].border_token_or_tex;
        let first_pl = out.payloads[a_glyphs[0].extra_payload_idx as usize];
        for prim in &a_glyphs[1..] {
            assert_eq!(prim.border_token_or_tex, first_layer);
            let pl = out.payloads[prim.extra_payload_idx as usize];
            assert_eq!(pl.p0, first_pl.p0);
            assert_eq!(pl.p1, first_pl.p1);
        }
        // Only a handful of unique glyphs ('A', 'O', 'K') should be resident in the atlas.
        assert!(
            cache.resident_glyphs() <= 8,
            "expected shared atlas reuse, got {} resident glyphs",
            cache.resident_glyphs()
        );
    }

    #[test]
    fn draw_list_and_tile_layer_desc_with_z_defaults_to_none_and_sets_offset() {
        let default_list = Draw2dListDesc::new(Vec::new());
        assert_eq!(default_list.z, None);
        let canvas_list = Draw2dListDesc::canvas(Vec::new()).with_z(12);
        assert_eq!(canvas_list.z, Some(12));

        let default_tiles = CanvasTileLayerDesc::new(Vec::new());
        assert_eq!(default_tiles.z, None);
        let canvas_tiles = CanvasTileLayerDesc::canvas(Vec::new()).with_z(24);
        assert_eq!(canvas_tiles.z, Some(24));
    }

    #[test]
    fn draw_list_external_image_forwards_hdr_inspector_params() {
        let hdr = unbound_gpu::HdrInspectorParams {
            exposure_ev: 2.25,
            source_srgb: false,
            ..unbound_gpu::HdrInspectorParams::default()
        };
        let cmd = Draw2dCommand::external_image(
            Rect::new(0.0, 0.0, 128.0, 128.0),
            5,
            [0.0, 0.0, 1.0, 1.0],
            0.0,
            1.0,
        )
        .with_hdr_inspector(hdr);
        let out = emit_draw_list(Rect::new(0.0, 0.0, 256.0, 256.0), &[cmd], 10, false);
        assert_eq!(out.inspector_params.len(), 1);
        assert_eq!(out.inspector_params[0], hdr.to_gpu_params());
        assert_eq!(out.payloads[0].image_extended_inspector_idx(), Some(0));
        assert!(out.payloads[0].image_linear_input());
    }

    #[test]
    fn geometry_commands_accept_token_and_direct_rgba_colors() {
        let bounds = Rect::new(0.0, 0.0, 400.0, 300.0);
        let fill_rgba = [20, 120, 240, 255];
        let stroke_rgba = [255, 80, 40, 200];
        let line_rgba = [10, 220, 90, 255];
        let poly_rgba = [200, 50, 220, 180];
        let circle_fill_rgba = [250, 200, 30, 255];
        let circle_stroke_rgba = [40, 40, 60, 255];

        let commands = vec![
            // Token-based (From<Token> zero-break compatibility)
            Draw2dCommand::rect(Rect::new(0.0, 0.0, 40.0, 20.0), Token::ACCENT)
                .with_stroke(Token::CARD_BORDER, 2.0),
            // Direct RGBA fill + stroke on Rect
            Draw2dCommand::rect(Rect::new(50.0, 0.0, 40.0, 20.0), fill_rgba)
                .with_stroke(stroke_rgba, 3.0),
            // Stroke-only RoundedRect with RGBA stroke
            Draw2dCommand::rounded_rect(
                Rect::new(100.0, 0.0, 40.0, 20.0),
                [6.0; 4],
                Draw2dColor::Token(Token::NONE),
            )
            .with_stroke(Draw2dColor::Rgba(stroke_rgba), 1.5),
            // Direct RGBA Line
            Draw2dCommand::line(
                Vec2::new(0.0, 40.0),
                Vec2::new(60.0, 40.0),
                Draw2dColor::Rgba(line_rgba),
                2.0,
            ),
            // Direct RGBA Polyline (open, 3 points -> 2 segments)
            Draw2dCommand::polyline(
                vec![
                    Vec2::new(0.0, 80.0),
                    Vec2::new(20.0, 100.0),
                    Vec2::new(40.0, 80.0),
                ],
                poly_rgba,
                2.0,
                false,
            ),
            // Direct RGBA Circle with fill + stroke
            Draw2dCommand::circle(Vec2::new(100.0, 100.0), 16.0, circle_fill_rgba)
                .with_stroke(circle_stroke_rgba, 2.5),
            // Transparent RGBA (alpha == 0) must be skipped safely
            Draw2dCommand::rect(Rect::new(200.0, 0.0, 20.0, 20.0), [255, 0, 0, 0]),
            Draw2dCommand::line(
                Vec2::new(200.0, 40.0),
                Vec2::new(240.0, 40.0),
                [0, 255, 0, 0],
                2.0,
            ),
        ];

        let out = emit_draw_list(bounds, &commands, 10, false);
        // 1 token rect + 1 rgba rect + 1 stroke-only rounded rect + 1 line + 2 polyline segments + 1 circle = 7
        assert_eq!(out.primitives.len(), 7);

        // 0: Token Rect
        let p_token = &out.primitives[0];
        let (_, _, f_token) = GpuPrimitiveInstance::unpack_type(p_token.prim_type_and_flags);
        assert_eq!(f_token & PrimFlags::DIRECT_RGBA_FILL.bits(), 0);
        assert_eq!(f_token & PrimFlags::DIRECT_RGBA_BORDER.bits(), 0);
        assert_eq!(p_token.fill_token_or_uv, u32::from(Token::ACCENT.raw()));
        assert_eq!(
            p_token.border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        assert_ne!(p_token.border_width, 0);

        // 1: RGBA Rect fill + stroke
        let p_rect = &out.primitives[1];
        let (_, _, f_rect) = GpuPrimitiveInstance::unpack_type(p_rect.prim_type_and_flags);
        assert_ne!(f_rect & PrimFlags::DIRECT_RGBA_FILL.bits(), 0);
        assert_ne!(f_rect & PrimFlags::DIRECT_RGBA_BORDER.bits(), 0);
        assert_eq!(p_rect.fill_token_or_uv, pack_rgba8(fill_rgba));
        assert_eq!(p_rect.border_token_or_tex, pack_rgba8(stroke_rgba));
        assert_ne!(p_rect.border_width, 0);

        // 2: Stroke-only RoundedRect with RGBA stroke
        let p_stroke = &out.primitives[2];
        let (pt_stroke, _, f_stroke) =
            GpuPrimitiveInstance::unpack_type(p_stroke.prim_type_and_flags);
        assert_eq!(pt_stroke, PrimType::Stroke);
        assert_eq!(f_stroke & PrimFlags::DIRECT_RGBA_FILL.bits(), 0);
        assert_ne!(f_stroke & PrimFlags::DIRECT_RGBA_BORDER.bits(), 0);
        assert_eq!(p_stroke.border_token_or_tex, pack_rgba8(stroke_rgba));

        // 3: RGBA Line
        let p_line = &out.primitives[3];
        let (_, _, f_line) = GpuPrimitiveInstance::unpack_type(p_line.prim_type_and_flags);
        assert_ne!(f_line & PrimFlags::DIRECT_RGBA_FILL.bits(), 0);
        assert_eq!(p_line.fill_token_or_uv, pack_rgba8(line_rgba));

        // 4, 5: RGBA Polyline (2 segments)
        for seg in &out.primitives[4..6] {
            let (_, _, f_seg) = GpuPrimitiveInstance::unpack_type(seg.prim_type_and_flags);
            assert_ne!(f_seg & PrimFlags::DIRECT_RGBA_FILL.bits(), 0);
            assert_eq!(seg.fill_token_or_uv, pack_rgba8(poly_rgba));
        }

        // 6: RGBA Circle fill + stroke
        let p_circle = &out.primitives[6];
        let (_, _, f_circle) = GpuPrimitiveInstance::unpack_type(p_circle.prim_type_and_flags);
        assert_ne!(f_circle & PrimFlags::DIRECT_RGBA_FILL.bits(), 0);
        assert_ne!(f_circle & PrimFlags::DIRECT_RGBA_BORDER.bits(), 0);
        assert_eq!(p_circle.fill_token_or_uv, pack_rgba8(circle_fill_rgba));
        assert_eq!(p_circle.border_token_or_tex, pack_rgba8(circle_stroke_rgba));
        assert_ne!(p_circle.border_width, 0);
    }

    #[test]
    fn draw2d_color_from_token_and_rgba_roundtrip() {
        let from_tok: Draw2dColor = Token::ACCENT.into();
        assert_eq!(from_tok, Draw2dColor::Token(Token::ACCENT));
        assert!(!from_tok.is_transparent());

        let none_tok: Draw2dColor = Token::NONE.into();
        assert!(none_tok.is_transparent());

        let rgba_opaque: Draw2dColor = [12, 34, 56, 255].into();
        assert_eq!(rgba_opaque, Draw2dColor::Rgba([12, 34, 56, 255]));
        assert!(!rgba_opaque.is_transparent());

        let rgba_clear = Draw2dColor::Rgba([12, 34, 56, 0]);
        assert!(rgba_clear.is_transparent());
    }
}
