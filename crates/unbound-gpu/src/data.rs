//! CPU ⇄ GPU 内存协议。
//!
//! 此处所有结构体均为 `#[repr(C)]`、`Pod`，并按 CPU 缓存行大小对齐：
//!
//! * 单个图元绝不跨越两条缓存行（1 个实例 == 1 条 64B 缓存行）；
//! * 着色器只需单条 `shl 6` 指令即可索引 `primitives[i]`；
//! * `FramePushConstants` 精简紧凑，远低于所有实现保证的 128B Push Constant 下限。
//!
//! 字段偏移由单元测试锁定：若无意中调整字段顺序，会导致难以察觉的渲染损坏。

use bytemuck::{Pod, Zeroable};

use unbound_math::corner::{
    CORNER_N_ROUND, canonicalize_corner_n, decode_corner_n_u6, encode_corner_n_u6,
};
use unbound_math::{f16_to_f32, f32_to_f16};

/// 单个 [`GpuPrimitiveInstance`] 的字节数——亦为全引擎调优所依据的缓存行大小。
pub const PRIMITIVE_STRIDE: usize = 64;

/// 图元类型，打包存储在 `prim_type_and_flags` 的低 8 位。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PrimType {
    /// 带可选边框与解析阴影的圆角矩形。
    #[default]
    RoundedRect = 0,
    /// 纹理四边形（图像图集页，Bindless 图层索引存放在边框槽位）。
    Image = 1,
    /// 采样 `Atlas_R8` 的字形四边形（支持亚像素相位）。
    Glyph = 2,
    /// 来自 `Atlas_RGBA8` 的彩色字形（Emoji / MTSDF）。
    GlyphColor = 3,
    /// 以紧凑有向包围盒（OBB）渲染的二次 Bézier 曲线段。
    Curve = 4,
    /// 空心圆角矩形，用于焦点环与选区轮廓。
    Stroke = 5,
    /// 纯阴影实例（无填充），用于独立浮层。
    Shadow = 6,
    /// 实心分隔线。
    Line = 7,
    /// 单图元程序化解析抗锯齿网格（次/主两级网格线由片元着色器求值）。
    ProceduralGrid = 8,
    /// 任意填充三角形（顶点存放在 `GpuPayload::{p0, p1, p2}`，供任意多边形三角剖分使用）。
    Triangle = 9,
    /// 单图元解析圆弧（圆心、半径、中心角与半扫角存放在 `GpuPayload`，无分段接缝）。
    Arc = 10,
    /// 单图元外凹圆角（用于壳层标签页底部与下方表面衔接的向外平滑圆角）。
    ConcaveCorner = 11,
}

impl PrimType {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Image,
            2 => Self::Glyph,
            3 => Self::GlyphColor,
            4 => Self::Curve,
            5 => Self::Stroke,
            6 => Self::Shadow,
            7 => Self::Line,
            8 => Self::ProceduralGrid,
            9 => Self::Triangle,
            10 => Self::Arc,
            11 => Self::ConcaveCorner,
            _ => Self::RoundedRect,
        }
    }

    /// 当图元的片元着色器需要读取字形图集并应用伽马/字干粗细补偿时返回 true。
    #[must_use]
    pub const fn is_text(self) -> bool {
        matches!(self, Self::Glyph | Self::GlyphColor)
    }
}

/// 混合模式，打包存储在 `prim_type_and_flags` 的第 8..=9 位（2-bit，第 10..=15 位存储 6-bit 超椭圆圆角编码）。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlendMode {
    /// 标准 Source-Over 混合（GPU 侧按非预乘输入处理）。
    #[default]
    Normal = 0,
    /// 加法混合（Additive）——用于光标拖尾与诊断覆盖层。
    Additive = 1,
    /// 正片叠底（Multiply）——用于画布正片叠底图层。
    Multiply = 2,
    /// 替换模式（Replace）——完全不混合（不透明核心预 Pass 仅写深度，
    /// 关闭 MSAA 时的首个不透明层也可使用替换模式）。
    Replace = 3,
}

impl BlendMode {
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Additive,
            2 => Self::Multiply,
            3 => Self::Replace,
            _ => Self::Normal,
        }
    }
}

/// 单个组件内部的子元素顺序（排序键的第 7..0 位）。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubElement {
    #[default]
    Shadow = 0,
    Background = 1,
    Content = 2,
    InnerShadow = 3,
    Border = 4,
    FocusRing = 5,
}

/// Portal / Pass 图层，位于 64 位排序键的最高 8 位。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PassLayer {
    #[default]
    Canvas = 0,
    Ui = 1,
    /// 下拉菜单、工具提示、右键菜单。
    Overlay = 2,
    /// 模态对话框。
    Modal = 3,
    /// 调试/诊断覆盖层始终置顶。
    Debug = 255,
}

impl PassLayer {
    /// Portal 从第 2 层开始，最高可达 254。
    #[must_use]
    pub const fn portal(depth: u8) -> Self {
        // `depth` 钳制在 254，使 255 始终保留给诊断覆盖层。
        if depth > 254 {
            Self::Debug
        } else {
            Self::from_u8(2u8.saturating_add(depth))
        }
    }

    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Canvas,
            1 => Self::Ui,
            255 => Self::Debug,
            _ => Self::Overlay,
        }
    }
}

/// 帧 Push Constant 头部——每帧唯一的 CPU→GPU 载荷。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct FramePushConstants {
    /// `GpuPrimitiveInstance` 数组的物理设备地址（BDA）。
    pub primitives_bda: u64,
    /// `GpuTransform` 数组的物理设备地址（BDA）。
    pub transforms_bda: u64,
    /// `GpuClipNode` 数组的物理设备地址（BDA）。
    pub clips_bda: u64,
    /// RGBA16F 主题颜色查找表（LUT）的物理设备地址。
    pub theme_lut_bda: u64,
    /// 曲线/渐变载荷数组的物理设备地址。
    pub payloads_bda: u64,
    /// 包含相机原点的世界 chunk ID。
    pub camera_chunk: [i32; 2],
    /// 相机在该 chunk 内的局部位置，范围 `[0, 4096)`。
    pub camera_local: [f32; 2],
    /// 物理像素视口尺寸。
    pub viewport_size: [f32; 2],
    /// 画布缩放因子（1.0 == 100%）。
    pub camera_zoom: f32,
    /// 操作系统 DPI × 应用缩放比。
    pub dpi_scale: f32,
}

impl FramePushConstants {
    /// Push Constant 范围大小契约。
    pub const SIZE: u32 = core::mem::size_of::<Self>() as u32;
}

/// 单个 64 字节图元实例，字段排布严格对齐缓存行。
#[repr(C, align(64))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuPrimitiveInstance {
    /// 世界 chunk ID。静态 UI 图元恒为 `[0, 0]`。
    pub chunk_id: [i32; 2],
    /// 在 chunk 内的局部坐标，范围 `[0.0, 4096.0)`。
    pub local_pos: [f32; 2],
    /// 逻辑像素尺寸。
    pub size: [f32; 2],
    /// 四角圆角半径：左上、右上、右下、左下（f16）。
    pub corner_radii: [u16; 4],
    /// 边框宽度（f16）。
    pub border_width: u16,
    /// 解析阴影模糊半径（f16，0 表示无阴影）。
    pub shadow_blur: u16,
    /// `transforms_bda` 中的索引；第 31 位标记是否处于动画中。
    pub transform_idx: u32,
    /// `clips_bda` 中的索引。
    pub clip_idx: u32,
    /// 主题颜色令牌或打包后的图集 UV 索引。
    pub fill_token_or_uv: u32,
    /// 边框颜色令牌或 Bindless 纹理/图集图层索引。
    pub border_token_or_tex: u32,
    /// `[8 位类型 (0..=7) | 2 位混合模式 (8..=9) | 6 位超椭圆圆角编码 (10..=15) | 16 位标志 (16..=31)]`。
    pub prim_type_and_flags: u32,
    /// `[16 位归一化深度 | 16 位 UNORM 不透明度]`。
    pub z_and_opacity: u32,
    /// 曲线与渐变在 `payloads_bda` 中的索引。
    pub extra_payload_idx: u32,
}

/// `transform_idx` 的第 31 位：图元正在动画中，必须跳过整数像素对齐。
pub const TRANSFORM_ANIMATED_BIT: u32 = 1 << 31;
/// 剥离动画标志位以提取真实变换表索引的掩码。
pub const TRANSFORM_INDEX_MASK: u32 = !TRANSFORM_ANIMATED_BIT;

/// `prim_type_and_flags` 中 6-bit 超椭圆圆角指数编码的位偏移（bits `10..=15`）。
const CORNER_CURVE_SHIFT: u32 = 10;
/// `prim_type_and_flags` 中 6-bit 超椭圆圆角指数编码的未移位掩码。
const CORNER_CURVE_MASK: u32 = 0x3F;

impl GpuPrimitiveInstance {
    /// 打包 `prim_type_and_flags` 字（`corner_curve_u6` 默认为 `0`，即标准圆弧 $n = 2.0$）。
    #[must_use]
    pub const fn pack_type(prim: PrimType, blend: BlendMode, flags: u16) -> u32 {
        (prim as u32) | (((blend as u32) & 0x03) << 8) | ((flags as u32) << 16)
    }

    /// 解包为 `(type, blend, flags)`（忽略 bits `10..=15` 的超椭圆圆角编码）。
    #[must_use]
    pub const fn unpack_type(word: u32) -> (PrimType, BlendMode, u16) {
        (
            PrimType::from_u8((word & 0xff) as u8),
            BlendMode::from_u8(((word >> 8) & 0x03) as u8),
            (word >> 16) as u16,
        )
    }

    #[inline]
    #[must_use]
    pub const fn prim_type(&self) -> PrimType {
        PrimType::from_u8((self.prim_type_and_flags & 0xff) as u8)
    }

    #[inline]
    #[must_use]
    pub const fn blend_mode(&self) -> BlendMode {
        BlendMode::from_u8(((self.prim_type_and_flags >> 8) & 0x03) as u8)
    }

    /// 读取 `prim_type_and_flags` 第 `10..=15` 位打包的 6-bit 超椭圆圆角编码（`0..=63`）。
    #[inline]
    #[must_use]
    pub const fn corner_curve_code(&self) -> u8 {
        ((self.prim_type_and_flags >> CORNER_CURVE_SHIFT) & CORNER_CURVE_MASK) as u8
    }

    /// 解码图元携带的超椭圆圆角指数 $n \in [1.0, 10.0]$（默认编码 `0` 解码为 `2.0`）。
    #[inline]
    #[must_use]
    pub fn corner_n(&self) -> f32 {
        decode_corner_n_u6(self.corner_curve_code())
    }

    /// 写入图元的超椭圆圆角指数 $n$（经 6-bit 量化后写入 `prim_type_and_flags` 第 `10..=15` 位）。
    #[inline]
    pub fn set_corner_n(&mut self, n: f32) {
        let code = u32::from(encode_corner_n_u6(n)) & CORNER_CURVE_MASK;
        self.prim_type_and_flags = (self.prim_type_and_flags
            & !(CORNER_CURVE_MASK << CORNER_CURVE_SHIFT))
            | (code << CORNER_CURVE_SHIFT);
    }

    /// 以链式风格设置超椭圆圆角指数 $n$ 并返回自身。
    #[inline]
    #[must_use]
    pub fn with_corner_n(mut self, n: f32) -> Self {
        self.set_corner_n(n);
        self
    }

    /// 判断图元是否标记了 [`PrimFlags::CORNER_EXEMPT`]（豁免全局圆角风格覆盖）。
    #[inline]
    #[must_use]
    pub const fn is_corner_exempt(&self) -> bool {
        (((self.prim_type_and_flags >> 16) as u16) & PrimFlags::CORNER_EXEMPT.bits()) != 0
    }

    /// 置位 [`PrimFlags::CORNER_EXEMPT`]（对应 `prim_type_and_flags` 全局第 31 位）并返回自身。
    #[inline]
    #[must_use]
    pub const fn with_corner_exempt(mut self) -> Self {
        self.prim_type_and_flags |= (PrimFlags::CORNER_EXEMPT.bits() as u32) << 16;
        self
    }

    /// 判断图元是否为使用指定非空主题色令牌的可见实心填充图元。
    ///
    /// 排除 `Token::NONE`、`opacity == 0` 的不可见图元、直接 RGBA / 渐变 / 棋盘格填充，
    /// 以及非实心填充类型（如 `PrimType::Stroke` 焦点环、`Shadow`、`Image`、`Glyph`、
    /// `GlyphColor`、`ProceduralGrid`），避免测试仅凭 `p.size == rect` 误命中 `focus_ring`
    /// 等描边或透明图元。
    #[inline]
    #[must_use]
    pub const fn is_filled_with(&self, token: unbound_theme::Token) -> bool {
        if token.raw() == unbound_theme::Token::NONE.raw() {
            return false;
        }
        if (self.z_and_opacity & 0xffff) == 0 {
            return false;
        }
        let flags = (self.prim_type_and_flags >> 16) as u16;
        let non_token_fill_mask = PrimFlags::DIRECT_RGBA_FILL.bits()
            | PrimFlags::GRADIENT_LINEAR.bits()
            | PrimFlags::GRADIENT_RADIAL.bits()
            | PrimFlags::CHECKERBOARD.bits();
        if (flags & non_token_fill_mask) != 0 {
            return false;
        }
        let is_solid_prim = matches!(
            self.prim_type(),
            PrimType::RoundedRect
                | PrimType::Curve
                | PrimType::Line
                | PrimType::Triangle
                | PrimType::Arc
                | PrimType::ConcaveCorner
        );
        is_solid_prim && self.fill_token_or_uv == token.raw() as u32
    }

    /// `[16 位深度 | 16 位不透明度]`。
    #[must_use]
    pub const fn pack_z_opacity(depth: u16, opacity: f32) -> u32 {
        let clamped = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let o = (clamped * 65535.0 + 0.5) as u32;
        ((depth as u32) << 16) | (o & 0xffff)
    }

    #[inline]
    #[must_use]
    pub const fn depth_u16(&self) -> u16 {
        (self.z_and_opacity >> 16) as u16
    }

    /// 从 UNORM16 解码的 `[0, 1]` 不透明度。
    #[inline]
    #[must_use]
    pub fn opacity(&self) -> f32 {
        (self.z_and_opacity & 0xffff) as f32 / 65535.0
    }

    /// `[0, 1]` 反向 Z 深度（1.0 == 最近）。
    #[inline]
    #[must_use]
    pub fn depth(&self) -> f32 {
        self.depth_u16() as f32 / 65535.0
    }

    /// 当图元参与独立动画通道时返回 true。
    #[inline]
    #[must_use]
    pub const fn is_animated(&self) -> bool {
        self.transform_idx & TRANSFORM_ANIMATED_BIT != 0
    }

    /// 剥离动画标志位后的真实变换表索引。
    #[inline]
    #[must_use]
    pub const fn transform_index(&self) -> u32 {
        self.transform_idx & TRANSFORM_INDEX_MASK
    }

    #[inline]
    #[must_use]
    pub fn radii(&self) -> [f32; 4] {
        [
            f16_to_f32(self.corner_radii[0]),
            f16_to_f32(self.corner_radii[1]),
            f16_to_f32(self.corner_radii[2]),
            f16_to_f32(self.corner_radii[3]),
        ]
    }

    #[inline]
    pub fn set_radii(&mut self, radii: [f32; 4]) {
        self.corner_radii = [
            f32_to_f16(radii[0]),
            f32_to_f16(radii[1]),
            f32_to_f16(radii[2]),
            f32_to_f16(radii[3]),
        ];
    }

    #[inline]
    #[must_use]
    pub fn border_width(&self) -> f32 {
        f16_to_f32(self.border_width)
    }

    #[inline]
    pub fn set_border_width(&mut self, w: f32) {
        self.border_width = f32_to_f16(w);
    }

    #[inline]
    #[must_use]
    pub fn shadow_blur(&self) -> f32 {
        f16_to_f32(self.shadow_blur)
    }

    #[inline]
    pub fn set_shadow_blur(&mut self, b: f32) {
        self.shadow_blur = f32_to_f16(b);
    }

    /// chunk 局部空间下的轴对齐包围盒，已按阴影模糊半径外扩，确保剔除计算着色器保留纯阴影几何体。
    #[inline]
    #[must_use]
    pub fn bounds_with_shadow(&self) -> ([f32; 2], [f32; 2]) {
        let pad = self.shadow_blur() * 3.0;
        (
            [self.local_pos[0] - pad, self.local_pos[1] - pad],
            [
                self.local_pos[0] + self.size[0] + pad,
                self.local_pos[1] + self.size[1] + pad,
            ],
        )
    }
}

