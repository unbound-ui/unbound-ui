//! 图像与图标：对象填充（object-fit）数学与纹理图元。
//!
//! 填充拟合为纯几何计算，并已单独进行单元测试。发射器随后产出一个 `PrimType::Image` 图元，
//! 其纹理层来自资源图集，UV 矩形来自 [`fit_image`]。将 UV 计算移出渲染器意味着
//! `Cover` 会裁剪*采样*区域而非拉伸图像，这正是用户预期的行为。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_asset::AssetId;
pub use unbound_gpu::{HdrInspectorParams, TextureAddressMode, TextureBlurParams};
pub use unbound_gpu::data::{ExternalTextureFilter, ImageChannelMask};
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance, PrimType, SubElement};
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::primitive::instance;
use crate::tiling::TilingMode;
use crate::{ControlState, PointerPhase, WidgetDesc, WidgetOutput};

/// 可点击图像的命中测试层级。
pub const IMAGE_LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;

/// 图像默认圆角半径。
///
/// 对齐 WinUI `ControlCornerRadius = 4,4,4,4`：缩略图、列表配图等常规图像。
pub const IMAGE_RADIUS: f32 = 4.0;

/// 大幅图像（封面、预览）圆角半径。
///
/// 对齐 WinUI `OverlayCornerRadius = 8,8,8,8`：卡片主图与浮层预览共用这一档。
pub const IMAGE_RADIUS_LARGE: f32 = 8.0;

/// 单个九宫格区段：沿某轴的起始偏移与长度。
type Span = (f32, f32);

/// 图像纹素的来源。
///
/// 图集变体是即时路径：调用方已知无绑定层与纹理自然尺寸。
/// 资源变体则委托给 [`ImageAssetResolver`]，异步解码的图像在上传完成后即成为纹理四边形。
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ImageSource {
    /// 已驻留在无绑定图集层中的纹理。
    AtlasLayer {
        /// 纹理数组层索引。
        layer: u32,
        /// 纹理自然尺寸（像素）。
        natural_size: Vec2,
    },
    /// 可能仍在解码中的异步资源。
    Asset(AssetId),
}

/// 已解析的图像：图层、UV 矩形与自然尺寸。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedImage {
    /// 无绑定图集层索引。
    pub layer: u32,
    /// 图像在图层中所占区域，归一化到 `0..1`。
    pub uv: Rect,
    /// 图像正向逻辑自然尺寸（像素）。
    pub size: Vec2,
    /// 是否需要在片元着色器中对采样 UV 执行逆时针 90° 还原（对应顺时针 90° 预旋转存储）。
    pub rotate_ccw90: bool,
}

/// 控件层与资源中心之间的接缝。
///
/// widgets crate 不得依赖应用运行时，因此通过此 trait 查询：`None` 表示“尚未就绪”并绘制占位符。
pub trait ImageAssetResolver {
    /// 查找已完成解码的资源。
    fn resolve(&self, id: AssetId) -> Option<ResolvedImage>;
}

/// 图像填充其包围盒的方式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ObjectFit {
    /// 拉伸填满包围盒（可能产生形变）。
    #[default]
    Fill,
    /// 等比缩放直至整张图像完全容纳，留白部分黑边填充。
    Contain,
    /// 等比放大直至完全覆盖包围盒，裁剪溢出部分。
    Cover,
    /// 按自然尺寸居中绘制，绝不放大。
    None,
}

/// 已放置的图像：绘制目标区域与纹理采样区域。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ImageFit {
    /// 目标矩形。
    pub rect: Rect,
    /// 采样的 UV 矩形，归一化到 `0..1`。
    pub uv: Rect,
}

/// 计算指定对象填充模式的目标矩形与 UV 裁剪区域。
#[must_use]
pub fn fit_image(box_rect: Rect, natural: Vec2, fit: ObjectFit) -> ImageFit {
    let full_uv = Rect::new(0.0, 0.0, 1.0, 1.0);
    if natural.x <= 0.0 || natural.y <= 0.0 || box_rect.is_empty() {
        return ImageFit {
            rect: box_rect,
            uv: full_uv,
        };
    }
    match fit {
        ObjectFit::Fill => ImageFit {
            rect: box_rect,
            uv: full_uv,
        },
        ObjectFit::Contain => {
            let scale = (box_rect.width() / natural.x).min(box_rect.height() / natural.y);
            let size = natural * scale;
            ImageFit {
                rect: Rect::new(
                    box_rect.origin.x + (box_rect.width() - size.x) * 0.5,
                    box_rect.origin.y + (box_rect.height() - size.y) * 0.5,
                    size.x,
                    size.y,
                ),
                uv: full_uv,
            }
        }
        ObjectFit::Cover => {
            let scale = (box_rect.width() / natural.x).max(box_rect.height() / natural.y);
            let visible = Vec2::new(box_rect.width() / scale, box_rect.height() / scale);
            let origin = Vec2::new(
                (natural.x - visible.x) * 0.5 / natural.x,
                (natural.y - visible.y) * 0.5 / natural.y,
            );
            ImageFit {
                rect: box_rect,
                uv: Rect::new(
                    origin.x,
                    origin.y,
                    visible.x / natural.x,
                    visible.y / natural.y,
                ),
            }
        }
        ObjectFit::None => {
            let scale = if natural.x > box_rect.width() || natural.y > box_rect.height() {
                (box_rect.width() / natural.x).min(box_rect.height() / natural.y)
            } else {
                1.0
            };
            let size = natural * scale;
            ImageFit {
                rect: Rect::new(
                    box_rect.origin.x + (box_rect.width() - size.x) * 0.5,
                    box_rect.origin.y + (box_rect.height() - size.y) * 0.5,
                    size.x,
                    size.y,
                ),
                uv: full_uv,
            }
        }
    }
}