/// 80B 裁剪节点：一个折叠后的硬裁剪 AABB 外加**两个**超椭圆圆角父级槽位。
///
/// 字段顺序与 `common.slang` 中的 `ClipNode` **完全一致**。宽成员须置于前方，
/// 因为 std430 要求 `vec4` 按 16 字节对齐；尾部追加 `corner_n: [f32; 2]` 与 `_pad: [u32; 2]`
/// 锁定总长 80B 且无隐式填充（`Pod` 契约）。
#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct GpuClipNode {
    /// 折叠后的硬裁剪矩形 `(min_x, min_y, max_x, max_y)`。
    pub aabb_clip: [f32; 4],
    /// 第一个圆角父级 `(center_x, center_y, half_w, half_h)`。
    pub rounded_clip_0: [f32; 4],
    /// 第二个圆角父级。
    pub rounded_clip_1: [f32; 4],
    /// 第一个圆角父级的四个圆角半径（f16）。
    pub radii_0: [u16; 4],
    /// 第二个圆角父级的四个圆角半径（f16）。
    pub radii_1: [u16; 4],
    /// 两个圆角父级槽位的超椭圆圆角指数 `[slot0_n, slot1_n]`（默认 `[2.0, 2.0]`）。
    pub corner_n: [f32; 2],
    /// 显式尾部填充，保持 16 字节对齐与总长 80B。
    pub _pad: [u32; 2],
}

/// `GpuClipNode` 圆角槽位无操作哨兵矩形（与片元着色器 `half_size >= 1.0e8` 短路约定一致）。
pub const NOOP_ROUNDED_CLIP: [f32; 4] = [0.0, 0.0, 1.0e9, 1.0e9];

/// 判定 `GpuClipNode` 圆角槽位是否为有限裁剪矩形（非 `1.0e9` 无操作哨兵）。
#[inline]
#[must_use]
pub const fn is_finite_rounded_clip(rect: [f32; 4]) -> bool {
    rect[2] < 1.0e8 && rect[3] < 1.0e8
}

impl Default for GpuClipNode {
    fn default() -> Self {
        Self {
            aabb_clip: [0.0; 4],
            rounded_clip_0: NOOP_ROUNDED_CLIP,
            rounded_clip_1: NOOP_ROUNDED_CLIP,
            radii_0: [0; 4],
            radii_1: [0; 4],
            corner_n: [CORNER_N_ROUND, CORNER_N_ROUND],
            _pad: [0, 0],
        }
    }
}

/// 表示“无裁剪”的哨兵裁剪索引。
pub const CLIP_NONE: u32 = u32::MAX;

/// 裁剪节点显式圆角豁免标志（复用 `GpuClipNode._pad[0]` 位 0，不改变 80B 布局与着色器）。
pub const CLIP_FLAG_CORNER_EXEMPT: u32 = 1 << 0;

impl GpuClipNode {
    /// 仅按 `aabb` 裁剪、无圆角父级的裁剪节点。
    #[must_use]
    pub fn from_aabb(aabb: [f32; 4]) -> Self {
        Self {
            aabb_clip: aabb,
            // 零半径且范围极大的退化圆角裁剪在着色器 SDF 测试中为空操作。
            rounded_clip_0: NOOP_ROUNDED_CLIP,
            radii_0: [0; 4],
            rounded_clip_1: NOOP_ROUNDED_CLIP,
            radii_1: [0; 4],
            corner_n: [CORNER_N_ROUND, CORNER_N_ROUND],
            _pad: [0, 0],
        }
    }

    /// 设置指定槽位（`0` 或 `1`）的超椭圆圆角指数（经 `canonicalize_corner_n` 归一）。
    #[inline]
    pub fn set_corner_n(&mut self, slot: usize, n: f32) {
        if let Some(target) = self.corner_n.get_mut(slot) {
            *target = canonicalize_corner_n(n);
        }
    }

    /// 以链式风格设置指定槽位（`0` 或 `1`）的超椭圆圆角指数。
    #[inline]
    #[must_use]
    pub fn with_corner_n(mut self, slot: usize, n: f32) -> Self {
        self.set_corner_n(slot, n);
        self
    }

    /// 同时设置两个圆角槽位的超椭圆圆角指数（均经 `canonicalize_corner_n` 归一）。
    #[inline]
    pub fn set_corner_n_pair(&mut self, n0: f32, n1: f32) {
        self.corner_n = [canonicalize_corner_n(n0), canonicalize_corner_n(n1)];
    }

    /// 以链式风格同时设置两个圆角槽位的超椭圆圆角指数。
    #[inline]
    #[must_use]
    pub fn with_corner_n_pair(mut self, n0: f32, n1: f32) -> Self {
        self.set_corner_n_pair(n0, n1);
        self
    }

    /// 该裁剪节点是否显式豁免全局圆角上下文覆盖。
    #[inline]
    #[must_use]
    pub const fn is_corner_exempt(&self) -> bool {
        (self._pad[0] & CLIP_FLAG_CORNER_EXEMPT) != 0
    }

    /// 设置该裁剪节点的全局圆角豁免标志（复用 `_pad[0]`，不影响 GPU 着色器布局）。
    #[inline]
    pub fn set_corner_exempt(&mut self, exempt: bool) {
        if exempt {
            self._pad[0] |= CLIP_FLAG_CORNER_EXEMPT;
        } else {
            self._pad[0] &= !CLIP_FLAG_CORNER_EXEMPT;
        }
    }

    /// 以链式风格标记该裁剪节点豁免全局圆角上下文覆盖。
    #[inline]
    #[must_use]
    pub fn with_corner_exempt(mut self) -> Self {
        self.set_corner_exempt(true);
        self
    }

    /// 当折叠后的 AABB 为空（全部被剔除）时返回 true。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.aabb_clip[0] >= self.aabb_clip[2] || self.aabb_clip[1] >= self.aabb_clip[3]
    }
}

/// 独立动画通道的 32B 变换记录。
#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct GpuTransform {
    /// `m00, m10, m01, m11`（列主序 2×2 矩阵）。
    pub linear: [f32; 4],
    /// 逻辑像素平移量。
    pub translation: [f32; 2],
    /// 当变换为单位矩阵且可完全跳过时为 `1.0`。
    pub scale_hint: f32,
    /// 位打包标志（参见 [`TransformFlags`]）。
    pub flags: u32,
}

impl Default for GpuTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl GpuTransform {
    pub const IDENTITY: Self = Self {
        linear: [1.0, 0.0, 0.0, 1.0],
        translation: [0.0, 0.0],
        scale_hint: 1.0,
        flags: 0,
    };

    #[must_use]
    pub fn from_affine(m: unbound_math::Affine2) -> Self {
        Self {
            linear: [m.m00, m.m10, m.m01, m.m11],
            translation: [m.tx, m.ty],
            scale_hint: m.max_scale(),
            flags: 0,
        }
    }

    #[must_use]
    pub fn to_affine(self) -> unbound_math::Affine2 {
        unbound_math::Affine2 {
            m00: self.linear[0],
            m10: self.linear[1],
            m01: self.linear[2],
            m11: self.linear[3],
            tx: self.translation[0],
            ty: self.translation[1],
        }
    }

    #[inline]
    #[must_use]
    pub const fn is_identity(&self) -> bool {
        self.linear[0] == 1.0
            && self.linear[1] == 0.0
            && self.linear[2] == 0.0
            && self.linear[3] == 1.0
            && self.translation[0] == 0.0
            && self.translation[1] == 0.0
    }
}

/// 存储在 [`GpuTransform::flags`] 中的标志位。
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct TransformFlags(pub u32);

impl TransformFlags {
    pub const EMPTY: Self = Self(0);
    /// 图元正在动画中：跳过像素对齐。
    pub const ANIMATED: Self = Self(1 << 0);
    /// 缩放为均匀缩放，着色器可走低开销标量路径。
    pub const UNIFORM_SCALE: Self = Self(1 << 1);
    /// 变换在 X 轴存在镜像翻转。
    pub const MIRROR_X: Self = Self(1 << 2);
    /// 完全跳过变换（顶点着色器中的单位矩阵快速路径）。
    pub const SKIP: Self = Self(1 << 3);

    #[inline]
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    #[inline]
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[inline]
    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl core::ops::BitOr for TransformFlags {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// 图像图元单通道检视掩码，编码在 [`GpuPayload::flags`] 的低 3 位。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageChannelMask {
    /// 常规 RGBA 四通道输出。
    #[default]
    Rgba = 0,
    /// 仅输出 R 通道（灰度广播至 RGB）。
    Red = 1,
    /// 仅输出 G 通道（灰度广播至 RGB）。
    Green = 2,
    /// 仅输出 B 通道（灰度广播至 RGB）。
    Blue = 3,
    /// 仅输出 Alpha 通道（经 sRGB 转线性后灰度广播至 RGB）。
    Alpha = 4,
    /// 输出 Rec.709 感知亮度灰度。
    Luma = 5,
}

/// [`GpuPayload::flags`] 第 0..=2 位：单通道检视掩码。
pub const IMAGE_CHANNEL_MASK: u32 = 0x7;

/// [`GpuPayload::flags`] 第 3 位：置位时忽略源纹理 Alpha 通道，以不透明方式预览图像。
pub const IMAGE_FLAG_DISABLE_ALPHA: u32 = 1 << 3;

/// [`GpuPayload::flags`] 第 4..=6 位：7 档图像采样重建滤波模式位移。
pub const IMAGE_FILTER_SHIFT: u32 = 4;

/// [`GpuPayload::flags`] 第 4..=6 位：7 档图像采样重建滤波模式掩码。
pub const IMAGE_FILTER_MASK: u32 = 0x7 << IMAGE_FILTER_SHIFT;

/// [`GpuPayload::flags`] 第 7 位：置位时表示 UV 已做 Halo 内缩，允许高阶重建核采样物理纹理 Halo 区。
pub const IMAGE_FLAG_HALO_UV: u32 = 1 << 7;

/// [`GpuPayload::flags`] 第 8 位：置位时在片元着色器中对图像采样坐标执行逆时针 90° 还原（用于顺时针 90° 预旋转纹理）。
pub const IMAGE_FLAG_ROTATE_CCW90: u32 = 1 << 8;

/// [`GpuPayload::flags`] 第 9..=10 位：图像采样 UV 寻址模式位移（`0 = ClampToEdge`, `1 = Repeat`, `2 = MirroredRepeat`）。
pub const IMAGE_ADDRESS_MODE_SHIFT: u32 = 9;

/// [`GpuPayload::flags`] 第 9..=10 位：图像采样 UV 寻址模式掩码。
pub const IMAGE_ADDRESS_MODE_MASK: u32 = 0x3 << IMAGE_ADDRESS_MODE_SHIFT;

/// [`GpuPayload::flags`] 第 11 位：置位时表示源纹理已是线性空间（如 HDR / R32F），跳过 `srgb_to_linear` 解码。
pub const IMAGE_FLAG_LINEAR_INPUT: u32 = 1 << 11;

/// [`GpuPayload::flags`] 第 12 位：置位时启用 24B 贴图检视器参数（`p2 = [range_min, range_max]`、`line_width = exposure_ev`、`extra = gamma.to_bits()`、`_reserved[0] = mip_level.to_bits()`）。
pub const IMAGE_FLAG_INSPECTOR_PARAMS: u32 = 1 << 12;

/// [`GpuPayload::flags`] 第 13 位：置位时跳过 `PRIM_IMAGE` 的 `srgb_to_linear` 软件解码（用于线性数据源、`*_SRGB` 硬件纹理及直通读回）。
pub const IMAGE_FLAG_LINEAR_SOURCE: u32 = 1 << 13;

/// [`GpuPayload::flags`] 第 14 位：置位时启用单扩展四边形图集子区连续平铺
/// （`p0/p1` 保存图集子区 UV，`p2 = tile_uv0`、`line_width = tile_uv1[0]`、`extra = tile_uv1[1].to_bits()`）。
pub const IMAGE_FLAG_SUBRECT_TILE: u32 = 1 << 14;

/// [`GpuPayload::flags`] 第 15 位：置位时启用 64B 扩展检视参数 BDA 通道
/// （`_reserved[1]` 存放 `inspector_idx`，通过 `PushConstants::scratch_bda5` 指向的 `GpuInspectorParams` 缓冲索引）。
///
/// 与 [`IMAGE_FLAG_SUBRECT_TILE`]（第 14 位）完全正交，可同时启用以在子区平铺模式下执行 HDR 9 步检视管线。
pub const IMAGE_FLAG_EXTENDED_INSPECTOR: u32 = 1 << 15;

/// [`GpuPayload::flags`] 第 16 位：置位时启用 64B GPU 双纹理视觉对比差值通道
/// （`_reserved[2]` 存放 `compare_diff_idx`，通过 `PushConstants::scratch_bda4` 指向的
/// [`GpuCompareDiffParams`] 缓冲索引）。
///
/// 与 [`IMAGE_FLAG_EXTENDED_INSPECTOR`]（第 15 位）、[`IMAGE_FLAG_SUBRECT_TILE`]（第 14 位）
/// 及 [`IMAGE_FLAG_INSPECTOR_PARAMS`]（第 12 位）按位完全正交，可任意顺序组合共存。
pub const IMAGE_FLAG_COMPARE_DIFF: u32 = 1 << 16;
/// 图像越界 UV 透明边界守卫标志（`uv` 落在 `[0.0, 1.0]` 之外时返回全透明 `[0, 0, 0, 0]`，杜绝 `zoom < 1.0` 边缘涂抹）。
pub const IMAGE_FLAG_TRANSPARENT_BORDER: u32 = 1 << 17;

/// 扩展检视器色调映射算子枚举常量：直接线性截断 `[0, 1]`。
pub const INSPECTOR_TONEMAP_LINEAR: u32 = 0;
/// 扩展检视器色调映射算子枚举常量：ACES Filmic（Narkowicz 拟合曲线）。
pub const INSPECTOR_TONEMAP_ACES_FILMIC: u32 = 1;
/// 扩展检视器色调映射算子枚举常量：AgX 高光保色曲线。
pub const INSPECTOR_TONEMAP_AGX: u32 = 2;
/// 扩展检视器色调映射算子枚举常量：Khronos PBR Neutral 低色偏曲线。
pub const INSPECTOR_TONEMAP_KHRONOS_PBR_NEUTRAL: u32 = 3;
/// 扩展检视器色调映射算子枚举常量：Reinhard Extended（带白点参数）。
pub const INSPECTOR_TONEMAP_REINHARD_EXTENDED: u32 = 4;

/// 扩展检视器通道模式常量：完整 RGBA。
pub const INSPECTOR_CHANNEL_RGBA: u32 = 0;
/// 扩展检视器通道模式常量：仅 RGB（强制不透明）。
pub const INSPECTOR_CHANNEL_RGB: u32 = 1;
/// 扩展检视器通道模式常量：单通道 R 灰度。
pub const INSPECTOR_CHANNEL_RED: u32 = 2;
/// 扩展检视器通道模式常量：单通道 G 灰度。
pub const INSPECTOR_CHANNEL_GREEN: u32 = 3;
/// 扩展检视器通道模式常量：单通道 B 灰度。
pub const INSPECTOR_CHANNEL_BLUE: u32 = 4;
/// 扩展检视器通道模式常量：单通道 Alpha 灰度。
pub const INSPECTOR_CHANNEL_ALPHA: u32 = 5;
/// 扩展检视器通道模式常量：Rec.709 感知亮度灰度。
pub const INSPECTOR_CHANNEL_LUMA: u32 = 6;

/// 扩展检视器 Alpha 模式常量：Straight Alpha。
pub const INSPECTOR_ALPHA_STRAIGHT: u32 = 0;
/// 扩展检视器 Alpha 模式常量：Premultiplied Alpha（在线性空间反预乘）。
pub const INSPECTOR_ALPHA_PREMULTIPLIED: u32 = 1;
/// 扩展检视器 Alpha 模式常量：强制不透明（`A = 1.0`）。
pub const INSPECTOR_ALPHA_OPAQUE: u32 = 2;

/// 扩展检视器法线重建模式常量：关闭。
pub const INSPECTOR_NORMAL_NONE: u32 = 0;
/// 扩展检视器法线重建模式常量：标准双通道切线空间法线（`x = R, y = G`）。
pub const INSPECTOR_NORMAL_RG_RECONSTRUCT_Z: u32 = 1;
/// 扩展检视器法线重建模式常量：DXT5nm / BC3n 打包法线（`x = A, y = G`）。
pub const INSPECTOR_NORMAL_DXT5NM: u32 = 2;

/// [`GpuInspectorParams::flags`] 第 0 位：启用标准 IEC 61966-2-1 sRGB 输出编码。
pub const INSPECTOR_FLAG_SRGB_OUTPUT: u32 = 1 << 0;
/// [`GpuInspectorParams::flags`] 第 1 位：源纹理采样值为 sRGB 编码，需先解码至线性空间。
pub const INSPECTOR_FLAG_SOURCE_SRGB: u32 = 1 << 1;
/// [`GpuInspectorParams::flags`] 第 2 位：启用自定义值域映射 `[range_min, range_max] -> [0, 1]`。
pub const INSPECTOR_FLAG_RANGE_ENABLED: u32 = 1 << 2;
/// [`GpuInspectorParams::flags`] 第 3 位：启用有符号归一化 SNORM 重映射（`[-1, 1] -> [0, 1]`，并指示法线源为有符号空间）。
pub const INSPECTOR_FLAG_SNORM_REMAP: u32 = 1 << 3;
/// [`GpuInspectorParams::flags`] 第 4 位：翻转法线贴图绿通道 Y 轴（DirectX `-Y` 与 OpenGL `+Y` 切换）。
pub const INSPECTOR_FLAG_FLIP_NORMAL_GREEN: u32 = 1 << 4;
/// [`GpuInspectorParams::flags`] 第 5 位：启用 RenderDoc 级异常诊断叠加层总开关。
pub const INSPECTOR_FLAG_DIAG_ENABLED: u32 = 1 << 5;
/// [`GpuInspectorParams::flags`] 第 6 位：高亮 `NaN` 异常像素（`#FF00FF`）。
pub const INSPECTOR_FLAG_DIAG_NAN: u32 = 1 << 6;
/// [`GpuInspectorParams::flags`] 第 7 位：高亮 `±Inf` 异常像素（`#00FFFF`）。
pub const INSPECTOR_FLAG_DIAG_INF: u32 = 1 << 7;
/// [`GpuInspectorParams::flags`] 第 8 位：高亮负值 `< 0.0` 像素（`#4830FF`）。
pub const INSPECTOR_FLAG_DIAG_NEGATIVE: u32 = 1 << 8;
/// [`GpuInspectorParams::flags`] 第 9 位：高亮超过阈值的 HDR 过曝像素（`#FF4818` 斜纹斑马纹）。
pub const INSPECTOR_FLAG_DIAG_OVEREXPOSED: u32 = 1 << 9;

/// 64 字节 GPU 扩展检视参数块（经 `PushConstants::scratch_bda5` 物理设备地址按索引读取）。
///
/// 与 `shaders/common.slang` 中的 `struct InspectorParams` 按 std430 字节严格镜像，
/// 通过单次 64B 对齐读取承载 HDR 9 步检视管线的完整参数集，且不扩容 128B `PushConstants`。
#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuInspectorParams {
    /// 色调映射算子（[`INSPECTOR_TONEMAP_LINEAR`]..=[`INSPECTOR_TONEMAP_REINHARD_EXTENDED`]）。
    pub tone_map_op: u32,
    /// 通道隔离模式（[`INSPECTOR_CHANNEL_RGBA`]..=[`INSPECTOR_CHANNEL_LUMA`]）。
    pub channel_mode: u32,
    /// Alpha 解释模式（[`INSPECTOR_ALPHA_STRAIGHT`]..=[`INSPECTOR_ALPHA_OPAQUE`]）。
    pub alpha_mode: u32,
    /// 法线 Z 重建模式（[`INSPECTOR_NORMAL_NONE`]..=[`INSPECTOR_NORMAL_DXT5NM`]）。
    pub normal_mode: u32,
    /// 曝光补偿（EV 档位，范围 `-12.0..=+12.0`，乘数 `2^EV`）。
    pub exposure_ev: f32,
    /// 显示 Gamma（默认 `1.0`）。
    pub gamma: f32,
    /// Reinhard Extended 算子白点参数 `L_white`（默认 `4.0`）。
    pub reinhard_white_point: f32,
    /// 显式采样 Mipmap 层级（`< 0.0` 表示交由硬件/平铺隐式 LOD 估算）。
    pub mip_level: f32,
    /// 值域映射下界 `range_min`。
    pub range_min: f32,
    /// 值域映射上界 `range_max`。
    pub range_max: f32,
    /// HDR 过曝斑马纹判定阈值（默认 `1.0`）。
    pub overexposure_threshold: f32,
    /// 布尔开关位掩码（`INSPECTOR_FLAG_*`）。
    pub flags: u32,
    /// 16 字节尾部保留槽位，锁定结构体总长 64B 并为后续扩展预留。
    pub _reserved: [u32; 4],
}

impl GpuInspectorParams {
    /// 单个扩展检视参数条目的字节步长（64B）。
    pub const STRIDE: usize = core::mem::size_of::<Self>();
}

/// 双纹理对比模式常量：卷帘分割（Wipe）。
pub const COMPARE_MODE_WIPE: u32 = 0;
/// 双纹理对比模式常量：洋葱皮线性叠加混合（Blend）。
pub const COMPARE_MODE_BLEND: u32 = 1;
/// 双纹理对比模式常量：闪烁切换（Blink）。
pub const COMPARE_MODE_BLINK: u32 = 2;
/// 双纹理对比模式常量：棋盘格交错对比（Checkerboard）。
pub const COMPARE_MODE_CHECKERBOARD: u32 = 3;
/// 双纹理对比模式常量：像素差值可视化（Diff）。
pub const COMPARE_MODE_DIFF: u32 = 4;

/// 像素差值算子常量：有符号差值（`A - B` 或翻转后 `B - A`）。
pub const COMPARE_DIFF_OP_SIGNED: u32 = 0;
/// 像素差值算子常量：绝对差值（`|A - B|`）。
pub const COMPARE_DIFF_OP_ABS: u32 = 1;
/// 像素差值算子常量：平方差值（`(A - B)^2`）。
pub const COMPARE_DIFF_OP_SQUARED: u32 = 2;
/// 像素差值算子常量：相对绝对差值（`|A - B| / (max(|A|, |B|) + eps)`）。
pub const COMPARE_DIFF_OP_REL_ABS: u32 = 3;
/// 像素差值算子常量：容差阈值高亮（`|A - B| <= threshold` 归零，超限高亮）。
pub const COMPARE_DIFF_OP_TOLERANCE: u32 = 4;

/// 差值视觉映射常量：灰度（Grayscale）。
pub const COMPARE_COLORMAP_GRAYSCALE: u32 = 0;
/// 差值视觉映射常量：正负双极（PosNeg，默认绿/红，支持蓝/橙色盲友好切换）。
pub const COMPARE_COLORMAP_POS_NEG: u32 = 1;
/// 差值视觉映射常量：Turbo 感知平滑热力图。
pub const COMPARE_COLORMAP_TURBO: u32 = 2;
/// 差值视觉映射常量：HDR 对数假彩（FalseColorLog）。
pub const COMPARE_COLORMAP_FALSE_COLOR_LOG: u32 = 3;

/// [`GpuCompareDiffParams::flags`] 第 0 位：在线性浮点空间计算差值（默认 0 为双 SDR 感知 sRGB 码值空间）。
pub const COMPARE_FLAG_LINEAR_DIFF_SPACE: u32 = 1 << 0;
/// [`GpuCompareDiffParams::flags`] 第 1 位：翻转差值方向（`Signed` 算子切换为 `B - A`）。
pub const COMPARE_FLAG_SWAP_DIRECTION: u32 = 1 << 1;
/// [`GpuCompareDiffParams::flags`] 第 2 位：`PosNeg` 双极映射切换为蓝/橙色盲友好配色。
pub const COMPARE_FLAG_COLORBLIND_SAFE: u32 = 1 << 2;
/// [`GpuCompareDiffParams::flags`] 第 3 位：独立 Alpha 差异叠加棋盘格背景。
pub const COMPARE_FLAG_ALPHA_CHECKERBOARD: u32 = 1 << 3;
/// [`GpuCompareDiffParams::flags`] 第 4 位：卷帘模式切换为垂直上下分割（默认水平左右分割）。
pub const COMPARE_FLAG_VERTICAL_WIPE: u32 = 1 << 4;
/// [`GpuCompareDiffParams::flags`] 第 5 位：副纹理采样源为线性浮点空间。
pub const COMPARE_FLAG_SECOND_LINEAR_SOURCE: u32 = 1 << 5;
/// [`GpuCompareDiffParams::flags`] 第 6 位：主纹理采样源为线性浮点空间。
pub const COMPARE_FLAG_PRIMARY_LINEAR_SOURCE: u32 = 1 << 6;
/// [`GpuCompareDiffParams::flags`] 第 7 位：卷帘模式在屏幕/视口空间裁切（默认 0 为图元局部 UV 空间）。
pub const COMPARE_FLAG_SCREEN_SPACE_WIPE: u32 = 1 << 7;
/// 卷帘子视口局部裁剪矩形模式：`threshold` 与 `checker_size` 复用为卷帘轴向逻辑起点与跨度（与 64B ABI 零膨胀兼容）。
pub const COMPARE_FLAG_WIPE_CLIP_RECT: u32 = 1 << 8;

/// 64 字节 GPU 双纹理视觉对比差值参数块（经 `PushConstants::scratch_bda4` 物理设备地址按索引读取）。
///
/// 与着色器 `std430` `struct CompareDiffParams` 逐字段严格对齐（总长 64B、16B 对齐、零隐式填充），
/// 复刻 [`GpuInspectorParams`] 的帧级 BDA 扩展范式，不扩容 128B [`PushConstants`]。
#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuCompareDiffParams {
    /// 副纹理 Bindless 槽位（覆盖外部纹理与视频表面统一采样数组）。
    pub second_texture_slot: u32,
    /// 对比模式（[`COMPARE_MODE_WIPE`]..=[`COMPARE_MODE_DIFF`]）。
    pub mode: u32,
    /// 像素差值算子（[`COMPARE_DIFF_OP_SIGNED`]..=[`COMPARE_DIFF_OP_TOLERANCE`]）。
    pub diff_op: u32,
    /// 差值视觉映射（[`COMPARE_COLORMAP_GRAYSCALE`]..=[`COMPARE_COLORMAP_FALSE_COLOR_LOG`]）。
    pub color_map: u32,
    /// 副源采样 UV 起点 `(u0, v0)`。
    pub second_uv0: [f32; 2],
    /// 副源采样 UV 终点 `(u1, v1)`。
    pub second_uv1: [f32; 2],
    /// 副源 B 路亚像素对齐偏移 `(du, dv)`。
    pub align_offset_uv: [f32; 2],
    /// 差值指数增益线性乘数（由 `[0, +8] EV` 映射为 `2^EV`，默认 `1.0`）。
    pub gain: f32,
    /// 卷帘位置 / 混合权重 / 闪烁相位（`[0.0, 1.0]`）。
    pub split_or_alpha: f32,
    /// 容差算子判定阈值（`>= 0.0`）。
    pub threshold: f32,
    /// 棋盘格对比模式单元格边长（像素，`>= 1.0`）。
    pub checker_size: f32,
    /// 7 态通道隔离模式（复用 `INSPECTOR_CHANNEL_RGBA`..=`INSPECTOR_CHANNEL_LUMA`）。
    pub channel_mode: u32,
    /// 布尔开关位掩码（`COMPARE_FLAG_*`）。
    pub flags: u32,
}

const _: () = assert!(core::mem::size_of::<GpuCompareDiffParams>() == 64);
const _: () = assert!(core::mem::align_of::<GpuCompareDiffParams>() == 16);

impl GpuCompareDiffParams {
    /// 单个双纹理对比差值参数条目的字节步长（64B）。
    pub const STRIDE: usize = core::mem::size_of::<Self>();
}

/// 统一 7 档图像采样重建滤波模式。
///
/// 供 `unbound-gpu`、`ExternalTextureDesc` 与 `Draw2dCommand::ExternalImage` 共享，
/// 编码在 [`GpuPayload::flags`] 的第 4..=6 位（[`IMAGE_FILTER_SHIFT`]）：
///
/// * `0` — [`Self::Bilinear`]（兼容常量别名 [`Self::Linear`]，硬件双线性采样，默认）
/// * `1` — [`Self::Nearest`]（片元级精确最近邻点采样）
/// * `2` — [`Self::Trilinear`]（硬件三线性 Mipmap 采样）
/// * `3` — [`Self::Bicubic`]（4-tap Catmull-Rom 三次卷积重建核）
/// * `4` — [`Self::Mitchell`]（4-tap Mitchell-Netravali B=1/3, C=1/3 抗振铃重建核）
/// * `5` — [`Self::Lanczos2`]（4-tap Lanczos a=2 锐利重建核）
/// * `6` — [`Self::Lanczos3`]（6-tap Lanczos a=3 高锐度重建核）
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExternalTextureFilter {
    /// 双线性平滑过滤（默认，兼容旧命名 `Linear`）。
    #[default]
    Bilinear = 0,
    /// 最近邻点采样（适合高倍放大检视像素网格与像素画）。
    Nearest = 1,
    /// 三线性 Mipmap 平滑过滤。
    Trilinear = 2,
    /// 4-tap Catmull-Rom 双三次卷积重建。
    Bicubic = 3,
    /// 4-tap Mitchell-Netravali (B=1/3, C=1/3) 抗振铃重建。
    Mitchell = 4,
    /// 4-tap Lanczos2 (a=2) 锐利重建。
    Lanczos2 = 5,
    /// 6-tap Lanczos3 (a=3) 高锐度重建。
    Lanczos3 = 6,
}

impl ExternalTextureFilter {
    /// 向后兼容旧命名 `Linear`（等价于 [`Self::Bilinear`]）。
    #[allow(non_upper_case_globals)]
    pub const Linear: Self = Self::Bilinear;

    /// 从低 3 位编码还原 7 档采样滤波模式（未知值回退至 [`Self::Bilinear`]）。
    #[inline]
    #[must_use]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Nearest,
            2 => Self::Trilinear,
            3 => Self::Bicubic,
            4 => Self::Mitchell,
            5 => Self::Lanczos2,
            6 => Self::Lanczos3,
            _ => Self::Bilinear,
        }
    }

    /// 返回对应的 3 位编码值（`0..=6`）。
    #[inline]
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// 当该滤波模式在片元着色器中执行多 tap 重建卷积核时返回 `true`。
    #[inline]
    #[must_use]
    pub const fn is_shader_reconstructed(self) -> bool {
        matches!(
            self,
            Self::Bicubic | Self::Mitchell | Self::Lanczos2 | Self::Lanczos3
        )
    }
}

/// 渐变载荷标志：置位时从 `GpuPayload::extra` 与 `GpuPayload::_reserved[0]` 读取直接 sRGB RGBA8 色标。
pub const GRADIENT_FLAG_DIRECT_RGBA: u32 = 1 << 0;
/// 渐变载荷标志：置位时对线性渐变参数 `t` 施加对称钟形包络（`smoothstep(0, 1, 1 - |2t - 1|)`），
/// 实现两端柔和羽化（`0 -> 高光 -> 0`），用于骨架屏流光带。
pub const GRADIENT_FLAG_MIRRORED: u32 = 1 << 1;
/// [`GRADIENT_FLAG_MIRRORED`] 的语义别名（与术语表及着色器约定一致）。
pub const GRADIENT_MIRRORED: u32 = GRADIENT_FLAG_MIRRORED;

/// 三角形外边抗锯齿掩码：边 `p0 -> p1` 为多边形外轮廓边。
pub const TRIANGLE_EDGE_AA_0: u32 = 1 << 0;
/// 三角形外边抗锯齿掩码：边 `p1 -> p2` 为多边形外轮廓边。
pub const TRIANGLE_EDGE_AA_1: u32 = 1 << 1;
/// 三角形外边抗锯齿掩码：边 `p2 -> p0` 为多边形外轮廓边。
pub const TRIANGLE_EDGE_AA_2: u32 = 1 << 2;
/// 三角形全部三条边均开启抗锯齿。
pub const TRIANGLE_EDGE_AA_ALL: u32 = TRIANGLE_EDGE_AA_0 | TRIANGLE_EDGE_AA_1 | TRIANGLE_EDGE_AA_2;

/// 将 RGBA8 四字节打包为小端 `u32`（与 GLSL `unpackUnorm4x8` 字节序一致）。
#[inline]
#[must_use]
pub const fn pack_rgba8(rgba: [u8; 4]) -> u32 {
    (rgba[0] as u32) | ((rgba[1] as u32) << 8) | ((rgba[2] as u32) << 16) | ((rgba[3] as u32) << 24)
}

/// 将小端打包的 `u32` 解包回 RGBA8 四字节数组。
#[inline]
#[must_use]
pub const fn unpack_rgba8(packed: u32) -> [u8; 4] {
    [
        (packed & 0xFF) as u8,
        ((packed >> 8) & 0xFF) as u8,
        ((packed >> 16) & 0xFF) as u8,
        ((packed >> 24) & 0xFF) as u8,
    ]
}

/// 与着色器 `common.slang::gradient_color` 严格对齐的线性预乘 Alpha 渐变插值参考实现。
///
/// 输入 `c0`/`c1` 为线性 straight RGBA（`[r, g, b, a]`），先各自乘以 alpha 转入预乘空间混合，
/// 再在 `a > 1e-6` 时解预乘回 straight RGBA 供下游混合管线消费；当两端均为不透明色时与直接
/// 线性插值完全等价。
#[inline]
#[must_use]
pub fn interpolate_gradient_premultiplied(c0: [f32; 4], c1: [f32; 4], t: f32) -> [f32; 4] {
    let u = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let inv = 1.0 - u;
    let p0 = [c0[0] * c0[3], c0[1] * c0[3], c0[2] * c0[3], c0[3]];
    let p1 = [c1[0] * c1[3], c1[1] * c1[3], c1[2] * c1[3], c1[3]];
    let pm = [
        p0[0] * inv + p1[0] * u,
        p0[1] * inv + p1[1] * u,
        p0[2] * inv + p1[2] * u,
        p0[3] * inv + p1[3] * u,
    ];
    if pm[3] > 1e-6 {
        [pm[0] / pm[3], pm[1] / pm[3], pm[2] / pm[3], pm[3]]
    } else {
        [0.0, 0.0, 0.0, pm[3]]
    }
}

/// 曲线、渐变、图像通道检视与程序化网格共用的 48B 载荷头。
///
/// 对于 [`PrimType::Curve`]：`p0`/`p1`/`p2` 为图元局部空间中的二次控制多边形顶点。
/// 对于渐变：`p0`/`p1` 为端点，`p2.x` 携带色标信息。
#[repr(C, align(16))]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuPayload {
    pub p0: [f32; 2],
    pub p1: [f32; 2],
    pub p2: [f32; 2],
    /// 逻辑像素描边宽度。
    pub line_width: f32,
    /// 渐变色标偏移 / 曲线标志。
    pub extra: u32,
    /// 打包标志位。
    pub flags: u32,
    /// 显式尾部填充：3 个字使结构体严格保持 48B 且无隐式填充（`Pod` 类型不得含隐式填充）。
    pub _reserved: [u32; 3],
}