/// 将归一化 UV 子矩形钳制到 `0..1`。
///
/// 完全落在纹理之外、宽高为零或包含非有限值时返回整张纹理，保证采样区域始终有效。
#[must_use]
pub fn clamp_unit_uv(uv: Rect) -> Rect {
    let full = Rect::new(0.0, 0.0, 1.0, 1.0);
    let values = [uv.origin.x, uv.origin.y, uv.size.x, uv.size.y];
    if values.iter().any(|value| !value.is_finite()) {
        return full;
    }
    let left = uv.origin.x.clamp(0.0, 1.0);
    let top = uv.origin.y.clamp(0.0, 1.0);
    let right = (uv.origin.x + uv.size.x).clamp(0.0, 1.0);
    let bottom = (uv.origin.y + uv.size.y).clamp(0.0, 1.0);
    if right <= left || bottom <= top {
        return full;
    }
    Rect::new(left, top, right - left, bottom - top)
}

/// 图像描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ImageDesc {
    /// 布局包围盒。
    pub rect: Rect,
    /// 纹理自然尺寸（像素）。
    pub natural_size: Vec2,
    /// 图集中的纹理层索引。
    pub texture_layer: u32,
    /// 纹素来源，默认为上方的图集层。
    pub source: ImageSource,
    /// 对象填充模式。
    pub fit: ObjectFit,
    /// 显式指定的归一化采样子矩形；`None` 表示由 [`Self::fit`] 推导。
    ///
    /// 该子矩形替换填充模式算出的采样区域，但不会改变目标几何：
    /// 调用方仍可通过 `fit` 控制图像在包围盒中的位置与尺寸。
    pub sample_uv: Option<Rect>,
    /// 当 `sample_uv` 超出 `[0.0, 1.0]` 时是否保持越界范围并令 GPU 返回透明边界（默认 `false`）。
    ///
    /// 用于正交双源投影等 `zoom < 1.0` 留边场景：禁用 CPU 侧 `[0, 1]` 钳制并置位
    /// `IMAGE_FLAG_TRANSPARENT_BORDER`，避免硬件 `ClampToEdge` 将边缘纹素涂抹到留白区域。
    pub transparent_border_uv: bool,
    /// 四角独立圆角半径：左上、右上、右下、左下。
    pub radius: [f32; 4],
    /// 边框宽度；`0.0` 表示不绘制边框。
    pub border_width: f32,
    /// 边框颜色槽位。
    pub border_color: Token,
    /// 着色色调；[`Token::NONE`] 表示保持纹理原色。
    pub tint: Token,
    /// 无障碍描述。
    pub alt: String,
    /// 绘制顺序键。
    pub z: u16,
    /// RGBA 通道隔离掩码（默认 [`ImageChannelMask::Rgba`]）。
    pub channel_mask: ImageChannelMask,
    /// 是否启用源纹理 Alpha 混合；为 `false` 时以不透明方式预览（默认 `true`）。
    pub enable_alpha: bool,
    /// 7 档采样重建滤波模式（默认 [`ExternalTextureFilter::Bilinear`]）。
    pub filter: ExternalTextureFilter,
    /// 图像是否接受点击。
    pub interactive: bool,
    /// 异步资产尚未解析就绪时是否绘制默认占位矩形（默认 `true`；设为 `false` 则跳过占位绘制，避免未就绪时闪黑）。
    pub placeholder_when_unresolved: bool,
    /// 纹理底层像素是否以顺时针 90° 预旋转方式存储（默认 `false`）。
    ///
    /// 为 `true` 时，[`Self::natural_size`] 仍表示正向逻辑宽高，布局拟合均按逻辑宽高计算目标矩形，
    /// 并在发射图元时将逻辑采样区映射回存储 UV 空间、置位 `IMAGE_FLAG_ROTATE_CCW90` 由片元着色器零拷贝逆时针 90° 旋正。
    pub pre_rotated_cw90: bool,
    /// 绕图元中心顺时针旋转角（弧度，默认 `0.0`）。
    pub rotation: f32,
    /// 水平镜像翻转标志（默认 `false`）。
    pub flip_x: bool,
    /// 垂直镜像翻转标志（默认 `false`）。
    pub flip_y: bool,
    /// 整体不透明度（范围 `0.0..=1.0`，默认 `1.0`）。
    pub opacity: f32,
    /// 无限平铺模式（默认 [`TilingMode::None`]）。
    pub tiling_mode: TilingMode,
    /// 平铺纹理 UV 寻址模式（默认 [`TextureAddressMode::ClampToEdge`]，开启平铺时未显式指定则按 `tiling_mode` 自动推导）。
    pub address_mode: TextureAddressMode,
    /// 可选平铺可见裁剪视口（`None` 时退化为图元自身包围盒）。
    pub tiling_viewport: Option<Rect>,
    /// 可选基准单瓦片矩形（`None` 时退化为图元自身包围盒）。
    pub tile_rect: Option<Rect>,
    /// 零拷贝 GPU 高斯模糊与暗化层参数（默认 [`TextureBlurParams::NONE`] 直通）。
    pub blur: TextureBlurParams,
    /// 可选 64B 扩展 HDR 检视参数（曝光、色调映射、通道隔离、法线重建与异常诊断，默认 `None`）。
    pub hdr_inspector: Option<HdrInspectorParams>,
    /// 是否禁用边缘抗锯齿（置位 `PrimFlags::NO_AA`），用于紧贴无缝拼接图元避免背景渗漏。
    pub no_aa: bool,
}