impl GpuPayload {
    #[must_use]
    pub fn curve(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], line_width: f32) -> Self {
        Self {
            p0,
            p1,
            p2,
            line_width,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        }
    }

    /// 构造单图元解析圆弧载荷（局部坐标圆心、`[radius, line_width]`、`[mid_angle, half_aperture]`）。
    #[must_use]
    pub fn arc(
        center: [f32; 2],
        radius: f32,
        start_angle: f32,
        sweep_angle: f32,
        line_width: f32,
    ) -> Self {
        let mid_angle = start_angle + sweep_angle * 0.5;
        let half_aperture = (sweep_angle.abs() * 0.5).min(std::f32::consts::PI);
        Self {
            p0: center,
            p1: [radius, line_width],
            p2: [mid_angle, half_aperture],
            line_width,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        }
    }

    /// 从 `from` 到 `to` 的线性渐变，两者均为图元包围盒内的归一化局部坐标（`0..1`）。
    ///
    /// 色标为主题令牌：`from` 处为 `token0`，`to` 处为 `token1`。`exponent` 调节插值
    /// 偏置（`1.0` 为线性）——有助于在线性 sRGB 交换链上实现感知均匀的渐变过渡。
    #[must_use]
    pub fn gradient_linear(
        from: [f32; 2],
        to: [f32; 2],
        token0: u32,
        token1: u32,
        exponent: f32,
    ) -> Self {
        Self::gradient(from, to, token0, token1, exponent)
    }

    /// 以 `center` 为圆心、各轴半径为 `radius` 的径向渐变。
    #[must_use]
    pub fn gradient_radial(
        center: [f32; 2],
        radius: [f32; 2],
        token0: u32,
        token1: u32,
        exponent: f32,
    ) -> Self {
        Self::gradient(center, radius, token0, token1, exponent)
    }

    fn gradient(p0: [f32; 2], p1: [f32; 2], token0: u32, token1: u32, exponent: f32) -> Self {
        // `p2.x` 携带两个色标令牌：低 16 位为起点，高 16 位为终点。
        // `p2.y` 为插值指数。着色器通过 `floatBitsToUint` 按相同方式解包。
        let packed = (token0 & 0xFFFF) | ((token1 & 0xFFFF) << 16);
        Self {
            p0,
            p1,
            p2: [f32::from_bits(packed), exponent],
            line_width: 0.0,
            extra: 0,
            flags: 0,
            _reserved: [0; 3],
        }
    }

    /// 提取由 [`Self::gradient_linear`] / [`Self::gradient_radial`] 写入的两个渐变色标令牌。
    #[must_use]
    pub fn gradient_tokens(&self) -> (u32, u32) {
        let packed = self.p2[0].to_bits();
        (packed & 0xFFFF, packed >> 16)
    }

    /// 返回渐变插值指数。
    #[must_use]
    pub fn gradient_exponent(&self) -> f32 {
        self.p2[1]
    }

    /// 构造使用任意直接 sRGB RGBA8 双色的线性渐变载荷。
    #[must_use]
    pub fn gradient_linear_rgba(
        from: [f32; 2],
        to: [f32; 2],
        start_rgba: [u8; 4],
        end_rgba: [u8; 4],
        exponent: f32,
    ) -> Self {
        Self::gradient_rgba(from, to, start_rgba, end_rgba, exponent)
    }

    /// 构造使用任意直接 sRGB RGBA8 双色的径向渐变载荷。
    #[must_use]
    pub fn gradient_radial_rgba(
        center: [f32; 2],
        radius: [f32; 2],
        start_rgba: [u8; 4],
        end_rgba: [u8; 4],
        exponent: f32,
    ) -> Self {
        Self::gradient_rgba(center, radius, start_rgba, end_rgba, exponent)
    }

    fn gradient_rgba(
        p0: [f32; 2],
        p1: [f32; 2],
        start_rgba: [u8; 4],
        end_rgba: [u8; 4],
        exponent: f32,
    ) -> Self {
        Self {
            p0,
            p1,
            p2: [0.0, exponent],
            line_width: 0.0,
            extra: pack_rgba8(start_rgba),
            flags: GRADIENT_FLAG_DIRECT_RGBA,
            _reserved: [pack_rgba8(end_rgba), 0, 0],
        }
    }

    /// 构造带对称钟形包络（[`GRADIENT_FLAG_MIRRORED`]）的主题令牌线性渐变载荷。
    ///
    /// 在片元着色器中将 `t ∈ [0, 1]` 折叠为 `smoothstep(0, 1, 1 - |2t - 1|)`，
    /// 使两端平滑羽化回 `token0`，中段峰值柔和过渡至 `token1`。
    #[must_use]
    pub fn gradient_linear_mirrored(
        from: [f32; 2],
        to: [f32; 2],
        token0: u32,
        token1: u32,
        exponent: f32,
    ) -> Self {
        Self::gradient_linear(from, to, token0, token1, exponent).with_gradient_mirrored()
    }

    /// 构造带对称钟形包络（[`GRADIENT_FLAG_MIRRORED`]）的直接 sRGB RGBA8 线性渐变载荷。
    #[must_use]
    pub fn gradient_linear_rgba_mirrored(
        from: [f32; 2],
        to: [f32; 2],
        start_rgba: [u8; 4],
        end_rgba: [u8; 4],
        exponent: f32,
    ) -> Self {
        Self::gradient_linear_rgba(from, to, start_rgba, end_rgba, exponent)
            .with_gradient_mirrored()
    }

    /// 为渐变载荷置位对称钟形包络标志（[`GRADIENT_FLAG_MIRRORED`]）。
    #[must_use]
    pub const fn with_gradient_mirrored(mut self) -> Self {
        self.flags |= GRADIENT_FLAG_MIRRORED;
        self
    }

    /// 判断当前渐变载荷是否启用了对称钟形包络（[`GRADIENT_FLAG_MIRRORED`]）。
    #[must_use]
    pub const fn is_mirrored_gradient(&self) -> bool {
        (self.flags & GRADIENT_FLAG_MIRRORED) != 0
    }

    /// 判断当前渐变载荷是否使用直接 RGBA8 双色编码。
    #[must_use]
    pub const fn is_direct_rgba_gradient(&self) -> bool {
        (self.flags & GRADIENT_FLAG_DIRECT_RGBA) != 0
    }

    /// 提取直接 RGBA8 渐变色标（若非直接 RGBA8 渐变则返回 `None`）。
    #[must_use]
    pub const fn gradient_rgba_stops(&self) -> Option<([u8; 4], [u8; 4])> {
        if self.is_direct_rgba_gradient() {
            Some((unpack_rgba8(self.extra), unpack_rgba8(self._reserved[0])))
        } else {
            None
        }
    }

    /// 构造严格像素级正方形程序化棋盘格载荷（自定义格长与双色，不随容器拉伸变形）。
    #[must_use]
    pub fn checkerboard(
        origin_offset: [f32; 2],
        cell_size: f32,
        color_a: [u8; 4],
        color_b: [u8; 4],
    ) -> Self {
        let clamped_cell = if cell_size.is_finite() {
            cell_size.max(1.0)
        } else {
            8.0
        };
        Self {
            p0: origin_offset,
            p1: [clamped_cell, 0.0],
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: pack_rgba8(color_a),
            flags: pack_rgba8(color_b),
            _reserved: [0; 3],
        }
    }

    /// 构造任意填充三角形载荷（顶点位于图元局部空间，低 3 位 `flags` 标记外轮廓抗锯齿边）。
    #[must_use]
    pub fn triangle(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], exterior_edge_mask: u32) -> Self {
        Self {
            p0,
            p1,
            p2,
            line_width: 0.0,
            extra: 0,
            flags: exterior_edge_mask & TRIANGLE_EDGE_AA_ALL,
            _reserved: [0; 3],
        }
    }

    /// 构造携带通道掩码与 Alpha 预览开关的图像采样载荷（默认双线性采样、无 Halo 标志）。
    #[must_use]
    pub const fn image_with_channel(
        uv_min: [f32; 2],
        uv_max: [f32; 2],
        channel_mask: ImageChannelMask,
        enable_alpha: bool,
    ) -> Self {
        Self::image_sampled(
            uv_min,
            uv_max,
            channel_mask,
            enable_alpha,
            ExternalTextureFilter::Bilinear,
            false,
        )
    }

    /// 构造携带通道掩码、Alpha 预览开关、7 档采样重建滤波与可选 Halo UV 标志的图像采样载荷。
    #[must_use]
    pub const fn image_sampled(
        uv_min: [f32; 2],
        uv_max: [f32; 2],
        channel_mask: ImageChannelMask,
        enable_alpha: bool,
        filter: ExternalTextureFilter,
        halo_uv: bool,
    ) -> Self {
        let flags = (channel_mask as u32 & 0x7)
            | if enable_alpha {
                0
            } else {
                IMAGE_FLAG_DISABLE_ALPHA
            }
            | ((filter.as_u8() as u32 & 0x7) << IMAGE_FILTER_SHIFT)
            | if halo_uv { IMAGE_FLAG_HALO_UV } else { 0 };
        Self {
            p0: uv_min,
            p1: uv_max,
            p2: [0.0, 0.0],
            line_width: 0.0,
            extra: 0,
            flags,
            _reserved: [0; 3],
        }
    }

    /// 解码图像载荷中的 7 档采样滤波模式。
    #[inline]
    #[must_use]
    pub const fn image_filter(&self) -> ExternalTextureFilter {
        ExternalTextureFilter::from_u8(
            ((self.flags & IMAGE_FILTER_MASK) >> IMAGE_FILTER_SHIFT) as u8,
        )
    }

    /// 判断图像载荷是否启用了 Halo UV 内缩标志。
    #[inline]
    #[must_use]
    pub const fn image_has_halo_uv(&self) -> bool {
        (self.flags & IMAGE_FLAG_HALO_UV) != 0
    }

    /// 为图像载荷附加或清除逆时针 90° UV 还原标志。
    #[inline]
    #[must_use]
    pub const fn with_image_rotate_ccw90(mut self, rotate_ccw90: bool) -> Self {
        if rotate_ccw90 {
            self.flags |= IMAGE_FLAG_ROTATE_CCW90;
        } else {
            self.flags &= !IMAGE_FLAG_ROTATE_CCW90;
        }
        self
    }

    /// 判断图像载荷是否启用了逆时针 90° UV 还原标志。
    #[inline]
    #[must_use]
    pub const fn image_rotate_ccw90(&self) -> bool {
        (self.flags & IMAGE_FLAG_ROTATE_CCW90) != 0
    }

    /// 为图像载荷写入 UV 寻址模式（用于片元着色器手动纹素采样与高阶重建核边界折叠）。
    #[inline]
    #[must_use]
    pub const fn with_image_address_mode(
        mut self,
        mode: crate::pipeline::TextureAddressMode,
    ) -> Self {
        let bits = (mode.as_u8() as u32 & 0x3) << IMAGE_ADDRESS_MODE_SHIFT;
        self.flags = (self.flags & !IMAGE_ADDRESS_MODE_MASK) | bits;
        self
    }

    /// 解码图像载荷中的 UV 寻址模式。
    #[inline]
    #[must_use]
    pub const fn image_address_mode(&self) -> crate::pipeline::TextureAddressMode {
        crate::pipeline::TextureAddressMode::from_u8(
            ((self.flags & IMAGE_ADDRESS_MODE_MASK) >> IMAGE_ADDRESS_MODE_SHIFT) as u8,
        )
    }

    /// 为图像载荷附加或清除线性输入标志（跳过片元着色器 `srgb_to_linear` 解码）。
    #[inline]
    #[must_use]
    pub const fn with_image_linear_input(mut self, linear_input: bool) -> Self {
        if linear_input {
            self.flags |= IMAGE_FLAG_LINEAR_INPUT;
        } else {
            self.flags &= !IMAGE_FLAG_LINEAR_INPUT;
        }
        self
    }

    /// 判断图像载荷是否启用了线性输入标志。
    #[inline]
    #[must_use]
    pub const fn image_linear_input(&self) -> bool {
        (self.flags & IMAGE_FLAG_LINEAR_INPUT) != 0
    }

    /// 为图像载荷附加或清除硬件线性源标志（置位 [`IMAGE_FLAG_LINEAR_SOURCE`]，
    /// 跳过片元着色器 `srgb_to_linear` 软件解码，用于 `*_SRGB` 硬件纹理与线性数据源）。
    #[inline]
    #[must_use]
    pub const fn with_image_linear_source(mut self, linear_source: bool) -> Self {
        if linear_source {
            self.flags |= IMAGE_FLAG_LINEAR_SOURCE;
        } else {
            self.flags &= !IMAGE_FLAG_LINEAR_SOURCE;
        }
        self
    }

    /// 判断图像载荷是否启用了硬件线性源标志（[`IMAGE_FLAG_LINEAR_SOURCE`]）。
    #[inline]
    #[must_use]
    pub const fn image_linear_source(&self) -> bool {
        (self.flags & IMAGE_FLAG_LINEAR_SOURCE) != 0
    }

    /// 为图像载荷写入 24B 贴图检视器参数（值域重映射、曝光 EV、Gamma 与显式 Mip 层级）。
    #[inline]
    #[must_use]
    pub const fn with_image_inspector_params(
        mut self,
        range_min: f32,
        range_max: f32,
        exposure_ev: f32,
        gamma: f32,
        mip_level: f32,
    ) -> Self {
        self.flags |= IMAGE_FLAG_INSPECTOR_PARAMS;
        self.p2 = [range_min, range_max];
        self.line_width = exposure_ev;
        self.extra = gamma.to_bits();
        self._reserved[0] = mip_level.to_bits();
        self
    }

    /// 判断图像载荷是否启用了贴图检视器参数。
    #[inline]
    #[must_use]
    pub const fn image_has_inspector_params(&self) -> bool {
        (self.flags & IMAGE_FLAG_INSPECTOR_PARAMS) != 0
    }

    /// 读取贴图检视器值域映射上下界 `(range_min, range_max)`。
    #[inline]
    #[must_use]
    pub const fn image_inspector_range(&self) -> (f32, f32) {
        (self.p2[0], self.p2[1])
    }

    /// 读取贴图检视器曝光补偿（EV）。
    #[inline]
    #[must_use]
    pub const fn image_inspector_exposure(&self) -> f32 {
        self.line_width
    }

    /// 读取贴图检视器显示 Gamma。
    #[inline]
    #[must_use]
    pub const fn image_inspector_gamma(&self) -> f32 {
        f32::from_bits(self.extra)
    }

    /// 读取贴图检视器显式采样 Mipmap 层级。
    #[inline]
    #[must_use]
    pub const fn image_inspector_mip_level(&self) -> f32 {
        f32::from_bits(self._reserved[0])
    }

    /// 为图像载荷启用单四边图集子区连续平铺，写入扩展四边形对应的晶格 UV 起止区间。
    ///
    /// 与 [`Self::with_image_inspector_params`] 互斥：平铺路径复用 `p2`、`line_width` 与 `extra`
    /// 传递逻辑晶格坐标范围，同时保持 `p0/p1` 存放图集子区边界以彻底消除双线性边缘渗色。
    #[inline]
    #[must_use]
    pub const fn with_image_subrect_tiling(
        mut self,
        tile_uv0: [f32; 2],
        tile_uv1: [f32; 2],
    ) -> Self {
        self.flags = (self.flags & !IMAGE_FLAG_INSPECTOR_PARAMS) | IMAGE_FLAG_SUBRECT_TILE;
        self.p2 = tile_uv0;
        self.line_width = tile_uv1[0];
        self.extra = tile_uv1[1].to_bits();
        self
    }

    /// 若图像载荷启用了单四边图集子区平铺，则返回其逻辑晶格 UV 起止区间 `(tile_uv0, tile_uv1)`。
    #[inline]
    #[must_use]
    pub const fn image_subrect_tiling(&self) -> Option<([f32; 2], [f32; 2])> {
        if (self.flags & IMAGE_FLAG_SUBRECT_TILE) != 0 {
            Some((self.p2, [self.line_width, f32::from_bits(self.extra)]))
        } else {
            None
        }
    }

    /// 为图像载荷绑定 64B 扩展检视参数索引，将 `idx` 写入 `_reserved[1]`（`pad1`）并置位 [`IMAGE_FLAG_EXTENDED_INSPECTOR`]。
    ///
    /// 本方法绝不清除 [`IMAGE_FLAG_SUBRECT_TILE`]（第 14 位），也不触碰 `p2`/`line_width`/`extra`，
    /// 因此可与 [`Self::with_image_subrect_tiling`] 任意顺序组合调用、完全正交共存。
    #[inline]
    #[must_use]
    pub const fn with_extended_inspector_idx(mut self, idx: u32) -> Self {
        self.flags |= IMAGE_FLAG_EXTENDED_INSPECTOR;
        self._reserved[1] = idx;
        self
    }

    /// 判断图像载荷是否启用了 64B 扩展检视参数通道（第 15 位）。
    #[inline]
    #[must_use]
    pub const fn image_has_extended_inspector(&self) -> bool {
        (self.flags & IMAGE_FLAG_EXTENDED_INSPECTOR) != 0
    }

    /// 若图像载荷启用了 64B 扩展检视参数通道，则返回其缓冲索引 `inspector_idx`。
    #[inline]
    #[must_use]
    pub const fn image_extended_inspector_idx(&self) -> Option<u32> {
        if (self.flags & IMAGE_FLAG_EXTENDED_INSPECTOR) != 0 {
            Some(self._reserved[1])
        } else {
            None
        }
    }

    /// 为图像载荷绑定 64B 双纹理对比差值参数索引，将 `idx` 写入 `_reserved[2]`（`pad2`）
    /// 并置位 [`IMAGE_FLAG_COMPARE_DIFF`]。
    ///
    /// 本方法绝不触碰 `_reserved[0]` / `_reserved[1]`、`p2`/`line_width`/`extra` 或其他标志位，
    /// 与 [`Self::with_extended_inspector_idx`]、[`Self::with_image_subrect_tiling`] 及
    /// [`Self::with_image_inspector_params`] 100% 正交共存。
    #[inline]
    #[must_use]
    pub const fn with_compare_diff_idx(mut self, idx: u32) -> Self {
        self.flags |= IMAGE_FLAG_COMPARE_DIFF;
        self._reserved[2] = idx;
        self
    }

    /// 判断图像载荷是否启用了 64B 双纹理对比差值通道（第 16 位）。
    #[inline]
    #[must_use]
    pub const fn image_has_compare_diff(&self) -> bool {
        (self.flags & IMAGE_FLAG_COMPARE_DIFF) != 0
    }

    /// 若图像载荷启用了 64B 双纹理对比差值通道，则返回其缓冲索引 `compare_diff_idx`。
    #[inline]
    #[must_use]
    pub const fn image_compare_diff_idx(&self) -> Option<u32> {
        if (self.flags & IMAGE_FLAG_COMPARE_DIFF) != 0 {
            Some(self._reserved[2])
        } else {
            None
        }
    }

    /// 设置或清除图像越界透明边界守卫标志（第 17 位，[`IMAGE_FLAG_TRANSPARENT_BORDER`]）。
    #[inline]
    #[must_use]
    pub const fn with_image_transparent_border(mut self, enable: bool) -> Self {
        if enable {
            self.flags |= IMAGE_FLAG_TRANSPARENT_BORDER;
        } else {
            self.flags &= !IMAGE_FLAG_TRANSPARENT_BORDER;
        }
        self
    }

    /// 判断图像载荷是否启用了越界透明边界守卫标志（第 17 位）。
    #[inline]
    #[must_use]
    pub const fn image_transparent_border(&self) -> bool {
        (self.flags & IMAGE_FLAG_TRANSPARENT_BORDER) != 0
    }

    /// 构造程序化 SDF 网格载荷（次网格与主网格两级间距、线宽及颜色打包在同一 48B 载荷中）。
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn procedural_grid(
        origin_offset: [f32; 2],
        minor_spacing: f32,
        major_spacing: f32,
        minor_line_width: f32,
        major_line_width: f32,
        minor_rgba: [u8; 4],
        major_rgba: [u8; 4],
    ) -> Self {
        Self::procedural_grid_ex(
            origin_offset,
            minor_spacing,
            major_spacing,
            minor_line_width,
            major_line_width,
            minor_rgba,
            major_rgba,
            0.0,
            0,
        )
    }

    /// 构造带视口旋转角（弧度）与模式（`0 = Lines`, `1 = Dots`）的程序化 SDF 网格载荷。
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn procedural_grid_ex(
        origin_offset: [f32; 2],
        minor_spacing: f32,
        major_spacing: f32,
        minor_line_width: f32,
        major_line_width: f32,
        minor_rgba: [u8; 4],
        major_rgba: [u8; 4],
        rotation_rad: f32,
        mode: u32,
    ) -> Self {
        Self {
            p0: origin_offset,
            p1: [minor_spacing, major_spacing],
            p2: [minor_line_width, major_line_width],
            line_width: rotation_rad,
            extra: pack_rgba8(minor_rgba),
            flags: pack_rgba8(major_rgba),
            _reserved: [mode, 0, 0],
        }
    }
}

/// 间接绘制命令；内存布局与 `VkDrawIndirectCommand` 兼容。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct DrawIndirectCommand {
    pub vertex_count: u32,
    pub instance_count: u32,
    pub first_vertex: u32,
    pub first_instance: u32,
}

impl DrawIndirectCommand {
    #[must_use]
    pub const fn new(instance_count: u32, first_instance: u32) -> Self {
        Self {
            vertex_count: 4,
            instance_count,
            first_vertex: 0,
            first_instance,
        }
    }
}

/// 存储在 `prim_type_and_flags` 高 16 位中的标志。
///
/// 第 0..2 位为**子元素顺序**，同时构成 64 位排序键的低字节，
/// 确保节点阴影始终在背景之后、边框始终在最前。
#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Pod, Zeroable)]
pub struct PrimFlags(pub u16);

impl PrimFlags {
    pub const EMPTY: Self = Self(0);
    /// 子元素顺序掩码（`SubElement`）。
    pub const SUB_ELEMENT_MASK: Self = Self(0b111);
    /// 字形位于深色表面上：启用字干加粗补偿。
    pub const DARK_BG: Self = Self(1 << 3);
    /// 将 RGBA 图集作为多通道距离场（MTSDF）采样。
    pub const MSDF: Self = Self(1 << 4);
    /// 文本行被截断；着色器可柔化尾部边缘。
    pub const ELLIPSIS: Self = Self(1 << 5);
    /// 使用水平亚像素相位光栅化（`Atlas_R8` 相位层）。
    pub const SUBPIXEL: Self = Self(1 << 6);
    /// 使用不透明副主题 LUT（`PushConstants::scratch_bda2`）解析语义色。
    ///
    /// 透明云母窗口下，叠在窗内不透明实底表面上的图元置位该标志以绕过透明云母校准规则；
    /// 不透明窗口或 `scratch_bda2 == 0` 时着色器自动回退至主 `theme_lut_bda`。
    /// `common.slang` 中的 `FLAG_OPAQUE_SURFACE` 与此值严格镜像。
    pub const OPAQUE_SURFACE: Self = Self(1 << 7);
    /// 使用 `extra_payload_idx` 中存储的线性渐变填充。
    ///
    /// 第 5、6 位已被 `ELLIPSIS`/`SUBPIXEL` 占用，故渐变标记从第 8 位开始。
    /// `common.slang` 与此值严格镜像。
    pub const GRADIENT_LINEAR: Self = Self(1 << 8);
    /// 使用径向渐变填充（圆心 `p0`，半径向量 `p1`）。
    pub const GRADIENT_RADIAL: Self = Self(1 << 9);
    /// 该图元为 `InnerShadow` 子元素：`shadow_blur` 为内阴影模糊半径，填充令牌为阴影颜色。
    pub const INNER_SHADOW: Self = Self(1 << 10);
    /// 曲线描边不做抗锯齿，按像素步进绘制。
    ///
    /// WinUI 的复选框勾选标记由 Composition 几何绘制，参考截图中是一条硬边
    /// 折线（覆盖率只有 0 或 1）。普通曲线保留解析抗锯齿。
    pub const NO_AA: Self = Self(1 << 11);
    /// `fill_token_or_uv` 直接携带小端 sRGB RGBA8 颜色，而非主题 LUT 令牌。
    pub const DIRECT_RGBA_FILL: Self = Self(1 << 12);
    /// `border_token_or_tex` 直接携带小端 sRGB RGBA8 边框/描边颜色，而非主题 LUT 令牌。
    pub const DIRECT_RGBA_BORDER: Self = Self(1 << 13);
    /// 使用 `extra_payload_idx` 中的程序化像素正方形棋盘格载荷填充。
    pub const CHECKERBOARD: Self = Self(1 << 14);
    /// 豁免全局圆角风格覆写（对应 `prim_type_and_flags` 全局第 31 位，用于头像/胶囊/语义圆等）。
    pub const CORNER_EXEMPT: Self = Self(1 << 15);

    /// 任意渐变标记掩码。
    pub const GRADIENT_ANY: Self = Self(Self::GRADIENT_LINEAR.0 | Self::GRADIENT_RADIAL.0);

    #[inline]
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    #[inline]
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// 根据子元素类型与附加标志构建标志字。
    #[must_use]
    pub const fn with_sub(sub: SubElement, extra: Self) -> Self {
        Self((sub as u16) | extra.0)
    }

    /// 提取编码在低 3 位中的子元素类型。
    #[must_use]
    pub const fn sub_element(self) -> u8 {
        (self.0 & Self::SUB_ELEMENT_MASK.0) as u8
    }
}

impl core::ops::BitOr for PrimFlags {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// 所有管线共用的**唯一** 128 字节 Push Constant 块。
///
/// 前 72 字节为 `FramePushConstants`；尾部携带计算阶段的暂存地址与计数器。
/// 图形管线推送整块并将尾部清零，从而使单个 `VkPipelineLayout` 即可服务于
/// uber 着色器与全部六个计算阶段（且严格位于 128 字节保证下限之内）。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct PushConstants {
    pub frame: FramePushConstants,
    /// 当前计算调度的元素数量。
    pub prim_count: u32,
    /// 基数排序位偏移（0、8、16、… 56）。
    pub digit: u32,
    /// 当前排序 Pass 中 256 元素块的数量。
    pub block_count: u32,
    /// 通用暂存字（各阶段含义不同）。
    pub aux: u32,
    pub scratch_bda: u64,
    pub scratch_bda2: u64,
    pub scratch_bda3: u64,
    pub scratch_bda4: u64,
    pub scratch_bda5: u64,
}

const _: () = assert!(core::mem::size_of::<PushConstants>() == 128);

impl PushConstants {
    /// Push Constant 范围字节大小。
    pub const SIZE: u32 = core::mem::size_of::<Self>() as u32;

    /// 仅构建包含帧前缀的 Push Constant 块（供大多数调用方使用）。
    #[must_use]
    pub fn from_frame(frame: FramePushConstants) -> Self {
        Self {
            frame,
            ..Default::default()
        }
    }

    /// 构建包含帧前缀与扩展检视参数 BDA 的图形 Pass Push Constant 块。
    ///
    /// 复用计算阶段专用的 `scratch_bda5`（偏移 120）传递当前帧的 `GpuInspectorParams`
    /// 物理设备地址（无扩展检视参数时为 `0`），保持 128B 总尺寸零扩容。
    #[must_use]
    pub fn from_frame_with_inspector(frame: FramePushConstants, inspector_params_bda: u64) -> Self {
        Self {
            frame,
            scratch_bda5: inspector_params_bda,
            ..Default::default()
        }
    }

    /// 构建包含帧前缀、爆炸视图 3D 参数 BDA 与扩展检视参数 BDA 的图形 Pass Push Constant 块。
    ///
    /// 复用图形 Pass 空闲的 `scratch_bda`（偏移 88）传递 `ExplodedViewParamsBuf` 地址，
    /// 并保留 `scratch_bda5`（偏移 120）传递 `GpuInspectorParams` 地址，保持 128B 总尺寸零扩容。
    #[must_use]
    pub fn from_frame_with_exploded(
        frame: FramePushConstants,
        exploded_params_bda: u64,
        inspector_params_bda: u64,
    ) -> Self {
        Self {
            frame,
            scratch_bda: exploded_params_bda,
            scratch_bda5: inspector_params_bda,
            ..Default::default()
        }
    }

    /// 构建包含帧前缀、双纹理对比参数 BDA（`scratch_bda4`，偏移 112）与扩展检视参数 BDA
    /// （`scratch_bda5`，偏移 120）的图形 Pass Push Constant 块，保持 128B 总尺寸零扩容。
    #[must_use]
    pub fn from_frame_with_inspector_and_compare(
        frame: FramePushConstants,
        inspector_params_bda: u64,
        compare_diff_params_bda: u64,
    ) -> Self {
        Self {
            frame,
            scratch_bda4: compare_diff_params_bda,
            scratch_bda5: inspector_params_bda,
            ..Default::default()
        }
    }

    /// 构建包含帧前缀、爆炸视图 3D 参数 BDA（`scratch_bda`）、双纹理对比参数 BDA
    /// （`scratch_bda4`，偏移 112）与扩展检视参数 BDA（`scratch_bda5`，偏移 120）的图形 Pass
    /// Push Constant 块，保持 128B 总尺寸零扩容。
    #[must_use]
    pub fn from_frame_with_exploded_and_compare(
        frame: FramePushConstants,
        exploded_params_bda: u64,
        inspector_params_bda: u64,
        compare_diff_params_bda: u64,
    ) -> Self {
        Self {
            frame,
            scratch_bda: exploded_params_bda,
            scratch_bda4: compare_diff_params_bda,
            scratch_bda5: inspector_params_bda,
            ..Default::default()
        }
    }

    /// 设置图形 Pass 使用的不透明副主题 LUT BDA（复用 `scratch_bda2`，偏移 96）。
    ///
    /// 不透明窗口或未启用双 LUT 时传入 `0`，保持零扩容与零额外开销。
    #[must_use]
    pub const fn with_opaque_theme_lut(mut self, opaque_theme_lut_bda: u64) -> Self {
        self.scratch_bda2 = opaque_theme_lut_bda;
        self
    }
}

/// Dual-Kawase 模糊 Pass 的 Push Constant。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct BlurPush {
    /// UV 空间源区域：`(x, y, width, height)`。
    pub uv_rect: [f32; 4],
    /// 目标像素尺寸。
    pub dst_size: [f32; 2],
    /// 逻辑像素模糊半径。
    pub radius: f32,
    /// 当前降采样/升采样迭代轮次。
    pub iteration: u32,
}

impl BlurPush {
    /// 模糊管线布局的 Push Constant 大小契约。
    pub const SIZE: u32 = core::mem::size_of::<Self>() as u32;
}

/// 应用内亚克力与背景虚化合成 Pass 的 Push Constant（80 字节，ADR-0067 / ADR-0069）。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct BackdropCompositePush {
    /// 物理像素矩形：`(x, y, width, height)`。
    pub rect: [f32; 4],
    /// 圆角半径：左上、右上、右下、左下。
    pub radii: [f32; 4],
    /// 亚克力色调叠层：`(r, g, b, tint_opacity)`（归一化 sRGB）；全零时仅输出纯模糊。
    pub tint_color: [f32; 4],
    /// 物理材质参数：`(luminosity_opacity, noise_opacity, saturation, corner_n)`。
    pub params: [f32; 4],
    /// 扩展调制参数：`(fade_opacity, 0.0, 0.0, 0.0)`；`fade_opacity` 控制整体淡入淡出透明度 `[0.0, 1.0]`。
    pub extra: [f32; 4],
}

impl BackdropCompositePush {
    /// 背景合成管线布局的 Push Constant 大小契约。
    pub const SIZE: u32 = core::mem::size_of::<Self>() as u32;
}

/// 透明预乘 Resolve Pass 的 Push Constant（16 字节，ADR-0128）。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SrgbPremulResolvePush {
    /// 当前主题的名义线性背板参考色（来自 `Renderer::surface_color`）。
    pub nominal_backdrop_linear: [f32; 4],
}

impl SrgbPremulResolvePush {
    /// sRGB-Premul Resolve Push Constant 大小契约（16 字节）。
    pub const SIZE: u32 = core::mem::size_of::<Self>() as u32;
}

/// 单个增量散布补丁，内存布局与 `scatter.comp` 兼容。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct GpuScatterPatch {
    pub dst_offset: u32,
    pub src_offset: u32,
    pub len: u32,
    pub _pad: u32,
}