impl ImageDesc {
    #[must_use]
    pub fn new(rect: Rect, natural_size: Vec2, texture_layer: u32) -> Self {
        Self {
            rect,
            natural_size,
            texture_layer,
            source: ImageSource::AtlasLayer {
                layer: texture_layer,
                natural_size,
            },
            fit: ObjectFit::Cover,
            sample_uv: None,
            transparent_border_uv: false,
            // 默认按 WinUI `ControlCornerRadius` 取 4px，调用方可另设 8px（`OverlayCornerRadius`）。
            radius: [IMAGE_RADIUS; 4],
            border_width: 0.0,
            border_color: Token::NONE,
            tint: Token::NONE,
            alt: String::new(),
            z: 690,
            channel_mask: ImageChannelMask::Rgba,
            enable_alpha: true,
            filter: ExternalTextureFilter::Bilinear,
            interactive: false,
            placeholder_when_unresolved: true,
            pre_rotated_cw90: false,
            rotation: 0.0,
            flip_x: false,
            flip_y: false,
            opacity: 1.0,
            tiling_mode: TilingMode::None,
            address_mode: TextureAddressMode::ClampToEdge,
            tiling_viewport: None,
            tile_rect: None,
            blur: TextureBlurParams::NONE,
            hdr_inspector: None,
            no_aa: false,
        }
    }

    /// 控制异步资产尚未解析就绪时是否绘制默认占位矩形。
    #[must_use]
    pub fn with_placeholder_when_unresolved(mut self, enabled: bool) -> Self {
        self.placeholder_when_unresolved = enabled;
        self
    }

    /// 禁用未解析资产时的默认占位矩形（跳过图像图元绘制，由外层容器或占位图标承接）。
    #[must_use]
    pub fn without_placeholder(mut self) -> Self {
        self.placeholder_when_unresolved = false;
        self
    }

    /// 设置对象填充模式。
    #[must_use]
    pub fn with_fit(mut self, fit: ObjectFit) -> Self {
        self.fit = fit;
        self
    }

    /// 指定只采样纹理的归一化子矩形。
    ///
    /// 子矩形会被钳制到 `0..1`；完全落在纹理之外或包含非有限值时退化为整张采样。
    /// 目标几何仍由 [`Self::fit`] 决定，因此该设置不会移动或缩放图像。
    #[must_use]
    pub fn with_sample_uv(mut self, uv: Rect) -> Self {
        self.sample_uv = Some(uv);
        self
    }

    /// 设置无障碍描述。
    #[must_use]
    pub fn with_alt(mut self, alt: impl Into<String>) -> Self {
        self.alt = alt.into();
        self
    }

    /// 设置统一圆角半径。
    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = [radius; 4];
        self
    }

    /// 设置四角独立圆角半径。
    #[must_use]
    pub fn with_radii(mut self, radii: [f32; 4]) -> Self {
        self.radius = radii;
        self
    }

    /// 设置边框。
    #[must_use]
    pub fn with_border(mut self, width: f32, color: Token) -> Self {
        self.border_width = width;
        self.border_color = color;
        self
    }

    /// 设置异步资源作为图像来源。
    #[must_use]
    pub fn with_asset(mut self, id: AssetId) -> Self {
        self.source = ImageSource::Asset(id);
        self
    }

    /// 设置 RGBA 通道隔离掩码。
    #[must_use]
    pub fn with_channel_mask(mut self, mask: ImageChannelMask) -> Self {
        self.channel_mask = mask;
        self
    }

    /// 设置 RGBA 通道隔离掩码（无前缀别名）。
    #[must_use]
    pub fn channel_mask(self, mask: ImageChannelMask) -> Self {
        self.with_channel_mask(mask)
    }

    /// 设置是否启用源纹理 Alpha 混合。
    #[must_use]
    pub fn with_enable_alpha(mut self, enable: bool) -> Self {
        self.enable_alpha = enable;
        self
    }

    /// 设置是否启用源纹理 Alpha 混合（无前缀别名）。
    #[must_use]
    pub fn enable_alpha(self, enable: bool) -> Self {
        self.with_enable_alpha(enable)
    }

    /// 设置 7 档采样重建滤波模式。
    #[must_use]
    pub fn with_filter(mut self, filter: ExternalTextureFilter) -> Self {
        self.filter = filter;
        self
    }

    /// 设置 7 档采样重建滤波模式（无前缀别名）。
    #[must_use]
    pub fn filter(self, filter: ExternalTextureFilter) -> Self {
        self.with_filter(filter)
    }

    /// 声明纹理底层是否以顺时针 90° 预旋转方式存储，渲染时自动零拷贝逆时针 90° 旋正。
    #[must_use]
    pub fn with_pre_rotated_cw90(mut self, pre_rotated: bool) -> Self {
        self.pre_rotated_cw90 = pre_rotated;
        self
    }

    /// 设置绕图元中心的顺时针旋转角（弧度）。
    #[must_use]
    pub fn with_rotation(mut self, rotation: f32) -> Self {
        self.rotation = rotation;
        self
    }

    /// 设置水平镜像翻转。
    #[must_use]
    pub fn with_flip_x(mut self, flip_x: bool) -> Self {
        self.flip_x = flip_x;
        self
    }

    /// 设置垂直镜像翻转。
    #[must_use]
    pub fn with_flip_y(mut self, flip_y: bool) -> Self {
        self.flip_y = flip_y;
        self
    }

    /// 同时设置水平与垂直镜像翻转。
    #[must_use]
    pub fn with_flip(mut self, flip_x: bool, flip_y: bool) -> Self {
        self.flip_x = flip_x;
        self.flip_y = flip_y;
        self
    }

    /// 设置整体不透明度（范围 `0.0..=1.0`）。
    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    /// 设置无限平铺模式。
    #[must_use]
    pub fn with_tiling_mode(mut self, tiling_mode: TilingMode) -> Self {
        self.tiling_mode = tiling_mode;
        self
    }

    /// 设置平铺纹理 UV 寻址模式（`Repeat` / `MirroredRepeat` / `ClampToEdge`）。
    #[must_use]
    pub fn with_address_mode(mut self, address_mode: TextureAddressMode) -> Self {
        self.address_mode = address_mode;
        self
    }

    /// 设置平铺可见裁剪视口。
    #[must_use]
    pub fn with_tiling_viewport(mut self, viewport: Rect) -> Self {
        self.tiling_viewport = Some(viewport);
        self
    }

    /// 设置平铺基准单瓦片矩形。
    #[must_use]
    pub fn with_tile_rect(mut self, tile_rect: Rect) -> Self {
        self.tile_rect = Some(tile_rect);
        self
    }

    /// 设置零拷贝 GPU 高斯模糊与暗化层参数。
    #[must_use]
    pub const fn with_blur(mut self, blur: TextureBlurParams) -> Self {
        self.blur = blur;
        self
    }

    /// 仅设置 GPU 高斯模糊半径（`<= 0.0` 时零拷贝直通原纹理）。
    #[must_use]
    pub const fn with_blur_radius(mut self, radius: f32) -> Self {
        self.blur.radius = radius;
        self
    }

    /// 设置模糊结果之上的暗化层不透明度与 RGBA8 颜色。
    #[must_use]
    pub const fn with_blur_darken(mut self, alpha: f32, color: [u8; 4]) -> Self {
        self.blur.darken_alpha = alpha;
        self.blur.darken_color = color;
        self
    }

    /// 设置 64B 扩展 HDR 检视参数。
    #[must_use]
    pub const fn with_hdr_inspector(mut self, params: HdrInspectorParams) -> Self {
        self.hdr_inspector = Some(params);
        self
    }

    /// 设置可选 64B 扩展 HDR 检视参数（传入 `None` 关闭扩展检视）。
    #[must_use]
    pub const fn hdr_inspector(mut self, params: Option<HdrInspectorParams>) -> Self {
        self.hdr_inspector = params;
        self
    }

    /// 设置是否禁用边缘抗锯齿（置位 `PrimFlags::NO_AA`），用于紧贴无缝拼接图元避免背景渗漏。
    #[must_use]
    pub const fn with_no_aa(mut self, no_aa: bool) -> Self {
        self.no_aa = no_aa;
        self
    }

    /// 设置是否在 `sample_uv` 越界时保留原始 UV 并启用 GPU 透明边界采样（`IMAGE_FLAG_TRANSPARENT_BORDER`）。
    #[must_use]
    pub const fn with_transparent_border_uv(mut self, enabled: bool) -> Self {
        self.transparent_border_uv = enabled;
        self
    }
}

/// 绑定了身份标识的图像。
#[derive(Clone, Debug)]
pub struct ImageWidget {
    /// 控件标识。
    pub node: u64,
    /// 图像描述符。
    pub desc: ImageDesc,
}

impl WidgetDesc for ImageWidget {
    fn rect(&self) -> Rect {
        self.desc.rect
    }

    fn key(&self) -> u64 {
        self.node
    }

    fn emit(&self, state: ControlState, _glyphs: &mut [unbound_text::GlyphQuad]) -> WidgetOutput {
        emit_image(self.node, &self.desc, state)
    }
}

/// 发射单个纹理图元。
#[must_use]
pub fn emit_image(node: u64, desc: &ImageDesc, state: ControlState) -> WidgetOutput {
    emit_image_inner(node, desc, state, None)
}

/// 发射纹素可能仍在解码中的图像。
///
/// 解析器尚未就绪（或加载失败）的资源会显示为同尺寸的内凹圆角占位符，
/// 因此纹理到达时布局绝不会跳动——仅绘制内容发生变化。
#[must_use]
pub fn emit_image_with_assets(
    node: u64,
    desc: &ImageDesc,
    state: ControlState,
    resolver: &dyn ImageAssetResolver,
) -> WidgetOutput {
    emit_image_inner(node, desc, state, Some(resolver))
}