/// 剔除 Pass 生成的 `(key, primitive_index)` 二元组。
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct SortedEntry {
    pub key: u64,
    pub index: u32,
    pub _pad: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, offset_of, size_of};

    #[test]
    fn push_constants_fit_one_block() {
        // 声明的 9 个字段合计 72B（5 个 BDA 指针 + 3 个 vec2 + 2 个标量），
        // 所有字段均必需，且 72B 仍远低于 128B 保证下限。
        assert_eq!(size_of::<FramePushConstants>(), 72);
        assert_eq!(align_of::<FramePushConstants>(), 8);
        assert_eq!(FramePushConstants::SIZE, 72);
    }

    #[test]
    fn push_constant_offsets_are_pinned() {
        assert_eq!(offset_of!(FramePushConstants, primitives_bda), 0);
        assert_eq!(offset_of!(FramePushConstants, transforms_bda), 8);
        assert_eq!(offset_of!(FramePushConstants, clips_bda), 16);
        assert_eq!(offset_of!(FramePushConstants, theme_lut_bda), 24);
        assert_eq!(offset_of!(FramePushConstants, payloads_bda), 32);
        assert_eq!(offset_of!(FramePushConstants, camera_chunk), 40);
        assert_eq!(offset_of!(FramePushConstants, camera_local), 48);
        assert_eq!(offset_of!(FramePushConstants, viewport_size), 56);
        assert_eq!(offset_of!(PushConstants, scratch_bda2), 96);
        assert_eq!(PrimFlags::OPAQUE_SURFACE.bits(), 1 << 7);
    }

    #[test]
    fn push_constants_with_opaque_theme_lut_preserves_other_slots() {
        let frame = FramePushConstants {
            theme_lut_bda: 0x1000,
            ..Default::default()
        };
        let pc = PushConstants::from_frame_with_inspector_and_compare(frame, 0x5000, 0x4000)
            .with_opaque_theme_lut(0x2000);
        assert_eq!(size_of::<PushConstants>(), 128);
        assert_eq!(pc.frame.theme_lut_bda, 0x1000);
        assert_eq!(pc.scratch_bda2, 0x2000);
        assert_eq!(pc.scratch_bda4, 0x4000);
        assert_eq!(pc.scratch_bda5, 0x5000);
        assert_eq!(pc.with_opaque_theme_lut(0).scratch_bda2, 0);
    }

    #[test]
    fn primitive_is_one_cache_line() {
        assert_eq!(size_of::<GpuPrimitiveInstance>(), PRIMITIVE_STRIDE);
        assert_eq!(align_of::<GpuPrimitiveInstance>(), 64);
        // 每个字段均落入同一条 64B 缓存行内。
        assert_eq!(offset_of!(GpuPrimitiveInstance, chunk_id), 0);
        assert_eq!(offset_of!(GpuPrimitiveInstance, local_pos), 8);
        assert_eq!(offset_of!(GpuPrimitiveInstance, size), 16);
        assert_eq!(offset_of!(GpuPrimitiveInstance, corner_radii), 24);
        assert_eq!(offset_of!(GpuPrimitiveInstance, border_width), 32);
        assert_eq!(offset_of!(GpuPrimitiveInstance, shadow_blur), 34);
        assert_eq!(offset_of!(GpuPrimitiveInstance, transform_idx), 36);
        assert_eq!(offset_of!(GpuPrimitiveInstance, clip_idx), 40);
        assert_eq!(offset_of!(GpuPrimitiveInstance, fill_token_or_uv), 44);
        assert_eq!(offset_of!(GpuPrimitiveInstance, border_token_or_tex), 48);
        assert_eq!(offset_of!(GpuPrimitiveInstance, prim_type_and_flags), 52);
        assert_eq!(offset_of!(GpuPrimitiveInstance, z_and_opacity), 56);
        assert_eq!(offset_of!(GpuPrimitiveInstance, extra_payload_idx), 60);
    }

    #[test]
    fn arrays_of_primitives_are_tightly_packed() {
        let mut v = vec![GpuPrimitiveInstance::default(); 16];
        for (i, p) in v.iter_mut().enumerate() {
            p.local_pos = [i as f32, 0.0];
        }
        let bytes: &[u8] = bytemuck::cast_slice(&v);
        assert_eq!(bytes.len(), 16 * PRIMITIVE_STRIDE);
        // 步长校验：第 3 个实例的 local_pos.x 位于 3*64 + 8。
        let off = 3 * PRIMITIVE_STRIDE + 8;
        assert_eq!(
            f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()),
            3.0
        );
    }

    #[test]
    fn type_and_blend_packing_round_trips() {
        let w = GpuPrimitiveInstance::pack_type(PrimType::Curve, BlendMode::Additive, 0xbeef);
        assert_eq!(
            GpuPrimitiveInstance::unpack_type(w),
            (PrimType::Curve, BlendMode::Additive, 0xbeef)
        );

        // 2-bit BlendMode、6-bit corner_curve_u6 与 CORNER_EXEMPT（bit 31）互不串扰。
        let p = GpuPrimitiveInstance {
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Replace,
                PrimFlags::DIRECT_RGBA_FILL.bits(),
            ),
            ..Default::default()
        }
        .with_corner_n(unbound_math::CORNER_N_IOS_SQUIRCLE)
        .with_corner_exempt();
        assert_eq!(p.prim_type(), PrimType::RoundedRect);
        assert_eq!(p.blend_mode(), BlendMode::Replace);
        assert_eq!(p.corner_curve_code(), 3);
        assert!((p.corner_n() - unbound_math::CORNER_N_IOS_SQUIRCLE).abs() < 1e-6);
        assert!(p.is_corner_exempt());
        assert_eq!(
            GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags),
            (
                PrimType::RoundedRect,
                BlendMode::Replace,
                PrimFlags::DIRECT_RGBA_FILL.bits() | PrimFlags::CORNER_EXEMPT.bits(),
            )
        );
        assert_eq!(p.prim_type_and_flags & (1u32 << 31), 1u32 << 31);

        // 默认实例的 corner_n 应解码为标准圆弧 2.0，且非豁免。
        let def = GpuPrimitiveInstance::default();
        assert_eq!(def.corner_curve_code(), 0);
        assert!((def.corner_n() - CORNER_N_ROUND).abs() < 1e-6);
        assert!(!def.is_corner_exempt());
    }

    #[test]
    fn opacity_and_depth_pack_without_crosstalk() {
        let p = GpuPrimitiveInstance {
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(0xabcd, 0.5),
            ..Default::default()
        };
        assert_eq!(p.depth_u16(), 0xabcd);
        assert!((p.opacity() - 0.5).abs() < 2e-5);
        assert!((p.depth() - 0.670_58).abs() < 1e-3);
    }

    #[test]
    fn opacity_clamps() {
        assert_eq!(
            GpuPrimitiveInstance::pack_z_opacity(0, 4.0) & 0xffff,
            0xffff
        );
        assert_eq!(GpuPrimitiveInstance::pack_z_opacity(0, -1.0) & 0xffff, 0);
    }

    #[test]
    fn animation_bit_does_not_alias_the_index() {
        let mut p = GpuPrimitiveInstance {
            transform_idx: 1234,
            ..Default::default()
        };
        assert!(!p.is_animated());
        assert_eq!(p.transform_index(), 1234);
        p.transform_idx |= TRANSFORM_ANIMATED_BIT;
        assert!(p.is_animated());
        assert_eq!(p.transform_index(), 1234);
    }

    #[test]
    fn radii_and_border_round_trip_through_f16() {
        let mut p = GpuPrimitiveInstance::default();
        p.set_radii([4.0, 8.0, 12.0, 16.0]);
        assert_eq!(p.radii(), [4.0, 8.0, 12.0, 16.0]);
        p.set_border_width(1.0);
        assert_eq!(p.border_width(), 1.0);
        p.set_shadow_blur(24.0);
        assert_eq!(p.shadow_blur(), 24.0);
    }

    #[test]
    fn clip_node_is_16_byte_aligned_and_80_bytes() {
        assert_eq!(size_of::<GpuClipNode>(), 80);
        assert_eq!(align_of::<GpuClipNode>(), 16);
        let c = GpuClipNode::from_aabb([0.0, 0.0, 10.0, 10.0]);
        assert_eq!(c.corner_n, [CORNER_N_ROUND, CORNER_N_ROUND]);
        assert_eq!(c._pad, [0, 0]);
        assert!(!c.is_empty());
        assert!(GpuClipNode::from_aabb([10.0, 0.0, 0.0, 10.0]).is_empty());

        let custom = c.with_corner_n(0, 3.0).with_corner_n(1, f32::NAN);
        assert!((custom.corner_n[0] - 3.0).abs() < 1e-6);
        assert!((custom.corner_n[1] - CORNER_N_ROUND).abs() < 1e-6);
    }

    /// `ClipNode` 布局必须与 `common.slang` 中的 `struct ClipNode` 严格一致。
    ///
    /// 两侧通过物理设备地址绑定，无反射检查机制。std430 强制 `vec4` 16 字节对齐、
    /// `vec2`/`uvec2` 8 字节对齐，尾部 `_pad` 锁定总长 80 字节。
    #[test]
    fn clip_node_layout_matches_the_shader_struct() {
        assert_eq!(offset_of!(GpuClipNode, aabb_clip), 0);
        assert_eq!(offset_of!(GpuClipNode, rounded_clip_0), 16);
        assert_eq!(offset_of!(GpuClipNode, rounded_clip_1), 32);
        assert_eq!(offset_of!(GpuClipNode, radii_0), 48);
        assert_eq!(offset_of!(GpuClipNode, radii_1), 56);
        assert_eq!(offset_of!(GpuClipNode, corner_n), 64);
        assert_eq!(offset_of!(GpuClipNode, _pad), 72);
        // 圆角半径数组等价于两个打包 f16 的 `u32`，与着色器中的 `uvec2` 成员完全对应。
        assert_eq!(size_of::<[u16; 4]>(), 8);
    }

    /// 着色器 `ClipNode` 的成员顺序必须与 Rust 结构体完全镜像。
    ///
    /// 两侧通过物理设备地址绑定，任一侧重排字段都会静默破坏索引 > 0 的裁剪节点。
    /// 本测试解析 Slang 源码并比对成员顺序与 Rust 字段顺序。
    #[test]
    fn shader_clip_node_member_order_matches_the_rust_struct() {
        let slang = include_str!("../shaders/common.slang");
        let start = slang
            .find("public struct ClipNode {")
            .expect("common.slang must declare `public struct ClipNode`");
        let body = slang
            .get(start..)
            .expect("`struct ClipNode` offset must be a UTF-8 boundary");
        let (_, body) = body.split_once('{').expect("`struct ClipNode` must open");
        let (body, _) = body
            .split_once('}')
            .expect("`struct ClipNode` must be closed");

        // 按声明顺序收集成员类型。
        let members: Vec<&str> = body
            .lines()
            .filter_map(|line| {
                let line = line.split("//").next().unwrap_or("").trim();
                let line = line.strip_prefix("public ").unwrap_or(line).trim();
                let mut parts = line.split_whitespace();
                let ty = parts.next()?;
                // 忽略成员名称，仅类型决定内存布局。
                parts.next()?;
                Some(ty)
            })
            .collect();
        assert_eq!(
            members,
            vec![
                "float4", "float4", "float4", "uint2", "uint2", "float2", "uint2"
            ],
            "the shader's ClipNode member order changed; mirror it in `GpuClipNode`"
        );

        // std430 规则：`float4` 为 16 字节对齐，`float2`/`uint2` 为 8 字节对齐。
        let mut offset = 0usize;
        let mut offsets = Vec::new();
        for ty in &members {
            let (align, size) = match *ty {
                "float4" => (16usize, 16usize),
                "float2" | "uint2" => (8, 8),
                other => panic!("unhandled Slang type `{other}` in ClipNode"),
            };
            offset = (offset + align - 1) & !(align - 1);
            offsets.push(offset);
            offset += size;
        }
        assert_eq!(offsets, vec![0, 16, 32, 48, 56, 64, 72]);
        assert_eq!(offset, 80, "the shader's ClipNode must stay 80 bytes");
    }

    #[test]
    fn transform_is_32_bytes_and_round_trips() {
        assert_eq!(size_of::<GpuTransform>(), 32);
        assert_eq!(align_of::<GpuTransform>(), 16);
        let m = unbound_math::Affine2::around(
            unbound_math::Vec2::new(4.0, 4.0),
            unbound_math::Vec2::new(2.0, 2.0),
            0.5,
            unbound_math::Vec2::new(1.0, 0.0),
        );
        let t = GpuTransform::from_affine(m);
        assert_eq!(t.to_affine(), m);
        assert!(GpuTransform::default().is_identity());
    }

    #[test]
    fn affine_around_non_zero_origin_90_180_270_and_flips() {
        use core::f32::consts::{FRAC_PI_2, PI};
        let origin_rel = unbound_math::Vec2::new(250.0, 180.0);
        let size = unbound_math::Vec2::new(100.0, 60.0);
        let pivot = origin_rel + size * 0.5;
        let angles = [0.0_f32, FRAC_PI_2, PI, 3.0 * FRAC_PI_2];
        let flips = [(false, false), (true, false), (false, true), (true, true)];

        for &angle in &angles {
            for &(fx, fy) in &flips {
                let scale = unbound_math::Vec2::new(
                    if fx { -1.0 } else { 1.0 },
                    if fy { -1.0 } else { 1.0 },
                );
                let affine =
                    unbound_math::Affine2::around(pivot, scale, angle, unbound_math::Vec2::ZERO);
                let gpu = GpuTransform::from_affine(affine);
                let m = gpu.linear; // [m00, m01, m10, m11] 列主序
                let trans = unbound_math::Vec2::new(gpu.translation[0], gpu.translation[1]);

                let mul_m = |v: unbound_math::Vec2| {
                    unbound_math::Vec2::new(m[0] * v.x + m[2] * v.y, m[1] * v.x + m[3] * v.y)
                };
                // 与 uber.vert / cull.comp / opaque_core.vert 一致：eff_origin = m * origin_rel + trans
                let eff_origin = mul_m(origin_rel) + trans;

                // 局部中心点在变换后必须保持在 pivot 处（误差 < 1e-4）。
                let local_center = size * 0.5;
                let world_center = eff_origin + mul_m(local_center);
                assert!(
                    (world_center.x - pivot.x).abs() < 1e-4
                        && (world_center.y - pivot.y).abs() < 1e-4,
                    "center mismatch for angle={angle}, flip=({fx},{fy}): {world_center:?} vs {pivot:?}"
                );

                // 四个角点经过 eff_origin + m * local_k 与逆矩阵重建后必须严格还原局部坐标。
                let det = m[0] * m[3] - m[1] * m[2];
                assert!(det.abs() > 0.5);
                let inv_det = 1.0 / det;
                let mul_inv_m = |v: unbound_math::Vec2| {
                    unbound_math::Vec2::new(
                        (m[3] * v.x - m[2] * v.y) * inv_det,
                        (-m[1] * v.x + m[0] * v.y) * inv_det,
                    )
                };
                for local in [
                    unbound_math::Vec2::ZERO,
                    unbound_math::Vec2::new(size.x, 0.0),
                    unbound_math::Vec2::new(0.0, size.y),
                    size,
                ] {
                    let p_rel = eff_origin + mul_m(local);
                    let expected = affine.apply(origin_rel + local);
                    assert!((p_rel.x - expected.x).abs() < 1e-4);
                    assert!((p_rel.y - expected.y).abs() < 1e-4);
                    let recovered = mul_inv_m(p_rel - eff_origin);
                    assert!((recovered.x - local.x).abs() < 1e-4);
                    assert!((recovered.y - local.y).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn payload_is_48_bytes() {
        assert_eq!(size_of::<GpuPayload>(), 48);
        assert_eq!(align_of::<GpuPayload>(), 16);
    }

    #[test]
    fn draw_command_matches_vulkan_layout() {
        assert_eq!(size_of::<DrawIndirectCommand>(), 16);
        let c = DrawIndirectCommand::new(7, 42);
        assert_eq!(c.vertex_count, 4);
        assert_eq!(c.instance_count, 7);
        assert_eq!(c.first_instance, 42);
    }

    #[test]
    fn pass_layer_and_prim_type_normalise_unknowns() {
        assert_eq!(PrimType::from_u8(99), PrimType::RoundedRect);
        assert_eq!(BlendMode::from_u8(9), BlendMode::Normal);
        assert_eq!(PassLayer::from_u8(77), PassLayer::Overlay);
        assert_eq!(PassLayer::portal(0), PassLayer::from_u8(2));
        assert_eq!(PassLayer::portal(253), PassLayer::from_u8(255));
        assert_eq!(PassLayer::portal(254), PassLayer::Debug);
        assert!(PrimType::Glyph.is_text());
        assert!(!PrimType::Image.is_text());
    }

    #[test]
    fn push_constants_are_exactly_128_bytes() {
        assert_eq!(size_of::<PushConstants>(), 128);
        assert_eq!(PushConstants::SIZE, 128);
        assert_eq!(offset_of!(PushConstants, frame), 0);
        assert_eq!(offset_of!(PushConstants, prim_count), 72);
        assert_eq!(offset_of!(PushConstants, digit), 76);
        assert_eq!(offset_of!(PushConstants, block_count), 80);
        assert_eq!(offset_of!(PushConstants, aux), 84);
        assert_eq!(offset_of!(PushConstants, scratch_bda), 88);
        assert_eq!(offset_of!(PushConstants, scratch_bda4), 112);
        assert_eq!(offset_of!(PushConstants, scratch_bda5), 120);
    }

    #[test]
    fn gpu_inspector_params_is_64_bytes_aligned_16() {
        assert_eq!(size_of::<GpuInspectorParams>(), 64);
        assert_eq!(align_of::<GpuInspectorParams>(), 16);
        assert_eq!(GpuInspectorParams::STRIDE, 64);
        assert_eq!(offset_of!(GpuInspectorParams, tone_map_op), 0);
        assert_eq!(offset_of!(GpuInspectorParams, channel_mode), 4);
        assert_eq!(offset_of!(GpuInspectorParams, alpha_mode), 8);
        assert_eq!(offset_of!(GpuInspectorParams, normal_mode), 12);
        assert_eq!(offset_of!(GpuInspectorParams, exposure_ev), 16);
        assert_eq!(offset_of!(GpuInspectorParams, gamma), 20);
        assert_eq!(offset_of!(GpuInspectorParams, reinhard_white_point), 24);
        assert_eq!(offset_of!(GpuInspectorParams, mip_level), 28);
        assert_eq!(offset_of!(GpuInspectorParams, range_min), 32);
        assert_eq!(offset_of!(GpuInspectorParams, range_max), 36);
        assert_eq!(offset_of!(GpuInspectorParams, overexposure_threshold), 40);
        assert_eq!(offset_of!(GpuInspectorParams, flags), 44);
        assert_eq!(offset_of!(GpuInspectorParams, _reserved), 48);

        let pc = PushConstants::from_frame_with_inspector(
            FramePushConstants::default(),
            0xDEAD_BEEF_CAFE_0000,
        );
        assert_eq!(pc.scratch_bda5, 0xDEAD_BEEF_CAFE_0000);
        assert_eq!(size_of::<FramePushConstants>(), 72);
    }

    #[test]
    fn extended_inspector_and_subrect_tiling_are_orthogonal() {
        assert_eq!(IMAGE_FLAG_EXTENDED_INSPECTOR, 1 << 15);
        assert_eq!(IMAGE_FLAG_EXTENDED_INSPECTOR & IMAGE_FLAG_SUBRECT_TILE, 0);
        assert_eq!(
            IMAGE_FLAG_EXTENDED_INSPECTOR & IMAGE_FLAG_INSPECTOR_PARAMS,
            0
        );

        // 先平铺后扩展检视：两者标志与数据均完整保留。
        let tile_then_ext = GpuPayload::image_sampled(
            [0.1, 0.2],
            [0.6, 0.8],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Bicubic,
            false,
        )
        .with_image_subrect_tiling([0.0, 0.0], [3.0, 3.0])
        .with_extended_inspector_idx(7);
        assert_eq!(
            tile_then_ext.image_subrect_tiling(),
            Some(([0.0, 0.0], [3.0, 3.0]))
        );
        assert!(tile_then_ext.image_has_extended_inspector());
        assert_eq!(tile_then_ext.image_extended_inspector_idx(), Some(7));
        assert!(!tile_then_ext.image_has_inspector_params());

        // 先扩展检视后平铺：with_image_subrect_tiling 仅清除旧 bit 12，保留 bit 15 与 _reserved[1]。
        let ext_then_tile = GpuPayload::image_sampled(
            [0.1, 0.2],
            [0.6, 0.8],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Lanczos3,
            false,
        )
        .with_image_inspector_params(0.0, 1.0, 1.0, 1.0, 0.0)
        .with_extended_inspector_idx(42)
        .with_image_subrect_tiling([-1.0, -1.0], [2.0, 2.0]);
        assert_eq!(
            ext_then_tile.image_subrect_tiling(),
            Some(([-1.0, -1.0], [2.0, 2.0]))
        );
        assert!(ext_then_tile.image_has_extended_inspector());
        assert_eq!(ext_then_tile.image_extended_inspector_idx(), Some(42));
        assert!(!ext_then_tile.image_has_inspector_params());
    }

    #[test]
    fn gpu_compare_diff_params_is_64_bytes_aligned_16_with_locked_offsets() {
        assert_eq!(size_of::<GpuCompareDiffParams>(), 64);
        assert_eq!(align_of::<GpuCompareDiffParams>(), 16);
        assert_eq!(GpuCompareDiffParams::STRIDE, 64);
        assert_eq!(offset_of!(GpuCompareDiffParams, second_texture_slot), 0);
        assert_eq!(offset_of!(GpuCompareDiffParams, mode), 4);
        assert_eq!(offset_of!(GpuCompareDiffParams, diff_op), 8);
        assert_eq!(offset_of!(GpuCompareDiffParams, color_map), 12);
        assert_eq!(offset_of!(GpuCompareDiffParams, second_uv0), 16);
        assert_eq!(offset_of!(GpuCompareDiffParams, second_uv1), 24);
        assert_eq!(offset_of!(GpuCompareDiffParams, align_offset_uv), 32);
        assert_eq!(offset_of!(GpuCompareDiffParams, gain), 40);
        assert_eq!(offset_of!(GpuCompareDiffParams, split_or_alpha), 44);
        assert_eq!(offset_of!(GpuCompareDiffParams, threshold), 48);
        assert_eq!(offset_of!(GpuCompareDiffParams, checker_size), 52);
        assert_eq!(offset_of!(GpuCompareDiffParams, channel_mode), 56);
        assert_eq!(offset_of!(GpuCompareDiffParams, flags), 60);

        let pc = PushConstants::from_frame_with_inspector_and_compare(
            FramePushConstants::default(),
            0xDEAD_BEEF_CAFE_0000,
            0x1234_5678_9ABC_0000,
        );
        assert_eq!(pc.scratch_bda4, 0x1234_5678_9ABC_0000);
        assert_eq!(pc.scratch_bda5, 0xDEAD_BEEF_CAFE_0000);

        let pc_ex = PushConstants::from_frame_with_exploded_and_compare(
            FramePushConstants::default(),
            0xAAAA_BBBB_CCCC_0000,
            0xDEAD_BEEF_CAFE_0000,
            0x1234_5678_9ABC_0000,
        );
        assert_eq!(pc_ex.scratch_bda, 0xAAAA_BBBB_CCCC_0000);
        assert_eq!(pc_ex.scratch_bda4, 0x1234_5678_9ABC_0000);
        assert_eq!(pc_ex.scratch_bda5, 0xDEAD_BEEF_CAFE_0000);
    }

    #[test]
    fn compare_diff_flag_and_payload_slot_are_orthogonal_to_all_existing_image_flags() {
        assert_eq!(IMAGE_FLAG_COMPARE_DIFF, 1 << 16);
        let existing_mask = IMAGE_CHANNEL_MASK
            | IMAGE_FLAG_DISABLE_ALPHA
            | IMAGE_FILTER_MASK
            | IMAGE_FLAG_HALO_UV
            | IMAGE_FLAG_ROTATE_CCW90
            | IMAGE_ADDRESS_MODE_MASK
            | IMAGE_FLAG_LINEAR_INPUT
            | IMAGE_FLAG_INSPECTOR_PARAMS
            | IMAGE_FLAG_LINEAR_SOURCE
            | IMAGE_FLAG_SUBRECT_TILE
            | IMAGE_FLAG_EXTENDED_INSPECTOR;
        assert_eq!(IMAGE_FLAG_COMPARE_DIFF & existing_mask, 0);

        // 同时启用旧检视参数（_reserved[0]）、扩展检视（_reserved[1]）与双纹理对比（_reserved[2]）。
        let combined = GpuPayload::image_sampled(
            [0.0, 0.0],
            [1.0, 1.0],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Bilinear,
            false,
        )
        .with_image_inspector_params(-1.0, 2.0, 0.5, 2.2, 3.0)
        .with_extended_inspector_idx(11)
        .with_compare_diff_idx(29);
        assert!(combined.image_has_inspector_params());
        assert_eq!(combined._reserved[0], 3.0_f32.to_bits());
        assert_eq!(combined.image_extended_inspector_idx(), Some(11));
        assert!(combined.image_has_compare_diff());
        assert_eq!(combined.image_compare_diff_idx(), Some(29));

        // 组合平铺 + 扩展检视 + 双纹理对比：三标志位互不覆盖。
        let triple = GpuPayload::image_sampled(
            [0.1, 0.2],
            [0.8, 0.9],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Bicubic,
            false,
        )
        .with_compare_diff_idx(5)
        .with_image_subrect_tiling([0.0, 0.0], [2.0, 2.0])
        .with_extended_inspector_idx(9);
        assert_eq!(
            triple.image_subrect_tiling(),
            Some(([0.0, 0.0], [2.0, 2.0]))
        );
        assert_eq!(triple.image_extended_inspector_idx(), Some(9));
        assert_eq!(triple.image_compare_diff_idx(), Some(5));
    }

    #[test]
    fn prim_flags_pack_sub_element_and_markers() {
        let f = PrimFlags::with_sub(SubElement::Border, PrimFlags::DARK_BG);
        assert_eq!(f.sub_element(), SubElement::Border as u8);
        assert!(f.contains(PrimFlags::DARK_BG));
        assert!(!f.contains(PrimFlags::MSDF));
    }

    #[test]
    fn gradient_flags_do_not_collide_with_text_markers() {
        for flag in [
            PrimFlags::GRADIENT_LINEAR,
            PrimFlags::GRADIENT_RADIAL,
            PrimFlags::INNER_SHADOW,
        ] {
            assert_eq!(flag.bits().count_ones(), 1);
            assert_eq!(flag.bits() & PrimFlags::SUB_ELEMENT_MASK.bits(), 0);
            assert_eq!(flag.bits() & PrimFlags::ELLIPSIS.bits(), 0);
            assert_eq!(flag.bits() & PrimFlags::SUBPIXEL.bits(), 0);
        }
        assert_eq!(
            PrimFlags::GRADIENT_ANY.bits(),
            PrimFlags::GRADIENT_LINEAR.bits() | PrimFlags::GRADIENT_RADIAL.bits()
        );
        assert!(PrimFlags::GRADIENT_ANY.contains(PrimFlags::GRADIENT_RADIAL));
    }

    #[test]
    fn gradient_payload_round_trips_its_stop_tokens() {
        let p = GpuPayload::gradient_linear([0.0, 0.0], [1.0, 1.0], 7, 42, 1.6);
        assert_eq!(p.gradient_tokens(), (7, 42));
        assert!((p.gradient_exponent() - 1.6).abs() < 1e-6);
        assert_eq!(p.p0, [0.0, 0.0]);
        assert_eq!(p.p1, [1.0, 1.0]);
        assert_eq!(size_of::<GpuPayload>(), 48);

        let r = GpuPayload::gradient_radial([0.5, 0.5], [0.5, 0.25], 3, 4, 1.0);
        assert_eq!(r.gradient_tokens(), (3, 4));
        assert_eq!(r.p1, [0.5, 0.25]);
    }

    #[test]
    fn blur_push_constants_are_32_bytes() {
        assert_eq!(size_of::<BlurPush>(), 32);
        assert_eq!(align_of::<BlurPush>(), 4);
        assert_eq!(BlurPush::SIZE, 32);
    }

    #[test]
    fn backdrop_composite_push_constants_are_80_bytes() {
        assert_eq!(size_of::<BackdropCompositePush>(), 80);
        assert_eq!(align_of::<BackdropCompositePush>(), 4);
        assert_eq!(BackdropCompositePush::SIZE, 80);
    }

    #[test]
    fn scatter_patch_matches_the_shader_layout() {
        assert_eq!(size_of::<GpuScatterPatch>(), 16);
        let p = GpuScatterPatch {
            dst_offset: 1,
            src_offset: 2,
            len: 64,
            _pad: 0,
        };
        assert_eq!(bytemuck::bytes_of(&p).len(), 16);
    }

    #[test]
    fn sorted_entry_is_16_bytes() {
        assert_eq!(size_of::<SortedEntry>(), 16);
    }

    #[test]
    fn bounds_include_shadow_bleed() {
        let mut p = GpuPrimitiveInstance {
            local_pos: [10.0, 20.0],
            size: [100.0, 50.0],
            ..Default::default()
        };
        p.set_shadow_blur(4.0);
        let (min, max) = p.bounds_with_shadow();
        assert_eq!(min, [-2.0, 8.0]);
        assert_eq!(max, [122.0, 82.0]);
    }

    #[test]
    fn image_channel_mask_and_alpha_flag_pack_into_payload() {
        assert_eq!(ImageChannelMask::default(), ImageChannelMask::Rgba);
        let p_rgba =
            GpuPayload::image_with_channel([0.1, 0.2], [0.9, 0.8], ImageChannelMask::Rgba, true);
        assert_eq!(p_rgba.p0, [0.1, 0.2]);
        assert_eq!(p_rgba.p1, [0.9, 0.8]);
        assert_eq!(p_rgba.flags, 0);

        let p_red_no_alpha =
            GpuPayload::image_with_channel([0.0, 0.0], [1.0, 1.0], ImageChannelMask::Red, false);
        assert_eq!(p_red_no_alpha.flags & 0x7, ImageChannelMask::Red as u32);
        assert_ne!(p_red_no_alpha.flags & IMAGE_FLAG_DISABLE_ALPHA, 0);

        let p_luma =
            GpuPayload::image_with_channel([0.0, 0.0], [1.0, 1.0], ImageChannelMask::Luma, true);
        assert_eq!(p_luma.flags, 5);
        assert_eq!(p_luma.flags & IMAGE_FLAG_DISABLE_ALPHA, 0);
        assert_eq!(p_luma.image_filter(), ExternalTextureFilter::Bilinear);
        assert!(!p_luma.image_has_halo_uv());
    }

    #[test]
    fn image_filter_seven_tiers_and_halo_flag_pack_into_payload() {
        assert_eq!(
            ExternalTextureFilter::default(),
            ExternalTextureFilter::Bilinear
        );
        assert_eq!(
            ExternalTextureFilter::Linear,
            ExternalTextureFilter::Bilinear
        );
        let all = [
            ExternalTextureFilter::Bilinear,
            ExternalTextureFilter::Nearest,
            ExternalTextureFilter::Trilinear,
            ExternalTextureFilter::Bicubic,
            ExternalTextureFilter::Mitchell,
            ExternalTextureFilter::Lanczos2,
            ExternalTextureFilter::Lanczos3,
        ];
        for (idx, filter) in all.iter().copied().enumerate() {
            assert_eq!(filter.as_u8() as usize, idx);
            assert_eq!(ExternalTextureFilter::from_u8(idx as u8), filter);
            let pl = GpuPayload::image_sampled(
                [4.0 / 520.0, 4.0 / 520.0],
                [516.0 / 520.0, 516.0 / 520.0],
                ImageChannelMask::Green,
                false,
                filter,
                true,
            );
            assert_eq!(pl.flags & 0x7, ImageChannelMask::Green as u32);
            assert_ne!(pl.flags & IMAGE_FLAG_DISABLE_ALPHA, 0);
            assert_eq!(pl.image_filter(), filter);
            assert!(pl.image_has_halo_uv());
        }
        assert!(ExternalTextureFilter::Bicubic.is_shader_reconstructed());
        assert!(ExternalTextureFilter::Mitchell.is_shader_reconstructed());
        assert!(ExternalTextureFilter::Lanczos2.is_shader_reconstructed());
        assert!(ExternalTextureFilter::Lanczos3.is_shader_reconstructed());
        assert!(!ExternalTextureFilter::Bilinear.is_shader_reconstructed());
        assert!(!ExternalTextureFilter::Nearest.is_shader_reconstructed());
        assert!(!ExternalTextureFilter::Trilinear.is_shader_reconstructed());
    }

    #[test]
    fn image_address_mode_packs_into_payload_bits_9_to_10_without_crosstalk() {
        use crate::pipeline::TextureAddressMode;

        assert_eq!(IMAGE_ADDRESS_MODE_SHIFT, 9);
        assert_eq!(IMAGE_ADDRESS_MODE_MASK, 0x3 << 9);
        assert_eq!(IMAGE_ADDRESS_MODE_MASK & IMAGE_FILTER_MASK, 0);
        assert_eq!(IMAGE_ADDRESS_MODE_MASK & IMAGE_FLAG_HALO_UV, 0);
        assert_eq!(IMAGE_ADDRESS_MODE_MASK & IMAGE_FLAG_ROTATE_CCW90, 0);
        assert_eq!(IMAGE_ADDRESS_MODE_MASK & IMAGE_FLAG_LINEAR_INPUT, 0);
        assert_eq!(IMAGE_FLAG_LINEAR_INPUT & IMAGE_FLAG_INSPECTOR_PARAMS, 0);
        assert_eq!(IMAGE_FLAG_INSPECTOR_PARAMS & IMAGE_FLAG_SUBRECT_TILE, 0);
        assert_eq!(IMAGE_FLAG_LINEAR_SOURCE & IMAGE_FLAG_SUBRECT_TILE, 0);
        let base = GpuPayload::image_sampled(
            [0.0, 0.0],
            [1.0, 1.0],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Linear,
            false,
        );
        assert!(!base.image_linear_source());
        let with_linear = base.with_image_linear_source(true);
        assert!(with_linear.image_linear_source());
        assert_ne!(with_linear.flags & IMAGE_FLAG_LINEAR_SOURCE, 0);
        assert!(
            !with_linear
                .with_image_linear_source(false)
                .image_linear_source()
        );

        let subrect_pl = GpuPayload::image_sampled(
            [0.25, 0.25],
            [0.5, 0.5],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Bilinear,
            false,
        )
        .with_image_address_mode(crate::pipeline::TextureAddressMode::MirroredRepeat)
        .with_image_rotate_ccw90(true)
        .with_image_subrect_tiling([-1.0, -2.0], [3.0, 4.0]);
        assert_eq!(
            subrect_pl.image_subrect_tiling(),
            Some(([-1.0, -2.0], [3.0, 4.0]))
        );
        assert!(!subrect_pl.image_has_inspector_params());

        let inspector_pl =
            GpuPayload::image_with_channel([0.0, 0.0], [1.0, 1.0], ImageChannelMask::Rgba, true)
                .with_image_linear_input(true)
                .with_image_inspector_params(-0.5, 2.5, 1.25, 2.2, 3.0);
        assert_eq!(size_of::<GpuPayload>(), 48);
        assert!(inspector_pl.image_linear_input());
        assert!(inspector_pl.image_has_inspector_params());
        assert_eq!(inspector_pl.image_inspector_range(), (-0.5, 2.5));
        assert_eq!(inspector_pl.image_inspector_exposure(), 1.25);
        assert_eq!(inspector_pl.image_inspector_gamma(), 2.2);
        assert_eq!(inspector_pl.image_inspector_mip_level(), 3.0);

        let base = GpuPayload::image_sampled(
            [0.0, 0.0],
            [2.0, 2.0],
            ImageChannelMask::Blue,
            false,
            ExternalTextureFilter::Lanczos3,
            true,
        )
        .with_image_rotate_ccw90(true);
        assert_eq!(base.image_address_mode(), TextureAddressMode::ClampToEdge);

        for (mode, expected_bits) in [
            (TextureAddressMode::ClampToEdge, 0u32),
            (TextureAddressMode::Repeat, 1u32),
            (TextureAddressMode::MirroredRepeat, 2u32),
        ] {
            let pl = base.with_image_address_mode(mode);
            assert_eq!(
                (pl.flags & IMAGE_ADDRESS_MODE_MASK) >> IMAGE_ADDRESS_MODE_SHIFT,
                expected_bits
            );
            assert_eq!(pl.image_address_mode(), mode);
            assert_eq!(pl.flags & 0x7, ImageChannelMask::Blue as u32);
            assert_ne!(pl.flags & IMAGE_FLAG_DISABLE_ALPHA, 0);
            assert_eq!(pl.image_filter(), ExternalTextureFilter::Lanczos3);
            assert!(pl.image_has_halo_uv());
            assert!(pl.image_rotate_ccw90());
        }

        // 覆盖已有寻址模式时应清除旧位而不残留脏位。
        let overwritten = base
            .with_image_address_mode(TextureAddressMode::MirroredRepeat)
            .with_image_address_mode(TextureAddressMode::Repeat);
        assert_eq!(overwritten.image_address_mode(), TextureAddressMode::Repeat);
    }

    #[test]
    fn procedural_grid_prim_type_and_payload_pack_cleanly() {
        assert_eq!(PrimType::ProceduralGrid as u8, 8);
        assert_eq!(PrimType::from_u8(8), PrimType::ProceduralGrid);
        assert!(!PrimType::ProceduralGrid.is_text());

        let w = GpuPrimitiveInstance::pack_type(PrimType::ProceduralGrid, BlendMode::Normal, 1);
        assert_eq!(
            GpuPrimitiveInstance::unpack_type(w),
            (PrimType::ProceduralGrid, BlendMode::Normal, 1)
        );

        let minor = [0x11, 0x22, 0x33, 0x44];
        let major = [0xAA, 0xBB, 0xCC, 0xDD];
        assert_eq!(pack_rgba8(minor), 0x4433_2211);
        assert_eq!(pack_rgba8(major), 0xDDCC_BBAA);

        let pl = GpuPayload::procedural_grid([4.0, -8.0], 16.0, 64.0, 1.0, 2.0, minor, major);
        assert_eq!(pl.p0, [4.0, -8.0]);
        assert_eq!(pl.p1, [16.0, 64.0]);
        assert_eq!(pl.p2, [1.0, 2.0]);
        assert_eq!(pl.extra, 0x4433_2211);
        assert_eq!(pl.flags, 0xDDCC_BBAA);
        assert_eq!(size_of::<GpuPayload>(), 48);
    }

    #[test]
    fn direct_rgba_flags_gradient_rgba_checkerboard_and_triangle_payloads_pack_cleanly() {
        assert_eq!(PrimType::Triangle as u8, 9);
        assert_eq!(PrimType::from_u8(9), PrimType::Triangle);
        assert!(!PrimType::Triangle.is_text());
        assert_eq!(PrimType::ConcaveCorner as u8, 11);
        assert_eq!(PrimType::from_u8(11), PrimType::ConcaveCorner);
        assert!(!PrimType::ConcaveCorner.is_text());

        // 标志位互不重叠。
        let new_flags = [
            PrimFlags::DIRECT_RGBA_FILL,
            PrimFlags::DIRECT_RGBA_BORDER,
            PrimFlags::CHECKERBOARD,
        ];
        for flag in new_flags {
            assert_eq!(flag.bits() & PrimFlags::SUB_ELEMENT_MASK.bits(), 0);
            assert_eq!(flag.bits() & PrimFlags::GRADIENT_ANY.bits(), 0);
            assert_eq!(flag.bits() & PrimFlags::NO_AA.bits(), 0);
        }
        assert_eq!(
            PrimFlags::DIRECT_RGBA_FILL.bits() & PrimFlags::DIRECT_RGBA_BORDER.bits(),
            0
        );
        assert_eq!(
            PrimFlags::DIRECT_RGBA_FILL.bits() & PrimFlags::CHECKERBOARD.bits(),
            0
        );

        // 直接 RGBA8 渐变载荷。
        let start = [20, 40, 60, 255];
        let end = [200, 180, 160, 128];
        let g = GpuPayload::gradient_linear_rgba([0.0, 0.5], [1.0, 0.5], start, end, 1.0);
        assert!(g.is_direct_rgba_gradient());
        assert_eq!(g.gradient_rgba_stops(), Some((start, end)));
        assert_eq!(g.gradient_exponent(), 1.0);

        let token_g = GpuPayload::gradient_linear([0.0, 0.0], [1.0, 1.0], 2, 5, 1.0);
        assert!(!token_g.is_direct_rgba_gradient());
        assert!(!token_g.is_mirrored_gradient());
        assert_eq!(token_g.gradient_rgba_stops(), None);

        // 对称钟形包络渐变载荷（主题令牌与直接 RGBA8 双路径均正交兼容）。
        assert_eq!(GRADIENT_MIRRORED, GRADIENT_FLAG_MIRRORED);
        assert_eq!(GRADIENT_FLAG_DIRECT_RGBA & GRADIENT_FLAG_MIRRORED, 0);
        let mirrored_token =
            GpuPayload::gradient_linear_mirrored([-0.4, 0.0], [0.4, 0.15], 11, 22, 1.0);
        assert!(mirrored_token.is_mirrored_gradient());
        assert!(!mirrored_token.is_direct_rgba_gradient());
        assert_eq!(mirrored_token.gradient_tokens(), (11, 22));
        assert_eq!(mirrored_token.gradient_exponent(), 1.0);

        let mirrored_rgba =
            GpuPayload::gradient_linear_rgba_mirrored([0.0, 0.5], [1.0, 0.5], start, end, 1.2);
        assert!(mirrored_rgba.is_mirrored_gradient());
        assert!(mirrored_rgba.is_direct_rgba_gradient());
        assert_eq!(mirrored_rgba.gradient_rgba_stops(), Some((start, end)));
        assert_eq!(mirrored_rgba.gradient_exponent(), 1.2);

        // 棋盘格载荷。
        let cb =
            GpuPayload::checkerboard([2.0, 3.0], 12.0, [220, 220, 220, 255], [180, 180, 180, 255]);
        assert_eq!(cb.p0, [2.0, 3.0]);
        assert_eq!(cb.p1[0], 12.0);
        assert_eq!(unpack_rgba8(cb.extra), [220, 220, 220, 255]);
        assert_eq!(unpack_rgba8(cb.flags), [180, 180, 180, 255]);

        // 三角形载荷。
        let tri = GpuPayload::triangle(
            [0.0, 0.0],
            [10.0, 0.0],
            [5.0, 10.0],
            TRIANGLE_EDGE_AA_0 | TRIANGLE_EDGE_AA_2,
        );
        assert_eq!(tri.p0, [0.0, 0.0]);
        assert_eq!(tri.p1, [10.0, 0.0]);
        assert_eq!(tri.p2, [5.0, 10.0]);
        assert_eq!(tri.flags, TRIANGLE_EDGE_AA_0 | TRIANGLE_EDGE_AA_2);
        assert_eq!(size_of::<GpuPrimitiveInstance>(), 64);
        assert_eq!(size_of::<GpuPayload>(), 48);
    }

    #[test]
    fn is_filled_with_distinguishes_solid_token_fills_from_strokes_and_invisible_prims() {
        use unbound_theme::Token;

        let make_prim =
            |kind: PrimType, fill: Token, border: Token, flags: PrimFlags, opacity: f32| {
                GpuPrimitiveInstance {
                    size: [120.0, 32.0],
                    fill_token_or_uv: u32::from(fill.raw()),
                    border_token_or_tex: u32::from(border.raw()),
                    prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                        kind,
                        BlendMode::Normal,
                        flags.bits(),
                    ),
                    z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(10, opacity),
                    ..GpuPrimitiveInstance::default()
                }
            };

        // 正常实心圆角矩形与其它实心图元应命中对应令牌，且不命中其他令牌或 Token::NONE。
        let solid = make_prim(
            PrimType::RoundedRect,
            Token::ACCENT,
            Token::NONE,
            PrimFlags::EMPTY,
            1.0,
        );
        assert!(solid.is_filled_with(Token::ACCENT));
        assert!(!solid.is_filled_with(Token::SURFACE));
        assert!(!solid.is_filled_with(Token::NONE));

        for solid_kind in [
            PrimType::Curve,
            PrimType::Line,
            PrimType::Triangle,
            PrimType::Arc,
            PrimType::ConcaveCorner,
        ] {
            let p = make_prim(
                solid_kind,
                Token::ACCENT,
                Token::NONE,
                PrimFlags::EMPTY,
                1.0,
            );
            assert!(p.is_filled_with(Token::ACCENT));
        }

        // 焦点环（PrimType::Stroke + Token::NONE 填充）绝不能误命中。
        let focus_ring = make_prim(
            PrimType::Stroke,
            Token::NONE,
            Token::ACCENT,
            PrimFlags::EMPTY,
            1.0,
        );
        assert!(!focus_ring.is_filled_with(Token::ACCENT));
        assert!(!focus_ring.is_filled_with(Token::NONE));

        // 即便 Stroke 携带非零 fill 字段，也不应被视为实心填充。
        let stroke_with_fill = make_prim(
            PrimType::Stroke,
            Token::ACCENT,
            Token::ACCENT,
            PrimFlags::EMPTY,
            1.0,
        );
        assert!(!stroke_with_fill.is_filled_with(Token::ACCENT));

        // 不可见（opacity == 0）图元不应命中。
        let hidden = make_prim(
            PrimType::RoundedRect,
            Token::ACCENT,
            Token::NONE,
            PrimFlags::EMPTY,
            0.0,
        );
        assert!(!hidden.is_filled_with(Token::ACCENT));

        // 非实心图元类型不应命中。
        for non_solid in [
            PrimType::Shadow,
            PrimType::Image,
            PrimType::Glyph,
            PrimType::GlyphColor,
            PrimType::ProceduralGrid,
        ] {
            let p = make_prim(non_solid, Token::ACCENT, Token::NONE, PrimFlags::EMPTY, 1.0);
            assert!(!p.is_filled_with(Token::ACCENT));
        }

        // Direct RGBA / 渐变 / 棋盘格等非令牌填充标志不应命中。
        for flag in [
            PrimFlags::DIRECT_RGBA_FILL,
            PrimFlags::GRADIENT_LINEAR,
            PrimFlags::GRADIENT_RADIAL,
            PrimFlags::CHECKERBOARD,
        ] {
            let p = make_prim(PrimType::RoundedRect, Token::ACCENT, Token::NONE, flag, 1.0);
            assert!(!p.is_filled_with(Token::ACCENT));
        }
    }

    #[test]
    fn gpu_clip_node_corner_exempt_flag_round_trips_and_preserves_80b_layout() {
        assert_eq!(core::mem::size_of::<GpuClipNode>(), 80);
        assert_eq!(core::mem::align_of::<GpuClipNode>(), 16);

        let mut clip = GpuClipNode::from_aabb([0.0, 0.0, 100.0, 100.0]);
        assert!(!clip.is_corner_exempt());

        clip.set_corner_exempt(true);
        assert!(clip.is_corner_exempt());
        assert_eq!(
            clip._pad[0] & CLIP_FLAG_CORNER_EXEMPT,
            CLIP_FLAG_CORNER_EXEMPT
        );

        clip.set_corner_exempt(false);
        assert!(!clip.is_corner_exempt());

        let exempt = GpuClipNode::from_aabb([0.0, 0.0, 50.0, 50.0]).with_corner_exempt();
        assert!(exempt.is_corner_exempt());
    }

    #[test]
    fn gpu_clip_node_default_uses_noop_rounded_clip_sentinel() {
        let clip = GpuClipNode::default();
        assert_eq!(clip.aabb_clip, [0.0; 4]);
        assert_eq!(clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
        assert_eq!(clip.rounded_clip_1, NOOP_ROUNDED_CLIP);
        assert_eq!(clip.radii_0, [0; 4]);
        assert_eq!(clip.radii_1, [0; 4]);
        assert!(!is_finite_rounded_clip(NOOP_ROUNDED_CLIP));
        assert!(!is_finite_rounded_clip(clip.rounded_clip_0));
        assert!(!is_finite_rounded_clip(clip.rounded_clip_1));
        assert!(is_finite_rounded_clip([16.0, 32.0, 100.0, 40.0]));
        assert!(!is_finite_rounded_clip([0.0, 0.0, 1.0e8, 40.0]));
        assert!(!is_finite_rounded_clip([0.0, 0.0, 40.0, 1.0e8]));
    }

    #[test]
    fn gradient_premultiplied_interpolation_is_monotonic_across_disjoint_alphas() {
        // 复现暗底不透明底色（a = 1.0）与低透明度白色薄纱高光（a = 6/255）跨透明度混合，
        // 在硬件 SRC_ALPHA / ONE_MINUS_SRC_ALPHA 合成到暗色背景后，亮度必须严格单调，
        // 绝不出现非预乘 mix 造成的中间白峰或中心暗凹槽。
        let c0 = [0.0103_f32, 0.0103, 0.0103, 1.0];
        let c1 = [1.0_f32, 1.0, 1.0, 6.0 / 255.0];
        let bg = 0.0097_f32;

        let composite_luma = |g: [f32; 4]| g[0] * g[3] + bg * (1.0 - g[3]);
        let start_luma = composite_luma(interpolate_gradient_premultiplied(c0, c1, 0.0));
        let end_luma = composite_luma(interpolate_gradient_premultiplied(c0, c1, 1.0));
        assert!(end_luma > start_luma);

        let mut prev = start_luma;
        for step in 0..=100 {
            let t = step as f32 / 100.0;
            let g = interpolate_gradient_premultiplied(c0, c1, t);
            assert!(g.iter().all(|v| v.is_finite()));
            let luma = composite_luma(g);
            assert!(
                luma + 1e-6 >= prev,
                "composited luma must be monotonic at t={t}: prev={prev}, luma={luma}"
            );
            assert!(
                luma <= end_luma + 1e-6,
                "composited luma must not overshoot endpoint at t={t}: luma={luma}, end={end_luma}"
            );
            prev = luma;
        }

        // 透明羽化渐变（全透明黑 -> 不透明白）在 t > 0 时不应引入暗边污染。
        let feather_mid =
            interpolate_gradient_premultiplied([0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 1.0, 1.0], 0.5);
        assert!((feather_mid[0] - 1.0).abs() < 1e-6);
        assert!((feather_mid[1] - 1.0).abs() < 1e-6);
        assert!((feather_mid[2] - 1.0).abs() < 1e-6);
        assert!((feather_mid[3] - 0.5).abs() < 1e-6);

        // 两端均为不透明色时，预乘插值与直接线性插值完全一致。
        let opaque_a = [0.2_f32, 0.4, 0.6, 1.0];
        let opaque_b = [0.8_f32, 0.5, 0.1, 1.0];
        for t in [0.0_f32, 0.25, 0.5, 0.75, 1.0] {
            let got = interpolate_gradient_premultiplied(opaque_a, opaque_b, t);
            for ch in 0..4 {
                let expected = opaque_a[ch] * (1.0 - t) + opaque_b[ch] * t;
                assert!((got[ch] - expected).abs() < 1e-6);
            }
        }

        // 双全透明端点安全返回零值无 NaN，且越界 t 被安全钳制。
        let zero =
            interpolate_gradient_premultiplied([1.0, 0.5, 0.2, 0.0], [0.3, 0.7, 0.9, 0.0], 0.5);
        assert_eq!(zero, [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(
            interpolate_gradient_premultiplied(opaque_a, opaque_b, -0.5),
            opaque_a
        );
        assert_eq!(
            interpolate_gradient_premultiplied(opaque_a, opaque_b, 1.5),
            opaque_b
        );
        // 非有限 `t` 必须安全回退为端点 `c0`，不得产出 NaN。
        assert_eq!(
            interpolate_gradient_premultiplied(opaque_a, opaque_b, f32::NAN),
            opaque_a
        );
        assert_eq!(
            interpolate_gradient_premultiplied(opaque_a, opaque_b, f32::INFINITY),
            opaque_a
        );
        assert_eq!(
            GpuPrimitiveInstance::pack_z_opacity(12, f32::NAN) & 0xFFFF,
            0
        );
        assert_eq!(
            GpuPrimitiveInstance::pack_z_opacity(12, f32::INFINITY) & 0xFFFF,
            0
        );
    }

    #[test]
    fn common_slang_gradient_color_uses_premultiplied_alpha_interpolation() {
        let src = include_str!("../shaders/common.slang");
        let (_, body) = src
            .split_once(
                "public float4 gradient_color_for(PC pc, Payload pl, float t, bool use_opaque)",
            )
            .expect("gradient_color_for must exist in common.slang");
        let (fn_src, _) = body
            .split_once("\n}\n")
            .expect("gradient_color_for closing brace");

        assert!(fn_src.contains("c0.rgb * c0.a"));
        assert!(fn_src.contains("c1.rgb * c1.a"));
        assert!(fn_src.contains("pm.rgb / pm.a"));
        assert!(
            !fn_src.contains("return lerp(c0, c1,") && !fn_src.contains("return mix(c0, c1,"),
            "gradient_color must not use straight RGBA lerp/mix"
        );
    }
}