fn emit_image_inner(
    node: u64,
    desc: &ImageDesc,
    state: ControlState,
    resolver: Option<&dyn ImageAssetResolver>,
) -> WidgetOutput {
    let resolved = match desc.source {
        ImageSource::AtlasLayer {
            layer,
            natural_size,
        } => Some(ResolvedImage {
            layer,
            uv: Rect::new(0.0, 0.0, 1.0, 1.0),
            size: natural_size,
            rotate_ccw90: desc.pre_rotated_cw90,
        }),
        ImageSource::Asset(id) => resolver.and_then(|resolver| resolver.resolve(id)),
    };

    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::with_capacity(1);
    let mut inspector_params = Vec::new();
    let bounds = match resolved {
        Some(image) => {
            let rotate_ccw90 = image.rotate_ccw90 || desc.pre_rotated_cw90;
            let fit = fit_image(desc.rect, image.size, desc.fit);
            let sample = match desc.sample_uv {
                Some(uv)
                    if desc.transparent_border_uv
                        && uv.origin.x.is_finite()
                        && uv.origin.y.is_finite()
                        && uv.size.x.is_finite()
                        && uv.size.y.is_finite()
                        && uv.size.x > 0.0
                        && uv.size.y > 0.0 =>
                {
                    uv
                }
                Some(uv) => clamp_unit_uv(uv),
                None => fit.uv,
            };
            // 顺时针 90° 预旋转纹理需先把逻辑采样矩形映射回存储 UV 空间，再由着色器逆旋还原。
            let mapped_sample = if rotate_ccw90 {
                Rect::new(
                    1.0 - sample.max().y,
                    sample.origin.x,
                    sample.height(),
                    sample.width(),
                )
            } else {
                sample
            };
            // 裁剪图集子矩形而非整层：该图像只是共享图集页中的一个槽位。
            let uv = Rect::new(
                image.uv.origin.x + mapped_sample.origin.x * image.uv.width(),
                image.uv.origin.y + mapped_sample.origin.y * image.uv.height(),
                mapped_sample.width() * image.uv.width(),
                mapped_sample.height() * image.uv.height(),
            );
            // `rotate_ccw90` 下着色器先做 `vec2(1.0 - tile.y, tile.x)` 再 `mix(p0, p1)`，
            // 故逻辑水平/垂直翻转需交叉映射到存储 UV 的 V/U 轴。
            let (uv_flip_u, uv_flip_v) = if rotate_ccw90 {
                (desc.flip_y, desc.flip_x)
            } else {
                (desc.flip_x, desc.flip_y)
            };
            let (u0, u1) = if uv_flip_u {
                (uv.max().x, uv.origin.x)
            } else {
                (uv.origin.x, uv.max().x)
            };
            let (v0, v1) = if uv_flip_v {
                (uv.max().y, uv.origin.y)
            } else {
                (uv.origin.y, uv.max().y)
            };
            let opacity = if desc.opacity.is_finite() {
                desc.opacity.clamp(0.0, 1.0)
            } else {
                1.0
            };
            let mut primitive = instance(
                fit.rect,
                desc.radius,
                desc.tint,
                Token::NONE,
                0.0,
                0.0,
                PrimType::Image,
                SubElement::Content,
                desc.z,
            );
            primitive.border_token_or_tex = image.layer;
            primitive.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, opacity);
            if desc.no_aa {
                primitive.prim_type_and_flags |=
                    u32::from(unbound_gpu::data::PrimFlags::NO_AA.bits()) << 16;
            }
            primitives.push(primitive);
            let mut payload = GpuPayload::image_sampled(
                [u0, v0],
                [u1, v1],
                desc.channel_mask,
                desc.enable_alpha,
                desc.filter,
                false,
            )
            .with_image_rotate_ccw90(rotate_ccw90)
            .with_image_transparent_border(desc.transparent_border_uv);
            if let Some(hdr) = desc.hdr_inspector {
                let idx = u32::try_from(inspector_params.len()).unwrap_or(u32::MAX);
                inspector_params.push(hdr.to_gpu_params());
                payload = payload
                    .with_image_linear_input(!hdr.source_srgb)
                    .with_extended_inspector_idx(idx);
            }
            payloads.push(payload);
            fit.rect
        }
        None => {
            if desc.placeholder_when_unresolved {
                // 加载中或失败：内凹表面保留原有包围盒与圆角。
                // 交互图像悬停时改用 HOVER 薄纱，与 WinUI 缩略图占位态一致；
                // 只切换令牌而不增减图元，保持交互态的图元拓扑恒定。
                let placeholder = if desc.interactive && state.phase == PointerPhase::Hovered {
                    Token::HOVER
                } else {
                    Token::SURFACE_SUNKEN
                };
                primitives.push(instance(
                    desc.rect,
                    desc.radius,
                    placeholder,
                    Token::NONE,
                    0.0,
                    0.0,
                    PrimType::RoundedRect,
                    SubElement::Background,
                    desc.z,
                ));
                payloads.push(GpuPayload {
                    p0: [0.0; 2],
                    p1: [0.0; 2],
                    p2: [0.0, 0.0],
                    line_width: 0.0,
                    extra: 0,
                    flags: 0,
                    _reserved: [0; 3],
                });
            }
            desc.rect
        }
    };

    // 纹理图元将边框槽位用于传递纹理层索引，因此边框作为带相同圆角的独立描边绘制在上方。
    if desc.border_width > 0.0 && desc.border_color != Token::NONE {
        let opacity = if desc.opacity.is_finite() {
            desc.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let mut border = instance(
            bounds,
            desc.radius,
            Token::NONE,
            desc.border_color,
            desc.border_width,
            0.0,
            PrimType::RoundedRect,
            SubElement::Border,
            desc.z,
        );
        border.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(desc.z, opacity);
        primitives.push(border);
    }

    let hit = (desc.interactive && !state.disabled).then(|| {
        HitRegion::new(node, IMAGE_LAYER, u32::from(desc.z), desc.rect)
            .with_shape(Shape::Rounded { radii: desc.radius, corner_n: 2.0 })
    });
    let mut a11y = A11yNode::new(
        Role::Image,
        if desc.alt.is_empty() {
            String::new()
        } else {
            desc.alt.clone()
        },
        desc.rect,
    )
    .disabled(state.disabled);
    if desc.interactive {
        a11y = a11y.clickable();
    }

    WidgetOutput {
        primitives,
        payloads,
        inspector_params,
        hit,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

/// 九宫格图像：按固定边缘内边距拉伸的纹理。
#[derive(Clone, Debug, PartialEq)]
pub struct NinePatchDesc {
    /// 目标包围盒。
    pub rect: Rect,
    /// 纹理自然尺寸（像素）。
    pub natural_size: Vec2,
    /// 图集中的纹理层索引。
    pub texture_layer: u32,
    /// 纹理像素中的内边距：左、上、右、下。
    pub patch: [f32; 4],
    /// 着色色调；[`Token::NONE`] 表示保持纹理原色。
    pub tint: Token,
    /// 无障碍描述。
    pub alt: String,
    /// 绘制顺序键。
    pub z: u16,
}

impl NinePatchDesc {
    #[must_use]
    pub fn new(rect: Rect, natural_size: Vec2, texture_layer: u32, patch: [f32; 4]) -> Self {
        Self {
            rect,
            natural_size,
            texture_layer,
            patch,
            tint: Token::NONE,
            alt: String::new(),
            z: 690,
        }
    }

    /// 九个目标单元格，从左上角起按行主序排列。
    #[must_use]
    pub fn cells(&self) -> [Rect; 9] {
        let (columns, rows) = self.spans();
        let mut cells = [Rect::ZERO; 9];
        for row in 0..3 {
            for column in 0..3 {
                cells[row * 3 + column] = Rect::new(
                    columns[column].0,
                    rows[row].0,
                    columns[column].1,
                    rows[row].1,
                );
            }
        }
        cells
    }

    /// 九个 UV 单元格，从左上角起按行主序排列。
    #[must_use]
    pub fn uvs(&self) -> [Rect; 9] {
        let nw = self.natural_size.x.max(1.0);
        let nh = self.natural_size.y.max(1.0);
        let left = self.patch[0].clamp(0.0, nw);
        let top = self.patch[1].clamp(0.0, nh);
        let right = self.patch[2].clamp(0.0, nw - left);
        let bottom = self.patch[3].clamp(0.0, nh - top);
        let columns = [
            (0.0, left / nw),
            (left / nw, (1.0 - (left + right) / nw).max(0.0)),
            (1.0 - right / nw, right / nw),
        ];
        let rows = [
            (0.0, top / nh),
            (top / nh, (1.0 - (top + bottom) / nh).max(0.0)),
            (1.0 - bottom / nh, bottom / nh),
        ];
        let mut cells = [Rect::ZERO; 9];
        for row in 0..3 {
            for column in 0..3 {
                cells[row * 3 + column] = Rect::new(
                    columns[column].0,
                    rows[row].0,
                    columns[column].1,
                    rows[row].1,
                );
            }
        }
        cells
    }

    /// 三列与三行的 `(position, length)` 区间。
    fn spans(&self) -> ([Span; 3], [Span; 3]) {
        let width = if self.rect.width().is_finite() {
            self.rect.width().max(0.0)
        } else {
            0.0
        };
        let height = if self.rect.height().is_finite() {
            self.rect.height().max(0.0)
        } else {
            0.0
        };
        let left = self.patch[0].clamp(0.0, width);
        let top = self.patch[1].clamp(0.0, height);
        let right = self.patch[2].clamp(0.0, (width - left).max(0.0));
        let bottom = self.patch[3].clamp(0.0, (height - top).max(0.0));
        let middle = (width - left - right).max(0.0);
        let middle_h = (height - top - bottom).max(0.0);
        let x0 = self.rect.origin.x;
        let y0 = self.rect.origin.y;
        (
            [(x0, left), (x0 + left, middle), (x0 + left + middle, right)],
            [
                (y0, top),
                (y0 + top, middle_h),
                (y0 + top + middle_h, bottom),
            ],
        )
    }
}

/// 为九宫格图像发射九个按 UV 切分的纹理图元。
#[must_use]
pub fn emit_nine_patch(_node: u64, desc: &NinePatchDesc, state: ControlState) -> WidgetOutput {
    let cells = desc.cells();
    let uvs = desc.uvs();
    let mut primitives = Vec::with_capacity(9);
    let mut payloads = Vec::with_capacity(9);
    for (cell, uv) in cells.iter().zip(uvs.iter()) {
        let mut primitive = instance(
            *cell,
            [0.0; 4],
            desc.tint,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Image,
            SubElement::Content,
            desc.z,
        );
        primitive.border_token_or_tex = desc.texture_layer;
        primitive.extra_payload_idx = payloads.len() as u32;
        primitives.push(primitive);
        payloads.push(GpuPayload {
            p0: [uv.origin.x, uv.origin.y],
            p1: [uv.max().x, uv.max().y],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        });
    }

    let a11y = A11yNode::new(Role::Image, desc.alt.clone(), desc.rect).disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_rect() -> Rect {
        Rect::new(0.0, 0.0, 200.0, 100.0)
    }

    #[test]
    fn contain_letterboxes_and_keeps_the_aspect_ratio() {
        let fit = fit_image(box_rect(), Vec2::new(100.0, 100.0), ObjectFit::Contain);
        assert_eq!(fit.rect, Rect::new(50.0, 0.0, 100.0, 100.0));
        assert_eq!(fit.uv, Rect::new(0.0, 0.0, 1.0, 1.0));
    }

    #[test]
    fn cover_crops_the_texture_instead_of_stretching_it() {
        let fit = fit_image(box_rect(), Vec2::new(100.0, 100.0), ObjectFit::Cover);
        assert_eq!(fit.rect, box_rect());
        assert_eq!(fit.uv.width(), 1.0);
        assert!((fit.uv.height() - 0.5).abs() < 1e-6);
        assert!((fit.uv.origin.y - 0.25).abs() < 1e-6);
    }

    #[test]
    fn fill_uses_the_whole_texture() {
        let fit = fit_image(box_rect(), Vec2::new(64.0, 64.0), ObjectFit::Fill);
        assert_eq!(fit.rect, box_rect());
        assert_eq!(fit.uv, Rect::new(0.0, 0.0, 1.0, 1.0));
    }

    #[test]
    fn an_explicit_sample_uv_replaces_the_fit_region_and_is_clamped() {
        let desc = ImageDesc::new(box_rect(), Vec2::new(200.0, 100.0), 2)
            .with_fit(ObjectFit::Fill)
            .with_sample_uv(Rect::new(0.5, 0.25, 1.0, 1.0));
        let output = emit_image(3, &desc, ControlState::default());
        assert_eq!(output.primitives[0].size, [200.0, 100.0]);
        assert_eq!(output.payloads[0].p0, [0.5, 0.25]);
        assert_eq!(output.payloads[0].p1, [1.0, 1.0]);
    }

    #[test]
    fn an_out_of_bounds_sample_uv_degrades_to_the_whole_texture() {
        let desc = ImageDesc::new(box_rect(), Vec2::new(200.0, 100.0), 2)
            .with_sample_uv(Rect::new(2.0, 2.0, 1.0, 1.0));
        let output = emit_image(3, &desc, ControlState::default());
        assert_eq!(output.payloads[0].p0, [0.0, 0.0]);
        assert_eq!(output.payloads[0].p1, [1.0, 1.0]);
    }

    #[test]
    fn natural_size_is_never_upscaled() {
        let fit = fit_image(box_rect(), Vec2::new(40.0, 20.0), ObjectFit::None);
        assert_eq!(fit.rect.size, Vec2::new(40.0, 20.0));
        assert_eq!(fit.rect.origin, Vec2::new(80.0, 40.0));
    }

    #[test]
    fn an_empty_or_zero_sized_image_degrades_to_the_box() {
        let fit = fit_image(box_rect(), Vec2::ZERO, ObjectFit::Cover);
        assert_eq!(fit.rect, box_rect());
        assert_eq!(fit.uv, Rect::new(0.0, 0.0, 1.0, 1.0));
    }

    #[test]
    fn the_emitter_writes_the_uv_payload_and_the_texture_layer() {
        let desc = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 7)
            .with_fit(ObjectFit::Cover)
            .with_alt("portrait");
        let output = emit_image(3, &desc, ControlState::default());
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.primitives[0].border_token_or_tex, 7);
        assert_eq!(output.payloads[0].p0, [0.0, 0.25]);
        assert_eq!(output.payloads[0].p1, [1.0, 0.75]);
        assert_eq!(
            output.a11y.as_ref().map(|node| node.role),
            Some(Role::Image)
        );
        assert_eq!(output.a11y.as_ref().unwrap().label, "portrait");
        assert!(output.hit.is_none(), "a decorative image is not pickable");
    }

    #[test]
    fn an_interactive_image_is_pickable_unless_disabled() {
        let mut desc = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 1);
        desc.interactive = true;
        let output = emit_image(3, &desc, ControlState::default());
        assert!(output.hit.is_some());
        let disabled = ControlState {
            disabled: true,
            ..ControlState::default()
        };
        assert!(emit_image(3, &desc, disabled).hit.is_none());
    }

    struct NoImages;

    impl ImageAssetResolver for NoImages {
        fn resolve(&self, _id: AssetId) -> Option<ResolvedImage> {
            None
        }
    }

    struct OneImage(ResolvedImage);

    impl ImageAssetResolver for OneImage {
        fn resolve(&self, _id: AssetId) -> Option<ResolvedImage> {
            Some(self.0)
        }
    }

    #[test]
    fn an_unresolved_asset_paints_a_sunken_placeholder_of_the_same_box() {
        let desc = ImageDesc::new(box_rect(), Vec2::new(64.0, 64.0), 0)
            .with_radius(12.0)
            .with_asset(AssetId(4));
        let output = emit_image_with_assets(3, &desc, ControlState::default(), &NoImages);
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.primitives[0].prim_type(), PrimType::RoundedRect);
        assert_eq!(
            output.primitives[0].fill_token_or_uv,
            u32::from(Token::SURFACE_SUNKEN.raw())
        );
        assert_eq!(output.primitives[0].size, [200.0, 100.0]);
        assert_eq!(output.payloads.len(), 1);
    }

    #[test]
    fn a_ready_asset_becomes_a_textured_quad_with_the_atlas_sub_rect() {
        let desc = ImageDesc::new(box_rect(), Vec2::new(64.0, 64.0), 0).with_asset(AssetId(9));
        let resolved = OneImage(ResolvedImage {
            layer: 5,
            uv: Rect::new(0.25, 0.5, 0.5, 0.25),
            size: Vec2::new(64.0, 32.0),
            rotate_ccw90: false,
        });
        let output = emit_image_with_assets(3, &desc, ControlState::default(), &resolved);
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.primitives[0].prim_type(), PrimType::Image);
        assert_eq!(output.primitives[0].border_token_or_tex, 5);
        // `Fill` 采样整张图像，因此载荷即为图集矩形。
        assert_eq!(output.payloads[0].p0, [0.25, 0.5]);
        assert_eq!(output.payloads[0].p1, [0.75, 0.75]);
        assert!(!output.payloads[0].image_rotate_ccw90());
    }

    #[test]
    fn prerotated_portrait_asset_fits_upright_and_sets_ccw90_flag() {
        let portrait_box = Rect::new(0.0, 0.0, 120.0, 240.0);
        let desc = ImageDesc::new(portrait_box, Vec2::new(120.0, 240.0), 0)
            .with_asset(AssetId(11))
            .with_fit(ObjectFit::Contain);
        let resolved = OneImage(ResolvedImage {
            layer: 7,
            uv: Rect::new(0.0, 0.0, 0.5, 0.25),
            size: Vec2::new(128.0, 256.0),
            rotate_ccw90: true,
        });
        let output = emit_image_with_assets(4, &desc, ControlState::default(), &resolved);
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.primitives[0].size, [120.0, 240.0]);
        assert!(output.payloads[0].image_rotate_ccw90());
        assert_eq!(output.payloads[0].p0, [0.0, 0.0]);
        assert_eq!(output.payloads[0].p1, [0.5, 0.25]);
    }

    #[test]
    fn image_channel_mask_and_enable_alpha_encode_into_payload_flags() {
        let desc = ImageDesc::new(box_rect(), Vec2::new(64.0, 64.0), 3)
            .with_channel_mask(ImageChannelMask::Alpha)
            .with_enable_alpha(false);
        let output = emit_image(7, &desc, ControlState::default());
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.payloads.len(), 1);
        assert_eq!(
            output.payloads[0].flags,
            (ImageChannelMask::Alpha as u32) | unbound_gpu::data::IMAGE_FLAG_DISABLE_ALPHA
        );
    }

    #[test]
    fn image_flip_and_opacity_encode_into_uv_and_z_opacity() {
        let desc = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 4)
            .with_fit(ObjectFit::Fill)
            .with_flip_x(true)
            .with_flip_y(false)
            .with_opacity(0.5);
        let out = emit_image(8, &desc, ControlState::default());
        assert_eq!(out.primitives.len(), 1);
        assert!((out.primitives[0].opacity() - 0.5).abs() < 1e-3);
        assert_eq!(out.payloads[0].p0, [1.0, 0.0]);
        assert_eq!(out.payloads[0].p1, [0.0, 1.0]);

        // 顺时针 90° 预旋转纹理下，逻辑 `flip_x` 必须映射到 V 轴翻转，逻辑 `flip_y` 映射到 U 轴翻转。
        let rotated_desc = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 4)
            .with_fit(ObjectFit::Fill)
            .with_pre_rotated_cw90(true)
            .with_flip_x(true)
            .with_flip_y(false)
            .with_rotation(0.25)
            .with_tiling_mode(TilingMode::Mirror)
            .with_tiling_viewport(Rect::new(0.0, 0.0, 400.0, 300.0))
            .with_tile_rect(Rect::new(10.0, 20.0, 80.0, 80.0));
        assert_eq!(rotated_desc.rotation, 0.25);
        assert_eq!(rotated_desc.tiling_mode, TilingMode::Mirror);
        assert_eq!(
            rotated_desc.tiling_viewport,
            Some(Rect::new(0.0, 0.0, 400.0, 300.0))
        );
        assert_eq!(
            rotated_desc.tile_rect,
            Some(Rect::new(10.0, 20.0, 80.0, 80.0))
        );
        let out_rot = emit_image(9, &rotated_desc, ControlState::default());
        assert!(out_rot.payloads[0].image_rotate_ccw90());
        assert_eq!(out_rot.payloads[0].p0, [0.0, 1.0]);
        assert_eq!(out_rot.payloads[0].p1, [1.0, 0.0]);
    }

    #[test]
    fn image_with_flip_sets_both_axes_and_swaps_uv_bounds() {
        let desc = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 4)
            .with_fit(ObjectFit::Fill)
            .with_flip(true, true);
        assert!(desc.flip_x);
        assert!(desc.flip_y);
        let out = emit_image(10, &desc, ControlState::default());
        assert_eq!(out.payloads[0].p0, [1.0, 1.0]);
        assert_eq!(out.payloads[0].p1, [0.0, 0.0]);

        let reset = desc.with_flip(false, true);
        assert!(!reset.flip_x);
        assert!(reset.flip_y);
        let out_y = emit_image(11, &reset, ControlState::default());
        assert_eq!(out_y.payloads[0].p0, [0.0, 1.0]);
        assert_eq!(out_y.payloads[0].p1, [1.0, 0.0]);
    }

    #[test]
    fn image_blur_builders_configure_radius_and_darken_symmetrically() {
        let default_desc = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 1);
        assert_eq!(default_desc.blur, TextureBlurParams::NONE);
        assert!(default_desc.blur.is_passthrough());

        let via_params = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 1)
            .with_blur(TextureBlurParams::new(24.0).with_darken(0.4, [12, 18, 24, 255]));
        assert!((via_params.blur.radius - 24.0).abs() < 1e-6);
        assert!((via_params.blur.darken_alpha - 0.4).abs() < 1e-6);
        assert_eq!(via_params.blur.darken_color, [12, 18, 24, 255]);

        let via_chain = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 1)
            .with_blur_radius(18.0)
            .with_blur_darken(0.35, [8, 10, 12, 200]);
        assert!((via_chain.blur.radius - 18.0).abs() < 1e-6);
        assert!((via_chain.blur.darken_alpha - 0.35).abs() < 1e-6);
        assert_eq!(via_chain.blur.darken_color, [8, 10, 12, 200]);
        assert!(!via_chain.blur.is_passthrough());
        assert!(via_chain.blur.has_darken());
    }

    #[test]
    fn image_hdr_inspector_emits_params_and_flag_without_breaking_default() {
        let plain = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 4);
        assert!(plain.hdr_inspector.is_none());
        let plain_out = emit_image(12, &plain, ControlState::default());
        assert!(plain_out.inspector_params.is_empty());
        assert!(!plain_out.payloads[0].image_has_extended_inspector());

        let hdr = HdrInspectorParams {
            exposure_ev: 1.5,
            source_srgb: false,
            ..HdrInspectorParams::default()
        };
        let desc = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 4).with_hdr_inspector(hdr);
        assert_eq!(desc.hdr_inspector, Some(hdr));
        let out = emit_image(13, &desc, ControlState::default());
        assert_eq!(out.inspector_params.len(), 1);
        assert_eq!(out.inspector_params[0], hdr.to_gpu_params());
        assert_eq!(out.payloads[0].image_extended_inspector_idx(), Some(0));
        assert!(out.payloads[0].image_linear_input());

        let cleared = desc.hdr_inspector(None);
        assert!(cleared.hdr_inspector.is_none());
    }

    #[test]
    fn image_with_no_aa_sets_prim_flag() {
        let plain = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 4);
        assert!(!plain.no_aa);
        let plain_out = emit_image(14, &plain, ControlState::default());
        assert_eq!(
            ((plain_out.primitives[0].prim_type_and_flags >> 16) as u16)
                & unbound_gpu::data::PrimFlags::NO_AA.bits(),
            0
        );

        let hard = plain.with_no_aa(true);
        assert!(hard.no_aa);
        let hard_out = emit_image(15, &hard, ControlState::default());
        assert_ne!(
            ((hard_out.primitives[0].prim_type_and_flags >> 16) as u16)
                & unbound_gpu::data::PrimFlags::NO_AA.bits(),
            0
        );
    }

    #[test]
    fn transparent_border_uv_preserves_oob_rect_and_sets_gpu_flag() {
        let oob = Rect::new(-0.5, -0.25, 2.0, 1.5);
        let desc = ImageDesc::new(box_rect(), Vec2::new(100.0, 100.0), 4)
            .with_fit(ObjectFit::Fill)
            .with_sample_uv(oob)
            .with_transparent_border_uv(true);
        let out = emit_image(16, &desc, ControlState::default());
        assert_eq!(out.payloads[0].p0, [-0.5, -0.25]);
        assert_eq!(out.payloads[0].p1, [1.5, 1.25]);
        assert!(out.payloads[0].image_transparent_border());
    }
}
