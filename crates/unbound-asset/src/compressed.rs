//! 纯 CPU 压缩纹理（BC7）载荷校验、同页混合多页图集分配器、帧级上传节拍队列与软解降级。
//!
//! 本模块严格保持零 GPU 依赖与零 `unsafe` 代码，为上层 `unbound-app` 与 `unbound-gpu`
//! 提供确定性的 BC7 压缩纹理建模能力：
//!
//! 1. **格式与载荷校验**：强校验 4×4 块对齐、非零尺寸与精确字节长度（1 B/px）。
//! 2. **大小分流与同页双轴混合多页分配**：`HybridMultiPageAtlasAllocator` 在固定 `2048×2048`
//!    多页空间内统一精确宽列池、精确高行池与 Guillotine BSSF 共边合并，配合活跃页按档位可用条带索引
//!    与最大空闲矩形缓存，支持活跃页优先、冷却空页隔离复用与整页清空重置。
//! 3. **帧级上传节拍队列**：`CompressedUploadQueue` 按 `UploadPacingBudget` 双维度封顶
//!    （条数 + 字节数）按 FIFO 排空，支持按 `AssetId` 去重覆写与离屏取消。
//! 4. **纯 Rust 软解降级**：`decode_bc7_to_rgba8_fallback` 对 Mode 6 块精确解码为 RGBA8，
//!    供无 BC7 硬件或无头环境安全回退。

use std::collections::{HashMap, VecDeque};

use crate::transfer::{AssetError, AssetId};

/// BC7 压缩块的像素边长（4×4 像素块）。
pub const BC7_BLOCK_DIM: u32 = 4;

/// 单个 BC7 压缩块的字节大小（16 字节 / 128 位）。
pub const BC7_BLOCK_BYTES: usize = 16;

/// BC7 多页动态图集单页的像素边长（2048×2048）。
pub const BC7_ATLAS_PAGE_SIZE: u32 = 2048;

/// BC7 多页动态图集单页占用的显存字节数（精确 1 B/px，共 4 MiB）。
pub const BC7_ATLAS_PAGE_BYTES: u64 = (BC7_ATLAS_PAGE_SIZE as u64) * (BC7_ATLAS_PAGE_SIZE as u64);

/// 默认压缩纹理路由阈值（宽高均不超过 512px 进入多页图集，否则走独立外部槽）。
pub const DEFAULT_COMPRESSED_ATLAS_THRESHOLD: u32 = 512;

/// 默认 4px 块对齐双轴精确条带档位集合（精确宽列与精确高行共用，其余走同页 Guillotine BSSF）。
pub const DEFAULT_COLUMN_WIDTHS: [u32; 5] = [64, 128, 256, 512, 1024];

/// 自由矩形增量前沿共边合并的硬上限轮数，保证主线程释放耗时严格有界。
const MAX_COALESCE_PASSES: usize = 16;

/// Khronos BC7 Mode 6 透明黑块（`r=0, g=0, b=0, a=0`），用于新图集页清零。
pub const BC7_MODE6_TRANSPARENT_BLACK_BLOCK: [u8; 16] =
    [0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// 每帧默认上传条数封顶。
const DEFAULT_MAX_UPLOADS_PER_FRAME: usize = 16;

/// 每帧默认上传字节数封顶（2 MiB）。
const DEFAULT_MAX_BYTES_PER_FRAME: usize = 2 * 1024 * 1024;

/// 待传队列默认容量上限。
const DEFAULT_UPLOAD_QUEUE_CAPACITY: usize = 4096;

/// BC7 4-bit 索引插值权重表（Khronos Data Format Specification）。
const BC7_WEIGHTS4: [u16; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

/// 受支持的压缩像素格式。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CompressedPixelFormat {
    /// BC7 无符号归一化块压缩格式（对应 Vulkan `VK_FORMAT_BC7_UNORM_BLOCK`）。
    Bc7Unorm,
}

impl CompressedPixelFormat {
    /// 返回单个压缩块的像素边长。
    #[must_use]
    pub const fn block_dim(self) -> u32 {
        match self {
            Self::Bc7Unorm => BC7_BLOCK_DIM,
        }
    }

    /// 返回单个压缩块占用的字节数。
    #[must_use]
    pub const fn block_bytes(self) -> usize {
        match self {
            Self::Bc7Unorm => BC7_BLOCK_BYTES,
        }
    }

    /// 计算给定尺寸对应的精确压缩字节长度。
    ///
    /// 若尺寸为零、未按压缩块边长对齐或乘法溢出，则返回 `None`。
    #[must_use]
    pub fn expected_byte_len(self, width: u32, height: u32) -> Option<usize> {
        let dim = self.block_dim();
        if width == 0 || height == 0 || width % dim != 0 || height % dim != 0 {
            return None;
        }
        let blocks_x = usize::try_from(width / dim).ok()?;
        let blocks_y = usize::try_from(height / dim).ok()?;
        blocks_x
            .checked_mul(blocks_y)?
            .checked_mul(self.block_bytes())
    }
}

/// 压缩纹理校验或图集分配期间抛出的错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompressedTextureError {
    /// 宽度或高度为零。
    ZeroDimension {
        /// 请求宽度（像素）。
        width: u32,
        /// 请求高度（像素）。
        height: u32,
    },
    /// 宽度或高度未按压缩块边长对齐。
    UnalignedDimension {
        /// 请求宽度（像素）。
        width: u32,
        /// 请求高度（像素）。
        height: u32,
        /// 要求的块边长（像素）。
        block_dim: u32,
    },
    /// 字节长度与块尺寸计算值不匹配。
    ByteLengthMismatch {
        /// 期望字节数。
        expected: usize,
        /// 实际字节数。
        actual: usize,
        /// 纹理宽度（像素）。
        width: u32,
        /// 纹理高度（像素）。
        height: u32,
    },
    /// 图集区域超出页边界或无可用高度档位。
    InvalidRegion {
        /// 区域起始 X 坐标（像素）。
        x: u32,
        /// 区域起始 Y 坐标（像素）。
        y: u32,
        /// 区域宽度（像素）。
        width: u32,
        /// 区域高度（像素）。
        height: u32,
        /// 图集页边长（像素）。
        page_size: u32,
    },
}

impl core::fmt::Display for CompressedTextureError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ZeroDimension { width, height } => {
                write!(
                    f,
                    "compressed texture dimensions must be non-zero, got {width}x{height}"
                )
            }
            Self::UnalignedDimension {
                width,
                height,
                block_dim,
            } => {
                write!(
                    f,
                    "compressed texture dimensions {width}x{height} are not aligned to {block_dim}x{block_dim} blocks"
                )
            }
            Self::ByteLengthMismatch {
                expected,
                actual,
                width,
                height,
            } => {
                write!(
                    f,
                    "compressed texture byte length mismatch for {width}x{height}: expected {expected} bytes, got {actual}"
                )
            }
            Self::InvalidRegion {
                x,
                y,
                width,
                height,
                page_size,
            } => {
                write!(
                    f,
                    "invalid atlas region ({x}, {y}, {width}x{height}) for page size {page_size}"
                )
            }
        }
    }
}

impl std::error::Error for CompressedTextureError {}

/// 已通过格式、对齐与字节长度校验的压缩纹理载荷。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompressedTexturePayload {
    format: CompressedPixelFormat,
    width: u32,
    height: u32,
    logical_width: u32,
    logical_height: u32,
    pre_rotated_cw90: bool,
    debug_label: Option<String>,
    bytes: Vec<u8>,
}

impl CompressedTexturePayload {
    /// 构造并严格校验压缩纹理载荷。
    ///
    /// # Errors
    /// 当宽高为零、未按 4×4 块对齐或字节长度不匹配时返回 [`CompressedTextureError`]。
    pub fn new(
        format: CompressedPixelFormat,
        width: u32,
        height: u32,
        bytes: Vec<u8>,
    ) -> Result<Self, CompressedTextureError> {
        if width == 0 || height == 0 {
            return Err(CompressedTextureError::ZeroDimension { width, height });
        }
        let block_dim = format.block_dim();
        if width % block_dim != 0 || height % block_dim != 0 {
            return Err(CompressedTextureError::UnalignedDimension {
                width,
                height,
                block_dim,
            });
        }
        let Some(expected) = format.expected_byte_len(width, height) else {
            return Err(CompressedTextureError::ByteLengthMismatch {
                expected: usize::MAX,
                actual: bytes.len(),
                width,
                height,
            });
        };
        if bytes.len() != expected {
            return Err(CompressedTextureError::ByteLengthMismatch {
                expected,
                actual: bytes.len(),
                width,
                height,
            });
        }
        Ok(Self {
            format,
            width,
            height,
            logical_width: width,
            logical_height: height,
            pre_rotated_cw90: false,
            debug_label: None,
            bytes,
        })
    }

    /// 声明该压缩载荷在编码存储前已执行顺时针 90° 预旋转（渲染期由着色器零拷贝逆旋还原）。
    #[must_use]
    pub const fn with_pre_rotated_cw90(mut self, pre_rotated: bool) -> Self {
        self.pre_rotated_cw90 = pre_rotated;
        if pre_rotated && self.logical_width == self.width && self.logical_height == self.height {
            self.logical_width = self.height;
            self.logical_height = self.width;
        }
        self
    }

    /// 显式声明压缩载荷对应的正向逻辑显示宽高（像素，不含 4×4 块对齐填充与预旋转）。
    #[must_use]
    pub const fn with_logical_size(mut self, logical_width: u32, logical_height: u32) -> Self {
        if logical_width > 0 && logical_height > 0 {
            self.logical_width = logical_width;
            self.logical_height = logical_height;
        }
        self
    }

    /// 是否在编码存储前执行了顺时针 90° 预旋转。
    #[must_use]
    pub const fn pre_rotated_cw90(&self) -> bool {
        self.pre_rotated_cw90
    }

    /// 返回正向逻辑显示宽度（像素）。
    #[must_use]
    pub const fn logical_width(&self) -> u32 {
        self.logical_width
    }

    /// 返回正向逻辑显示高度（像素）。
    #[must_use]
    pub const fn logical_height(&self) -> u32 {
        self.logical_height
    }

    /// 返回存储空间中的有效内容像素宽高（扣除 4×4 块对齐填充边）。
    #[must_use]
    pub const fn stored_content_size(&self) -> (u32, u32) {
        let (cw, ch) = if self.pre_rotated_cw90 {
            (self.logical_height, self.logical_width)
        } else {
            (self.logical_width, self.logical_height)
        };
        let clamped_w = if cw > 0 && cw <= self.width {
            cw
        } else {
            self.width
        };
        let clamped_h = if ch > 0 && ch <= self.height {
            ch
        } else {
            self.height
        };
        (clamped_w, clamped_h)
    }

    /// 构造 `CompressedPixelFormat::Bc7Unorm` 载荷的便捷入口。
    ///
    /// # Errors
    /// 当宽高为零、未按 4×4 块对齐或字节长度不匹配时返回 [`CompressedTextureError`]。
    pub fn bc7_unorm(
        width: u32,
        height: u32,
        bytes: Vec<u8>,
    ) -> Result<Self, CompressedTextureError> {
        Self::new(CompressedPixelFormat::Bc7Unorm, width, height, bytes)
    }

    /// 返回压缩像素格式。
    #[must_use]
    pub const fn format(&self) -> CompressedPixelFormat {
        self.format
    }

    /// 返回纹理宽度（像素）。
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// 返回纹理高度（像素）。
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// 为当前压缩纹理载荷附加可读调试标签（供 VRAM 盘点视图展示）。
    #[must_use]
    pub fn with_debug_label(mut self, label: impl Into<String>) -> Self {
        let label = label.into();
        if !label.is_empty() {
            self.debug_label = Some(label);
        }
        self
    }

    /// 返回可选调试标签。
    #[must_use]
    pub fn debug_label(&self) -> Option<&str> {
        self.debug_label.as_deref()
    }

    /// 返回底层压缩块字节切片。
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// 消费载荷并取回底层字节缓冲区。
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// 返回该载荷在显存中占用的精确字节数（BC7 为精确 1 B/px）。
    #[must_use]
    pub fn vram_bytes(&self) -> u64 {
        self.bytes.len() as u64
    }
}

/// 构造符合 Khronos BC7 Mode 6 规范的纯色 16 字节压缩块。
///
/// Mode 6 位布局（小端 128-bit）：
/// - bits `0..7`：模式位 `0b100_0000`（`0x40`）
/// - bits `7..63`：`R0/R1/G0/G1/B0/B1/A0/A1` 各 7 bit
/// - bit `63` / `64`：共享端点低位 `P0` / `P1` 各 1 bit
/// - bits `65..128`：16 个像素插值索引（63 bit，纯色块全为 0）
///
/// 当 `r=0, g=0, b=0, a=0` 时，输出严格等于 [`BC7_MODE6_TRANSPARENT_BLACK_BLOCK`]。
#[must_use]
pub fn bc7_solid_mode6_block(r: u8, g: u8, b: u8, a: u8) -> [u8; 16] {
    let r7 = u128::from(r >> 1);
    let g7 = u128::from(g >> 1);
    let b7 = u128::from(b >> 1);
    let a7 = u128::from(a >> 1);

    // 四个通道共享同一个 1-bit p-bit；采用多数表决以最小化量化误差，同时保证全 0 严格为 0。
    let lsb_ones = (r & 1) + (g & 1) + (b & 1) + (a & 1);
    let p = u128::from(lsb_ones >= 2);

    let bits: u128 = (1u128 << 6)
        | (r7 << 7)
        | (r7 << 14)
        | (g7 << 21)
        | (g7 << 28)
        | (b7 << 35)
        | (b7 << 42)
        | (a7 << 49)
        | (a7 << 56)
        | (p << 63)
        | (p << 64);

    bits.to_le_bytes()
}

/// 纯 Rust 安全软解函数：将 BC7 载荷解码为 RGBA8 像素缓冲区。
///
/// 对 Mode 6 块按 Khronos BC7 规范精确解码所有 16 个像素；对其他有效模式输出确定性、
/// 非崩溃的中性 RGBA8 像素；对保留无效模式按规范输出透明黑，供无 BC7 硬件安全降级使用。
#[must_use]
pub fn decode_bc7_to_rgba8_fallback(payload: &CompressedTexturePayload) -> Vec<u8> {
    let width = payload.width() as usize;
    let height = payload.height() as usize;
    let blocks_x = width / (BC7_BLOCK_DIM as usize);
    let blocks_y = height / (BC7_BLOCK_DIM as usize);
    let Some(rgba_len) = width.checked_mul(height).and_then(|n| n.checked_mul(4)) else {
        return Vec::new();
    };
    let mut rgba = vec![0u8; rgba_len];

    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            let block_idx = by * blocks_x + bx;
            let offset = block_idx * BC7_BLOCK_BYTES;
            let mut block = [0u8; BC7_BLOCK_BYTES];
            block.copy_from_slice(&payload.bytes()[offset..offset + BC7_BLOCK_BYTES]);
            let pixels = decode_bc7_block_rgba8(block);

            for py in 0..4usize {
                for px in 0..4usize {
                    let dst_x = bx * 4 + px;
                    let dst_y = by * 4 + py;
                    let dst_offset = (dst_y * width + dst_x) * 4;
                    rgba[dst_offset..dst_offset + 4].copy_from_slice(&pixels[py * 4 + px]);
                }
            }
        }
    }

    rgba
}

/// 解码单个 16 字节 BC7 压缩块为 4×4 RGBA8 像素。
fn decode_bc7_block_rgba8(block: [u8; 16]) -> [[u8; 4]; 16] {
    let bits = u128::from_le_bytes(block);
    let mode = bits.trailing_zeros();

    if mode == 6 {
        let r0 = ((bits >> 7) & 0x7F) as u8;
        let r1 = ((bits >> 14) & 0x7F) as u8;
        let g0 = ((bits >> 21) & 0x7F) as u8;
        let g1 = ((bits >> 28) & 0x7F) as u8;
        let b0 = ((bits >> 35) & 0x7F) as u8;
        let b1 = ((bits >> 42) & 0x7F) as u8;
        let a0 = ((bits >> 49) & 0x7F) as u8;
        let a1 = ((bits >> 56) & 0x7F) as u8;
        let p0 = ((bits >> 63) & 1) as u8;
        let p1 = ((bits >> 64) & 1) as u8;

        let ep0 = [
            (r0 << 1) | p0,
            (g0 << 1) | p0,
            (b0 << 1) | p0,
            (a0 << 1) | p0,
        ];
        let ep1 = [
            (r1 << 1) | p1,
            (g1 << 1) | p1,
            (b1 << 1) | p1,
            (a1 << 1) | p1,
        ];

        let mut out = [[0u8; 4]; 16];
        for (i, pixel) in out.iter_mut().enumerate() {
            let idx = if i == 0 {
                ((bits >> 65) & 0x7) as usize
            } else {
                ((bits >> (68 + (i - 1) * 4)) & 0xF) as usize
            };
            let w = BC7_WEIGHTS4[idx];
            for ch in 0..4 {
                let interpolated =
                    ((64 - w) * u16::from(ep0[ch]) + w * u16::from(ep1[ch]) + 32) >> 6;
                pixel[ch] = interpolated as u8;
            }
        }
        return out;
    }

    if mode >= 8 {
        // Khronos 规范：高 8 位均无模式置位（含全 0 块）视为保留块，解码为透明黑。
        return [[0, 0, 0, 0]; 16];
    }

    // 其余有效模式（Mode 0..=5、Mode 7）：安全输出确定性的非黑 RGBA8 降级像素。
    let r = block[1] ^ block[5];
    let g = block[2] ^ block[6];
    let b = block[3] ^ block[7];
    [[r, g, b, 0xFF]; 16]
}

/// 将像素边长向上对齐到 4×4 BC7 压缩块边界（零值返回 0）。
#[must_use]
pub const fn align_up_bc7_block(dim: u32) -> u32 {
    if dim == 0 {
        0
    } else {
        dim.div_ceil(BC7_BLOCK_DIM).saturating_mul(BC7_BLOCK_DIM)
    }
}

/// 将 RGBA8 像素缓冲区按 4×4 BC7 块边界执行右/下边缘复制（edge-replicate）填充。
///
/// 当存储内容尺寸（`stored_content_size`）不是 4 的倍数时，离线 BC7 编码前必须复制最外层
/// 有效纹素填齐 4×4 块边界，而非填充透明黑 `[0, 0, 0, 0]`，以杜绝边缘压缩块的透明黑渗色。
///
/// 返回 `(aligned_width, aligned_height, padded_rgba)`。
///
/// # Errors
/// - 当 `width == 0` 或 `height == 0` 时返回 [`CompressedTextureError::ZeroDimension`]；
/// - 当输入字节长度与 `width * height * 4` 不匹配或尺寸溢出时返回
///   [`CompressedTextureError::ByteLengthMismatch`]。
pub fn pad_rgba8_edge_replicate_for_bc7(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<(u32, u32, Vec<u8>), CompressedTextureError> {
    if width == 0 || height == 0 {
        return Err(CompressedTextureError::ZeroDimension { width, height });
    }
    let width_usize =
        usize::try_from(width).map_err(|_| CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        })?;
    let height_usize =
        usize::try_from(height).map_err(|_| CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        })?;
    let expected = width_usize
        .checked_mul(height_usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        })?;
    if rgba.len() != expected {
        return Err(CompressedTextureError::ByteLengthMismatch {
            expected,
            actual: rgba.len(),
            width,
            height,
        });
    }

    let aligned_width = align_up_bc7_block(width);
    let aligned_height = align_up_bc7_block(height);
    if aligned_width == width && aligned_height == height {
        return Ok((width, height, rgba.to_vec()));
    }

    let aligned_w_usize =
        usize::try_from(aligned_width).map_err(|_| CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        })?;
    let aligned_h_usize = usize::try_from(aligned_height).map_err(|_| {
        CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        }
    })?;
    let out_len = aligned_w_usize
        .checked_mul(aligned_h_usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(CompressedTextureError::ByteLengthMismatch {
            expected: usize::MAX,
            actual: rgba.len(),
            width,
            height,
        })?;

    let mut out = vec![0u8; out_len];
    let src_row_bytes = width_usize * 4;
    let dst_row_bytes = aligned_w_usize * 4;

    // 拷贝全部有效行，并将最右侧有效纹素复制到右边缘补齐列。
    for y in 0..height_usize {
        let src_start = y * src_row_bytes;
        let dst_start = y * dst_row_bytes;
        let src_row = &rgba[src_start..src_start + src_row_bytes];
        out[dst_start..dst_start + src_row_bytes].copy_from_slice(src_row);
        let right_edge_pixel = &src_row[src_row_bytes - 4..src_row_bytes];
        for x in width_usize..aligned_w_usize {
            let px_off = dst_start + x * 4;
            out[px_off..px_off + 4].copy_from_slice(right_edge_pixel);
        }
    }

    // 将最底有效行（已含右边缘复制）整行复制到下边缘补齐行，右下角自然复制 (w-1, h-1)。
    let last_valid_row_start = (height_usize - 1) * dst_row_bytes;
    let last_valid_row_end = last_valid_row_start + dst_row_bytes;
    for y in height_usize..aligned_h_usize {
        let dst_start = y * dst_row_bytes;
        out.copy_within(last_valid_row_start..last_valid_row_end, dst_start);
    }

    Ok((aligned_width, aligned_height, out))
}

/// 压缩纹理尺寸分流目标。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CompressedTextureRoute {
    /// 宽高均在阈值以内，进入多页动态图集。
    AtlasPage,
    /// 任一边超过阈值，路由至独立 Bindless 外部纹理槽。
    ExternalStandalone,
}

/// 根据尺寸与阈值决定压缩纹理应进入多页图集还是独立外部槽。
#[must_use]
pub const fn route_compressed_texture(
    width: u32,
    height: u32,
    threshold: u32,
) -> CompressedTextureRoute {
    if width <= threshold && height <= threshold {
        CompressedTextureRoute::AtlasPage
    } else {
        CompressedTextureRoute::ExternalStandalone
    }
}

/// 动态多页图集的稳定逻辑页标识。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AtlasPageId(pub u32);

/// 分配条目的内部归属路径（对外不透明，防止外部耦合内部布局细节）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum AtlasPlacement {
    /// 位于精确宽列池中的指定宽度列内。
    Column { width: u32 },
    /// 位于精确高行池中的指定高度行内。
    Row { height: u32 },
    /// 位于同页 Guillotine 自由矩形池内。
    Guillotine,
}

/// 多页混合图集中的单条已分配区域描述。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AtlasAllocation {
    /// 所属逻辑图集页标识。
    pub page: AtlasPageId,
    /// 区域左上角 X 坐标（像素，4px 对齐）。
    pub x: u32,
    /// 区域左上角 Y 坐标（像素，4px 对齐）。
    pub y: u32,
    /// 条目实际宽度（像素）。
    pub width: u32,
    /// 条目实际高度（像素）。
    pub height: u32,
    /// 所属图集页边长（像素）。
    pub page_size: u32,
    /// 不透明内部归属元数据（区分精确宽列、精确高行与 Guillotine 路径）。
    placement: AtlasPlacement,
}

impl AtlasAllocation {
    /// 计算该分配区域在图集页中的归一化 UV 边界 `[u0, v0, u1, v1]`。
    #[must_use]
    pub fn uv_bounds(&self) -> [f32; 4] {
        if self.page_size == 0 {
            return [0.0, 0.0, 0.0, 0.0];
        }
        let inv = 1.0 / (self.page_size as f32);
        [
            self.x as f32 * inv,
            self.y as f32 * inv,
            self.x.saturating_add(self.width) as f32 * inv,
            self.y.saturating_add(self.height) as f32 * inv,
        ]
    }
}

/// 精确宽列或精确高行内的一维空闲区间（严格按 `offset` 升序维护且两两不相邻、不重叠）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Span1D {
    offset: u32,
    len: u32,
}

/// 精确宽列（垂直一维空闲区间集合）。
#[derive(Clone, Debug)]
struct AtlasColumn {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    tier_idx: usize,
    free_spans: Vec<Span1D>,
    max_free_span: u32,
}

impl AtlasColumn {
    fn recompute_max_free_span(&mut self) {
        self.max_free_span = self.free_spans.iter().map(|s| s.len).max().unwrap_or(0);
    }

    const fn as_rect(&self) -> FreeRect {
        FreeRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    fn is_empty(&self) -> bool {
        self.free_spans.len() == 1
            && self.free_spans[0].offset == self.y
            && self.free_spans[0].len == self.height
    }
}

/// 精确高行（水平一维空闲区间集合）。
#[derive(Clone, Debug)]
struct AtlasRow {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    tier_idx: usize,
    free_spans: Vec<Span1D>,
    max_free_span: u32,
}

impl AtlasRow {
    fn recompute_max_free_span(&mut self) {
        self.max_free_span = self.free_spans.iter().map(|s| s.len).max().unwrap_or(0);
    }

    const fn as_rect(&self) -> FreeRect {
        FreeRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    fn is_empty(&self) -> bool {
        self.free_spans.len() == 1
            && self.free_spans[0].offset == self.x
            && self.free_spans[0].len == self.width
    }
}

/// 同页 Guillotine 自由矩形池中的空闲矩形。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct FreeRect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl FreeRect {
    /// 判断两个矩形在二维空间内是否存在严格正面积交集。
    const fn overlaps(self, other: Self) -> bool {
        self.x < other.x + other.width
            && other.x < self.x + self.width
            && self.y < other.y + other.height
            && other.y < self.y + self.height
    }

    const fn area(self) -> u64 {
        (self.width as u64) * (self.height as u64)
    }
}

/// 若两个空闲矩形共享一整条完整公共边（水平或垂直），返回合并后的单个矩形。
const fn try_merge_shared_edge(a: FreeRect, b: FreeRect) -> Option<FreeRect> {
    if a.y == b.y && a.height == b.height {
        if a.x + a.width == b.x {
            return Some(FreeRect {
                x: a.x,
                y: a.y,
                width: a.width + b.width,
                height: a.height,
            });
        }
        if b.x + b.width == a.x {
            return Some(FreeRect {
                x: b.x,
                y: a.y,
                width: a.width + b.width,
                height: a.height,
            });
        }
    } else if a.x == b.x && a.width == b.width {
        if a.y + a.height == b.y {
            return Some(FreeRect {
                x: a.x,
                y: a.y,
                width: a.width,
                height: a.height + b.height,
            });
        }
        if b.y + b.height == a.y {
            return Some(FreeRect {
                x: a.x,
                y: b.y,
                width: a.width,
                height: a.height + b.height,
            });
        }
    }
    None
}

/// 以新归还矩形为前沿执行增量有界共边合并（硬上限 [`MAX_COALESCE_PASSES`] 轮）。
///
/// 避免全表立方级扫描，确保极端碎片释放场景下主线程耗时严格有界。
fn coalesce_free_rect_frontier(free_rects: &mut Vec<FreeRect>, mut current: FreeRect) {
    for _ in 0..MAX_COALESCE_PASSES {
        let mut merged = None;
        for (idx, candidate) in free_rects.iter().enumerate() {
            if let Some(combined) = try_merge_shared_edge(current, *candidate) {
                merged = Some((idx, combined));
                break;
            }
        }
        if let Some((idx, combined)) = merged {
            free_rects.swap_remove(idx);
            current = combined;
        } else {
            break;
        }
    }
    free_rects.push(current);
}

/// 对有序且互不重叠的一维空闲区间执行严格防重叠释放与即时相邻合并。
fn free_span_1d(spans: &mut Vec<Span1D>, offset: u32, len: u32) -> bool {
    let Some(end) = offset.checked_add(len) else {
        return false;
    };
    let idx = spans.partition_point(|span| span.offset < offset);
    if idx > 0 {
        let prev = spans[idx - 1];
        if prev.offset + prev.len > offset {
            return false;
        }
    }
    if idx < spans.len() {
        let next = spans[idx];
        if end > next.offset {
            return false;
        }
    }

    let merge_prev = idx > 0 && spans[idx - 1].offset + spans[idx - 1].len == offset;
    let merge_next = idx < spans.len() && end == spans[idx].offset;

    match (merge_prev, merge_next) {
        (true, true) => {
            let next_len = spans[idx].len;
            spans[idx - 1].len += len + next_len;
            spans.remove(idx);
        }
        (true, false) => {
            spans[idx - 1].len += len;
        }
        (false, true) => {
            spans[idx].offset = offset;
            spans[idx].len += len;
        }
        (false, false) => {
            spans.insert(idx, Span1D { offset, len });
        }
    }
    true
}

/// 对 `free_rects[rect_idx]` 执行 Shorter Leftover Axis（SAS）分裂并返回分配左上角 `(x, y)`。
///
/// 若待分裂矩形为全高条带（`y == 0 && height == page_size`）且剩余宽度足够容纳最小配置档位，
/// 则强制垂直切割以保留右侧全高自由条带，防止单张非标小图击穿整页列池。
fn guillotine_split_sas(
    free_rects: &mut Vec<FreeRect>,
    rect_idx: usize,
    width: u32,
    height: u32,
    page_size: u32,
    min_tier: Option<u32>,
) -> (u32, u32) {
    let rect = free_rects.swap_remove(rect_idx);
    let rem_w = rect.width - width;
    let rem_h = rect.height - height;
    if rem_w == 0 && rem_h == 0 {
        return (rect.x, rect.y);
    }
    if rem_w == 0 {
        free_rects.push(FreeRect {
            x: rect.x,
            y: rect.y + height,
            width: rect.width,
            height: rem_h,
        });
    } else if rem_h == 0 {
        free_rects.push(FreeRect {
            x: rect.x + width,
            y: rect.y,
            width: rem_w,
            height: rect.height,
        });
    } else {
        let protect_full_height_strip = rect.y == 0
            && rect.height == page_size
            && min_tier.is_some_and(|min_col| rem_w >= min_col);
        let protect_full_width_strip = !protect_full_height_strip
            && rect.x == 0
            && rect.width == page_size
            && min_tier.is_some_and(|min_row| rem_h >= min_row);
        if protect_full_height_strip || (!protect_full_width_strip && rem_w > rem_h) {
            // 垂直切割：右侧保留完整高度，下方保留分配宽度。
            free_rects.push(FreeRect {
                x: rect.x + width,
                y: rect.y,
                width: rem_w,
                height: rect.height,
            });
            free_rects.push(FreeRect {
                x: rect.x,
                y: rect.y + height,
                width,
                height: rem_h,
            });
        } else {
            // 水平切割（Shorter Leftover Axis）：下方保留完整宽度，右侧保留分配高度。
            free_rects.push(FreeRect {
                x: rect.x + width,
                y: rect.y,
                width: rem_w,
                height,
            });
            free_rects.push(FreeRect {
                x: rect.x,
                y: rect.y + height,
                width: rect.width,
                height: rem_h,
            });
        }
    }
    (rect.x, rect.y)
}

/// 紧凑多页位图（每 `u64` 覆盖 64 页，支持任意活跃页数下的 O(1) 摊还低页号优先定位）。
#[derive(Clone, Debug, Default)]
struct PageBitmap {
    words: Vec<u64>,
}

impl PageBitmap {
    fn set(&mut self, index: usize) {
        let word_idx = index / 64;
        let bit = index % 64;
        if word_idx >= self.words.len() {
            self.words.resize(word_idx + 1, 0);
        }
        self.words[word_idx] |= 1u64 << bit;
    }

    fn clear(&mut self, index: usize) {
        let word_idx = index / 64;
        if let Some(word) = self.words.get_mut(word_idx) {
            *word &= !(1u64 << (index % 64));
        }
    }

    fn set_bool(&mut self, index: usize, value: bool) {
        if value {
            self.set(index);
        } else {
            self.clear(index);
        }
    }

    fn clear_all(&mut self) {
        self.words.clear();
    }

    fn word_at(&self, word_idx: usize) -> u64 {
        self.words.get(word_idx).copied().unwrap_or(0)
    }

    fn first_set(&self) -> Option<usize> {
        for (word_idx, &word) in self.words.iter().enumerate() {
            if word != 0 {
                return Some(word_idx * 64 + word.trailing_zeros() as usize);
            }
        }
        None
    }
}

/// 单页可用容量快速提示缓存（按档位最大条带空闲长度 + 最大自由矩形面积/边长）。
#[derive(Clone, Debug)]
struct PageAvailabilityHint {
    max_col_span_by_tier: Vec<u32>,
    max_row_span_by_tier: Vec<u32>,
    max_free_rect_area: u64,
    max_free_rect_w: u32,
    max_free_rect_h: u32,
}

impl PageAvailabilityHint {
    fn new_empty(tier_count: usize, page_size: u32) -> Self {
        Self {
            max_col_span_by_tier: vec![0; tier_count],
            max_row_span_by_tier: vec![0; tier_count],
            max_free_rect_area: (page_size as u64) * (page_size as u64),
            max_free_rect_w: page_size,
            max_free_rect_h: page_size,
        }
    }

    fn reset_empty(&mut self, page_size: u32) {
        self.max_col_span_by_tier.fill(0);
        self.max_row_span_by_tier.fill(0);
        self.max_free_rect_area = (page_size as u64) * (page_size as u64);
        self.max_free_rect_w = page_size;
        self.max_free_rect_h = page_size;
    }

    fn can_fit_free_rect(&self, width: u32, height: u32, req_area: u64) -> bool {
        self.max_free_rect_area >= req_area
            && self.max_free_rect_w >= width
            && self.max_free_rect_h >= height
    }
}

/// 逻辑多页混合图集中的单页状态。
#[derive(Clone, Debug)]
struct AtlasPage {
    id: AtlasPageId,
    active_count: usize,
    columns: Vec<AtlasColumn>,
    rows: Vec<AtlasRow>,
    free_rects: Vec<FreeRect>,
    hint: PageAvailabilityHint,
}

impl AtlasPage {
    /// 创建一张完整空闲的新逻辑页。
    fn new_empty(id: AtlasPageId, page_size: u32, tier_count: usize) -> Self {
        Self {
            id,
            active_count: 0,
            columns: Vec::new(),
            rows: Vec::new(),
            free_rects: vec![FreeRect {
                x: 0,
                y: 0,
                width: page_size,
                height: page_size,
            }],
            hint: PageAvailabilityHint::new_empty(tier_count, page_size),
        }
    }

    /// 整页清空时的 $O(1)$ 重置：清空双轴条带池并还原为整页单自由矩形。
    fn reset_empty(&mut self, page_size: u32) {
        self.columns.clear();
        self.rows.clear();
        self.free_rects.clear();
        self.free_rects.push(FreeRect {
            x: 0,
            y: 0,
            width: page_size,
            height: page_size,
        });
        self.hint.reset_empty(page_size);
    }

    /// 刷新指定列档位的最大连续空闲高度缓存。
    fn refresh_col_tier_hint(&mut self, tier_idx: usize) {
        let max_span = self
            .columns
            .iter()
            .filter(|c| c.tier_idx == tier_idx)
            .map(|c| c.max_free_span)
            .max()
            .unwrap_or(0);
        if let Some(slot) = self.hint.max_col_span_by_tier.get_mut(tier_idx) {
            *slot = max_span;
        }
    }

    /// 刷新指定行档位的最大连续空闲宽度缓存。
    fn refresh_row_tier_hint(&mut self, tier_idx: usize) {
        let max_span = self
            .rows
            .iter()
            .filter(|r| r.tier_idx == tier_idx)
            .map(|r| r.max_free_span)
            .max()
            .unwrap_or(0);
        if let Some(slot) = self.hint.max_row_span_by_tier.get_mut(tier_idx) {
            *slot = max_span;
        }
    }

    /// 刷新自由矩形池的最大面积与最大宽/高缓存。
    fn refresh_free_rect_hint(&mut self) {
        let mut max_area = 0u64;
        let mut max_w = 0u32;
        let mut max_h = 0u32;
        for rect in &self.free_rects {
            max_area = max_area.max(rect.area());
            max_w = max_w.max(rect.width);
            max_h = max_h.max(rect.height);
        }
        self.hint.max_free_rect_area = max_area;
        self.hint.max_free_rect_w = max_w;
        self.hint.max_free_rect_h = max_h;
    }
}

/// 同页双轴混合多页动态图集分配器（`S5_DualAxis_Shared2048`：精确宽列 + 精确高行 + Guillotine BSSF）。
///
/// 核心策略：
/// 1. **页内双轴精确条带池**：宽度或高度精确命中 `column_widths`（默认 `[64, 128, 256, 512, 1024]`）时，
///    优先在同页已有精确宽列 / 精确高行中执行一维 Best-Fit，或从同页自由矩形切出新列 / 新行；
///    任意列或行清空后即时注销并整条归还同页自由矩形池执行有界共边合并。
/// 2. **同页 Guillotine BSSF**：其余任意 4px 对齐尺寸（及条带路径无法容纳时的回落）走同页
///    Guillotine Best Short Side Fit + Shorter Leftover Axis 分裂，对全高/全宽条带实施防击穿保护。
/// 3. **活跃页索引加速与多页分层调度**：维护按档位可用条带位图与单页最大空闲矩形缓存，
///    严格保持活跃页低页号优先（Page-First）与冷却空页隔离，仅在全部活跃页满载时复用冷却空页或开辟新页。
#[derive(Clone, Debug)]
pub struct HybridMultiPageAtlasAllocator {
    page_size: u32,
    column_widths: Vec<u32>,
    next_page_id: u32,
    pages: Vec<AtlasPage>,
    empty_pages_bitmap: PageBitmap,
    col_tier_ready: Vec<PageBitmap>,
    row_tier_ready: Vec<PageBitmap>,
    free_rect_ready: PageBitmap,
}

impl Default for HybridMultiPageAtlasAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl HybridMultiPageAtlasAllocator {
    /// 使用默认配置（`2048×2048` 页、双轴精确条带档位 `[64, 128, 256, 512, 1024]`）构造分配器。
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(BC7_ATLAS_PAGE_SIZE, DEFAULT_COLUMN_WIDTHS.to_vec())
    }

    /// 使用自定义页尺寸与双轴精确条带档位列表构造分配器。
    ///
    /// 非法档位（零值、未按 4px 对齐或超过页尺寸）会被自动过滤，剩余档位按升序去重。
    #[must_use]
    pub fn with_config(page_size: u32, column_widths: Vec<u32>) -> Self {
        let mut normalized: Vec<u32> = column_widths
            .into_iter()
            .filter(|&w| w > 0 && w % BC7_BLOCK_DIM == 0 && w <= page_size)
            .collect();
        normalized.sort_unstable();
        normalized.dedup();
        let tier_count = normalized.len();
        Self {
            page_size,
            column_widths: normalized,
            next_page_id: 0,
            pages: Vec::new(),
            empty_pages_bitmap: PageBitmap::default(),
            col_tier_ready: vec![PageBitmap::default(); tier_count],
            row_tier_ready: vec![PageBitmap::default(); tier_count],
            free_rect_ready: PageBitmap::default(),
        }
    }

    /// 同步单页在跨页位图索引中的全部就绪位（仅活跃页置位条带与自由矩形索引，空页置位冷却空页索引）。
    fn sync_page_bitmaps(&mut self, page_idx: usize) {
        let Some(page) = self.pages.get(page_idx) else {
            return;
        };
        let is_active = page.active_count > 0;
        self.empty_pages_bitmap.set_bool(page_idx, !is_active);
        self.free_rect_ready
            .set_bool(page_idx, is_active && page.hint.max_free_rect_area > 0);
        for (tier_idx, bitmap) in self.col_tier_ready.iter_mut().enumerate() {
            let ready = is_active
                && page
                    .hint
                    .max_col_span_by_tier
                    .get(tier_idx)
                    .copied()
                    .unwrap_or(0)
                    > 0;
            bitmap.set_bool(page_idx, ready);
        }
        for (tier_idx, bitmap) in self.row_tier_ready.iter_mut().enumerate() {
            let ready = is_active
                && page
                    .hint
                    .max_row_span_by_tier
                    .get(tier_idx)
                    .copied()
                    .unwrap_or(0)
                    > 0;
            bitmap.set_bool(page_idx, ready);
        }
    }

    /// 在移除页导致索引左移后重建全部跨页位图，确保与 `self.pages` 严格一致。
    fn rebuild_page_bitmaps(&mut self) {
        self.empty_pages_bitmap.clear_all();
        self.free_rect_ready.clear_all();
        for bitmap in &mut self.col_tier_ready {
            bitmap.clear_all();
        }
        for bitmap in &mut self.row_tier_ready {
            bitmap.clear_all();
        }
        for page_idx in 0..self.pages.len() {
            self.sync_page_bitmaps(page_idx);
        }
    }

    /// 为指定尺寸分配一块 4px 对齐的图集区域，返回 `(分配结果, 是否新建了逻辑图集页)`。
    ///
    /// 多页调度优先级：
    /// 1. 通过活跃页位图索引按低页号顺序（Page-First）跳过无可能容纳的页，在候选活跃页内尝试双轴混合装箱；
    /// 2. 全部活跃页均无法容纳时，通过冷却空页位图 O(1) 复用首个冷却空页（`created_page = false`）；
    /// 3. 最后开辟新逻辑页并返回 `created_page = true`。
    ///
    /// # Errors
    /// 当尺寸为零、未按 4px 对齐或超出页尺寸时返回 [`CompressedTextureError`]。
    pub fn allocate(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<(AtlasAllocation, bool), CompressedTextureError> {
        if width == 0 || height == 0 {
            return Err(CompressedTextureError::ZeroDimension { width, height });
        }
        if width % BC7_BLOCK_DIM != 0 || height % BC7_BLOCK_DIM != 0 {
            return Err(CompressedTextureError::UnalignedDimension {
                width,
                height,
                block_dim: BC7_BLOCK_DIM,
            });
        }
        if self.page_size == 0 || width > self.page_size || height > self.page_size {
            return Err(CompressedTextureError::InvalidRegion {
                x: 0,
                y: 0,
                width,
                height,
                page_size: self.page_size,
            });
        }

        let col_tier = self.column_widths.binary_search(&width).ok();
        let row_tier = self.column_widths.binary_search(&height).ok();
        let req_area = u64::from(width) * u64::from(height);
        let word_count = self.pages.len().div_ceil(64);

        // 优先级 1：利用按档位条带位图与自由矩形位图，按低页号顺序（Page-First）精准定位候选活跃页。
        for word_idx in 0..word_count {
            let mut candidate_word = self.free_rect_ready.word_at(word_idx);
            if let Some(ct) = col_tier {
                candidate_word |= self.col_tier_ready[ct].word_at(word_idx);
            }
            if let Some(rt) = row_tier {
                candidate_word |= self.row_tier_ready[rt].word_at(word_idx);
            }
            while candidate_word != 0 {
                let bit = candidate_word.trailing_zeros() as usize;
                candidate_word &= candidate_word - 1;
                let page_idx = word_idx * 64 + bit;
                if page_idx >= self.pages.len() {
                    break;
                }
                let hint = &self.pages[page_idx].hint;
                let can_col = col_tier.is_some_and(|t| hint.max_col_span_by_tier[t] >= height);
                let can_row = row_tier.is_some_and(|t| hint.max_row_span_by_tier[t] >= width);
                let can_free = hint.can_fit_free_rect(width, height, req_area);
                if !can_col && !can_row && !can_free {
                    continue;
                }
                if let Some(alloc) = self.try_allocate_in_page_index(
                    page_idx, width, height, col_tier, row_tier, req_area,
                ) {
                    return Ok((alloc, false));
                }
            }
        }

        // 优先级 2：全部活跃页满载时，O(1) 复用首个冷却空页（零物理页创建开销）。
        if let Some(empty_idx) = self.empty_pages_bitmap.first_set()
            && empty_idx < self.pages.len()
            && let Some(alloc) = self
                .try_allocate_in_page_index(empty_idx, width, height, col_tier, row_tier, req_area)
        {
            return Ok((alloc, false));
        }

        // 优先级 3：开辟新逻辑页并完成分配。
        let page_id = AtlasPageId(self.next_page_id);
        self.next_page_id += 1;
        let new_idx = self.pages.len();
        self.pages.push(AtlasPage::new_empty(
            page_id,
            self.page_size,
            self.column_widths.len(),
        ));
        self.sync_page_bitmaps(new_idx);
        if let Some(alloc) =
            self.try_allocate_in_page_index(new_idx, width, height, col_tier, row_tier, req_area)
        {
            return Ok((alloc, true));
        }

        // 理论上空白页必然容纳已校验的 `width <= page_size && height <= page_size`；此处兜底防状态残留。
        self.pages.pop();
        self.rebuild_page_bitmaps();
        Err(CompressedTextureError::InvalidRegion {
            x: 0,
            y: 0,
            width,
            height,
            page_size: self.page_size,
        })
    }

    /// 在指定索引的单页内尝试双轴混合装箱（已有宽列/高行 Best-Fit -> 自由矩形开列/开行 -> Guillotine BSSF）。
    fn try_allocate_in_page_index(
        &mut self,
        page_idx: usize,
        width: u32,
        height: u32,
        col_tier: Option<usize>,
        row_tier: Option<usize>,
        req_area: u64,
    ) -> Option<AtlasAllocation> {
        let page_size = self.page_size;
        let min_tier = self.column_widths.first().copied();
        let page = self.pages.get_mut(page_idx)?;

        // 步骤 1：在同页已有精确宽列与精确高行中执行一维 Best-Fit，择最紧凑者落位。
        let mut best_col: Option<(usize, usize, u32)> = None;
        if let Some(ct) = col_tier
            && page.hint.max_col_span_by_tier[ct] >= height
        {
            for (col_idx, col) in page.columns.iter().enumerate() {
                if col.tier_idx != ct || col.max_free_span < height {
                    continue;
                }
                for (span_idx, span) in col.free_spans.iter().enumerate() {
                    if span.len < height {
                        continue;
                    }
                    let waste = span.len - height;
                    if best_col.is_none_or(|(_, _, best_waste)| waste < best_waste) {
                        best_col = Some((col_idx, span_idx, waste));
                        if waste == 0 {
                            break;
                        }
                    }
                }
                if best_col.is_some_and(|(_, _, w)| w == 0) {
                    break;
                }
            }
        }

        let mut best_row: Option<(usize, usize, u32)> = None;
        if let Some(rt) = row_tier
            && page.hint.max_row_span_by_tier[rt] >= width
        {
            for (row_idx, row) in page.rows.iter().enumerate() {
                if row.tier_idx != rt || row.max_free_span < width {
                    continue;
                }
                for (span_idx, span) in row.free_spans.iter().enumerate() {
                    if span.len < width {
                        continue;
                    }
                    let waste = span.len - width;
                    if best_row.is_none_or(|(_, _, best_waste)| waste < best_waste) {
                        best_row = Some((row_idx, span_idx, waste));
                        if waste == 0 {
                            break;
                        }
                    }
                }
                if best_row.is_some_and(|(_, _, w)| w == 0) {
                    break;
                }
            }
        }

        let prefer_existing_row = match (best_col, best_row) {
            (None, Some(_)) => true,
            (Some((_, _, cw)), Some((_, _, rw))) => rw < cw || (rw == cw && height < width),
            _ => false,
        };

        if prefer_existing_row && let Some((row_idx, span_idx, _)) = best_row {
            let row = &mut page.rows[row_idx];
            let span = row.free_spans[span_idx];
            let alloc_x = span.offset;
            let alloc_y = row.y;
            let rt = row.tier_idx;
            if span.len == width {
                row.free_spans.remove(span_idx);
            } else {
                row.free_spans[span_idx] = Span1D {
                    offset: span.offset + width,
                    len: span.len - width,
                };
            }
            row.recompute_max_free_span();
            page.active_count += 1;
            page.refresh_row_tier_hint(rt);
            let page_id = page.id;
            self.sync_page_bitmaps(page_idx);
            return Some(AtlasAllocation {
                page: page_id,
                x: alloc_x,
                y: alloc_y,
                width,
                height,
                page_size,
                placement: AtlasPlacement::Row { height },
            });
        }

        if let Some((col_idx, span_idx, _)) = best_col {
            let col = &mut page.columns[col_idx];
            let span = col.free_spans[span_idx];
            let alloc_x = col.x;
            let alloc_y = span.offset;
            let ct = col.tier_idx;
            if span.len == height {
                col.free_spans.remove(span_idx);
            } else {
                col.free_spans[span_idx] = Span1D {
                    offset: span.offset + height,
                    len: span.len - height,
                };
            }
            col.recompute_max_free_span();
            page.active_count += 1;
            page.refresh_col_tier_hint(ct);
            let page_id = page.id;
            self.sync_page_bitmaps(page_idx);
            return Some(AtlasAllocation {
                page: page_id,
                x: alloc_x,
                y: alloc_y,
                width,
                height,
                page_size,
                placement: AtlasPlacement::Column { width },
            });
        }

        // 若自由矩形池缓存已排除容纳可能，直接 O(1) 返回。
        if !page.hint.can_fit_free_rect(width, height, req_area) {
            return None;
        }

        // 步骤 2：从同页自由矩形池切出新精确宽列或新精确高行（优先全页边长条带，其次最大长度与最小余量）。
        let min_other = min_tier.unwrap_or(BC7_BLOCK_DIM);
        let mut best_new_col: Option<(usize, bool, u32, u32)> = None;
        if col_tier.is_some() {
            for (rect_idx, rect) in page.free_rects.iter().enumerate() {
                if rect.width < width || rect.height < height {
                    continue;
                }
                let full_height = rect.y == 0 && rect.height == page_size;
                if !full_height && rect.height < height.saturating_add(min_other) {
                    continue;
                }
                let waste_w = rect.width - width;
                let better = best_new_col.is_none_or(|(_, bf, bh, bw)| {
                    (full_height, rect.height, core::cmp::Reverse(waste_w))
                        > (bf, bh, core::cmp::Reverse(bw))
                });
                if better {
                    best_new_col = Some((rect_idx, full_height, rect.height, waste_w));
                }
            }
        }

        let mut best_new_row: Option<(usize, bool, u32, u32)> = None;
        if row_tier.is_some() {
            for (rect_idx, rect) in page.free_rects.iter().enumerate() {
                if rect.height < height || rect.width < width {
                    continue;
                }
                let full_width = rect.x == 0 && rect.width == page_size;
                if !full_width && rect.width < width.saturating_add(min_other) {
                    continue;
                }
                let waste_h = rect.height - height;
                let better = best_new_row.is_none_or(|(_, bf, bw, bh)| {
                    (full_width, rect.width, core::cmp::Reverse(waste_h))
                        > (bf, bw, core::cmp::Reverse(bh))
                });
                if better {
                    best_new_row = Some((rect_idx, full_width, rect.width, waste_h));
                }
            }
        }

        let open_row = match (best_new_col, best_new_row) {
            (None, Some(_)) => true,
            (Some((_, col_full, _, _)), Some((_, row_full, _, _))) => {
                if row_full != col_full {
                    row_full
                } else {
                    height < width
                }
            }
            _ => false,
        };

        if open_row && let (Some(rt), Some((rect_idx, _, _, _))) = (row_tier, best_new_row) {
            let strip = page.free_rects.swap_remove(rect_idx);
            if strip.height > height {
                page.free_rects.push(FreeRect {
                    x: strip.x,
                    y: strip.y + height,
                    width: strip.width,
                    height: strip.height - height,
                });
            }
            let mut free_spans = Vec::new();
            let max_free_span = strip.width - width;
            if max_free_span > 0 {
                free_spans.push(Span1D {
                    offset: strip.x + width,
                    len: max_free_span,
                });
            }
            page.rows.push(AtlasRow {
                x: strip.x,
                y: strip.y,
                width: strip.width,
                height,
                tier_idx: rt,
                free_spans,
                max_free_span,
            });
            page.active_count += 1;
            page.refresh_row_tier_hint(rt);
            page.refresh_free_rect_hint();
            let page_id = page.id;
            self.sync_page_bitmaps(page_idx);
            return Some(AtlasAllocation {
                page: page_id,
                x: strip.x,
                y: strip.y,
                width,
                height,
                page_size,
                placement: AtlasPlacement::Row { height },
            });
        }

        if let (Some(ct), Some((rect_idx, _, _, _))) = (col_tier, best_new_col) {
            let strip = page.free_rects.swap_remove(rect_idx);
            if strip.width > width {
                page.free_rects.push(FreeRect {
                    x: strip.x + width,
                    y: strip.y,
                    width: strip.width - width,
                    height: strip.height,
                });
            }
            let mut free_spans = Vec::new();
            let max_free_span = strip.height - height;
            if max_free_span > 0 {
                free_spans.push(Span1D {
                    offset: strip.y + height,
                    len: max_free_span,
                });
            }
            page.columns.push(AtlasColumn {
                x: strip.x,
                y: strip.y,
                width,
                height: strip.height,
                tier_idx: ct,
                free_spans,
                max_free_span,
            });
            page.active_count += 1;
            page.refresh_col_tier_hint(ct);
            page.refresh_free_rect_hint();
            let page_id = page.id;
            self.sync_page_bitmaps(page_idx);
            return Some(AtlasAllocation {
                page: page_id,
                x: strip.x,
                y: strip.y,
                width,
                height,
                page_size,
                placement: AtlasPlacement::Column { width },
            });
        }

        // 步骤 3：同页 Guillotine BSSF（Best Short Side Fit）+ Shorter Leftover Axis 分裂。
        let mut best_rect: Option<(usize, u32, u32)> = None;
        for (rect_idx, rect) in page.free_rects.iter().enumerate() {
            if rect.width < width || rect.height < height {
                continue;
            }
            let rem_w = rect.width - width;
            let rem_h = rect.height - height;
            let short_side = rem_w.min(rem_h);
            let long_side = rem_w.max(rem_h);
            if best_rect.is_none_or(|(_, best_short, best_long)| {
                (short_side, long_side) < (best_short, best_long)
            }) {
                best_rect = Some((rect_idx, short_side, long_side));
                if short_side == 0 && long_side == 0 {
                    break;
                }
            }
        }
        if let Some((rect_idx, _, _)) = best_rect {
            let (alloc_x, alloc_y) = guillotine_split_sas(
                &mut page.free_rects,
                rect_idx,
                width,
                height,
                page_size,
                min_tier,
            );
            page.active_count += 1;
            page.refresh_free_rect_hint();
            let page_id = page.id;
            self.sync_page_bitmaps(page_idx);
            return Some(AtlasAllocation {
                page: page_id,
                x: alloc_x,
                y: alloc_y,
                width,
                height,
                page_size,
                placement: AtlasPlacement::Guillotine,
            });
        }

        None
    }

    /// 释放一条分配记录并回收空闲空间（条带内即时合并、空列/空行归还、前沿有界共边合并与空页 $O(1)$ 重置）。
    ///
    /// 无论宽列、高行还是 Guillotine 分支均严格校验非零尺寸、4px 对齐、页存在、`active_count > 0`、
    /// 区域边界以及不与同页现有空闲结构重叠；任何非法或重复释放返回 `false` 且零状态污染。
    pub fn free(&mut self, alloc: AtlasAllocation) -> bool {
        if alloc.width == 0 || alloc.height == 0 {
            return false;
        }
        if alloc.x % BC7_BLOCK_DIM != 0
            || alloc.y % BC7_BLOCK_DIM != 0
            || alloc.width % BC7_BLOCK_DIM != 0
            || alloc.height % BC7_BLOCK_DIM != 0
        {
            return false;
        }
        if alloc.page_size != self.page_size {
            return false;
        }
        let Some(alloc_x2) = alloc.x.checked_add(alloc.width) else {
            return false;
        };
        let Some(alloc_y2) = alloc.y.checked_add(alloc.height) else {
            return false;
        };
        if alloc_x2 > self.page_size || alloc_y2 > self.page_size {
            return false;
        }

        let page_size = self.page_size;
        let Some(page_idx) = self.pages.iter().position(|p| p.id == alloc.page) else {
            return false;
        };
        if self.pages[page_idx].active_count == 0 {
            return false;
        }

        let freed_ok = match alloc.placement {
            AtlasPlacement::Column { width: col_width } => {
                if alloc.width != col_width {
                    return false;
                }
                let page = &mut self.pages[page_idx];
                let Some(col_idx) = page.columns.iter().position(|c| {
                    c.x == alloc.x
                        && c.width == col_width
                        && alloc.y >= c.y
                        && alloc_y2 <= c.y + c.height
                }) else {
                    return false;
                };
                let tier_idx = page.columns[col_idx].tier_idx;
                if !free_span_1d(&mut page.columns[col_idx].free_spans, alloc.y, alloc.height) {
                    return false;
                }
                page.columns[col_idx].recompute_max_free_span();

                page.active_count -= 1;
                if page.active_count == 0 {
                    page.reset_empty(page_size);
                } else {
                    if page.columns[col_idx].is_empty() {
                        let reclaimed = page.columns.swap_remove(col_idx);
                        coalesce_free_rect_frontier(&mut page.free_rects, reclaimed.as_rect());
                        page.refresh_free_rect_hint();
                    }
                    page.refresh_col_tier_hint(tier_idx);
                }
                true
            }
            AtlasPlacement::Row { height: row_height } => {
                if alloc.height != row_height {
                    return false;
                }
                let page = &mut self.pages[page_idx];
                let Some(row_idx) = page.rows.iter().position(|r| {
                    r.y == alloc.y
                        && r.height == row_height
                        && alloc.x >= r.x
                        && alloc_x2 <= r.x + r.width
                }) else {
                    return false;
                };
                let tier_idx = page.rows[row_idx].tier_idx;
                if !free_span_1d(&mut page.rows[row_idx].free_spans, alloc.x, alloc.width) {
                    return false;
                }
                page.rows[row_idx].recompute_max_free_span();

                page.active_count -= 1;
                if page.active_count == 0 {
                    page.reset_empty(page_size);
                } else {
                    if page.rows[row_idx].is_empty() {
                        let reclaimed = page.rows.swap_remove(row_idx);
                        coalesce_free_rect_frontier(&mut page.free_rects, reclaimed.as_rect());
                        page.refresh_free_rect_hint();
                    }
                    page.refresh_row_tier_hint(tier_idx);
                }
                true
            }
            AtlasPlacement::Guillotine => {
                let freed = FreeRect {
                    x: alloc.x,
                    y: alloc.y,
                    width: alloc.width,
                    height: alloc.height,
                };
                let page = &mut self.pages[page_idx];
                // 严苛校验：归还矩形不得与同页任何已有自由矩形、精确宽列或精确高行重叠（防止双释或篡改）。
                if page.free_rects.iter().any(|r| r.overlaps(freed))
                    || page.columns.iter().any(|c| c.as_rect().overlaps(freed))
                    || page.rows.iter().any(|r| r.as_rect().overlaps(freed))
                {
                    return false;
                }

                page.active_count -= 1;
                if page.active_count == 0 {
                    page.reset_empty(page_size);
                } else {
                    coalesce_free_rect_frontier(&mut page.free_rects, freed);
                    page.refresh_free_rect_hint();
                }
                true
            }
        };

        if freed_ok {
            self.sync_page_bitmaps(page_idx);
        }
        freed_ok
    }

    /// 返回当前存活的逻辑图集页总数。
    #[must_use]
    pub fn active_page_count(&self) -> usize {
        self.pages.len()
    }

    /// 返回当前所有存活逻辑页的标识列表。
    #[must_use]
    pub fn page_ids(&self) -> Vec<AtlasPageId> {
        self.pages.iter().map(|p| p.id).collect()
    }

    /// 返回指定页内的活跃分配条目数（页不存在时返回 0）。
    #[must_use]
    pub fn page_active_count(&self, page: AtlasPageId) -> usize {
        self.pages
            .iter()
            .find(|p| p.id == page)
            .map_or(0, |p| p.active_count)
    }

    /// 判断指定页是否存在且已无任何活跃条目。
    #[must_use]
    pub fn is_page_empty(&self, page: AtlasPageId) -> bool {
        self.pages
            .iter()
            .find(|p| p.id == page)
            .is_some_and(|p| p.active_count == 0)
    }

    /// 返回当前所有已变空（活跃条目数为 0）的图集页标识列表。
    #[must_use]
    pub fn empty_pages(&self) -> Vec<AtlasPageId> {
        self.pages
            .iter()
            .filter(|p| p.active_count == 0)
            .map(|p| p.id)
            .collect()
    }

    /// 仅当指定页存在且为空时将其移除并返回 `true`。
    pub fn remove_empty_page(&mut self, page: AtlasPageId) -> bool {
        if let Some(pos) = self
            .pages
            .iter()
            .position(|p| p.id == page && p.active_count == 0)
        {
            self.pages.remove(pos);
            self.rebuild_page_bitmaps();
            true
        } else {
            false
        }
    }

    /// 无条件移除指定逻辑页（例如设备丢失重建时清理）并返回是否找到。
    pub fn remove_page(&mut self, page: AtlasPageId) -> bool {
        if let Some(pos) = self.pages.iter().position(|p| p.id == page) {
            self.pages.remove(pos);
            self.rebuild_page_bitmaps();
            true
        } else {
            false
        }
    }

    /// 清空全部逻辑页（保留递增页 ID 计数器以避免与旧句柄混淆）。
    pub fn clear(&mut self) {
        self.pages.clear();
        self.rebuild_page_bitmaps();
    }

    /// 返回指定页内所有双轴条带空闲区间与自由矩形的总计数；若页不存在则返回 `None`。
    #[must_use]
    pub fn page_free_span_count(&self, page: AtlasPageId) -> Option<usize> {
        self.pages.iter().find(|p| p.id == page).map(|p| {
            let col_spans: usize = p.columns.iter().map(|c| c.free_spans.len()).sum();
            let row_spans: usize = p.rows.iter().map(|r| r.free_spans.len()).sum();
            col_spans + row_spans + p.free_rects.len()
        })
    }
}

/// 单帧压缩纹理上传节拍预算（条数与字节数双重封顶）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UploadPacingBudget {
    /// 单帧允许出队的最大纹理条数。
    pub max_uploads: usize,
    /// 单帧允许出队的最大压缩字节总数。
    pub max_bytes: usize,
}

impl Default for UploadPacingBudget {
    fn default() -> Self {
        Self {
            max_uploads: DEFAULT_MAX_UPLOADS_PER_FRAME,
            max_bytes: DEFAULT_MAX_BYTES_PER_FRAME,
        }
    }
}

impl UploadPacingBudget {
    /// 构造自定义双维度帧级上传配额。
    #[must_use]
    pub const fn new(max_uploads: usize, max_bytes: usize) -> Self {
        Self {
            max_uploads,
            max_bytes,
        }
    }

    /// 构造不设限制的上传预算（用于批量预热或无节拍测试场景）。
    #[must_use]
    pub const fn unlimited() -> Self {
        Self {
            max_uploads: usize::MAX,
            max_bytes: usize::MAX,
        }
    }
}

/// 队列中等待上传的单条压缩纹理任务。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCompressedUpload {
    /// 资产唯一标识。
    pub id: AssetId,
    /// 已校验的压缩纹理载荷。
    pub payload: CompressedTexturePayload,
    /// 单调递增版本号，用于区分同 `AssetId` 的覆写提交。
    pub generation: u64,
}

/// 单帧按节拍排空后产出的压缩纹理上传批次。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompressedAtlasUploadBatch {
    /// 本帧准许上传的条目列表（严格 FIFO 顺序）。
    pub items: Vec<PendingCompressedUpload>,
    /// 本批次条目占用的压缩字节总数。
    pub total_bytes: usize,
}

#[derive(Clone, Debug)]
struct QueuedCompressedUpload {
    upload: PendingCompressedUpload,
    order_seq: u64,
}

/// 有界、可取消、支持按 `AssetId` 去重覆写的帧级压缩纹理待传队列。
#[derive(Clone, Debug)]
pub struct CompressedUploadQueue {
    capacity: usize,
    next_generation: u64,
    next_order_seq: u64,
    order: VecDeque<(AssetId, u64)>,
    entries: HashMap<AssetId, QueuedCompressedUpload>,
}

impl Default for CompressedUploadQueue {
    fn default() -> Self {
        Self::new(DEFAULT_UPLOAD_QUEUE_CAPACITY)
    }
}

impl CompressedUploadQueue {
    /// 构造指定容量上限的待传队列。
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            next_generation: 0,
            next_order_seq: 0,
            order: VecDeque::new(),
            entries: HashMap::new(),
        }
    }

    /// 将压缩纹理载荷入队；若同 `AssetId` 已在队列中则就地覆写载荷并递增版本号。
    ///
    /// # Errors
    /// 当该 `AssetId` 尚未在队列中且队列已达容量上限时，返回 [`AssetError::QueueFull`]。
    pub fn enqueue(
        &mut self,
        id: AssetId,
        payload: CompressedTexturePayload,
    ) -> Result<u64, AssetError> {
        if let Some(existing) = self.entries.get_mut(&id) {
            self.next_generation = self.next_generation.wrapping_add(1);
            existing.upload.payload = payload;
            existing.upload.generation = self.next_generation;
            return Ok(self.next_generation);
        }

        if self.entries.len() >= self.capacity {
            return Err(AssetError::QueueFull);
        }

        self.next_generation = self.next_generation.wrapping_add(1);
        let generation = self.next_generation;
        self.next_order_seq = self.next_order_seq.wrapping_add(1);
        let order_seq = self.next_order_seq;
        self.order.push_back((id, order_seq));
        self.entries.insert(
            id,
            QueuedCompressedUpload {
                upload: PendingCompressedUpload {
                    id,
                    payload,
                    generation,
                },
                order_seq,
            },
        );
        Ok(generation)
    }

    /// 立即取消指定 `AssetId` 的待传任务（例如条目离屏时跳过上传）。
    ///
    /// 采用 O(1) 延迟墓碑清理：仅移除哈希表条目，并在墓碑比例超阈值时按需压缩 `order` 队列，
    /// 避免高频滚动取消时触发 O(N) 线性扫描。
    pub fn cancel(&mut self, id: AssetId) -> bool {
        if self.entries.remove(&id).is_some() {
            if self.entries.is_empty() {
                self.order.clear();
            } else if self.order.len() > self.entries.len().saturating_mul(2).max(64) {
                self.compact_order();
            }
            true
        } else {
            false
        }
    }

    fn compact_order(&mut self) {
        let entries = &self.entries;
        self.order
            .retain(|&(id, seq)| entries.get(&id).is_some_and(|e| e.order_seq == seq));
    }

    /// 检查指定 `AssetId` 是否正在等待上传。
    #[must_use]
    pub fn contains(&self, id: AssetId) -> bool {
        self.entries.contains_key(&id)
    }

    /// 返回当前队列中待上传条目数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 判断待传队列是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 清空全部待传条目。
    pub fn clear(&mut self) {
        self.order.clear();
        self.entries.clear();
    }

    /// 按 `budget` 的条数与字节数双重封顶从队首 FIFO 排空一个上传批次。
    ///
    /// 超出本帧配额的条目安全留在队列中，顺延至后续帧继续排空；当队首单条资产字节数
    /// 本身大于 `budget.max_bytes` 且本批尚为空时，保底放行该队首条目并结束本批，避免
    /// 单张超大纹理永久阻塞队列。
    pub fn drain_batch(&mut self, budget: UploadPacingBudget) -> CompressedAtlasUploadBatch {
        let mut total_bytes = 0usize;

        if budget.max_uploads == 0 || budget.max_bytes == 0 || self.entries.is_empty() {
            return CompressedAtlasUploadBatch {
                items: Vec::new(),
                total_bytes,
            };
        }

        let mut items = Vec::with_capacity(budget.max_uploads.min(self.entries.len()));

        while items.len() < budget.max_uploads {
            let Some(&(front_id, front_seq)) = self.order.front() else {
                break;
            };
            let Some(entry) = self.entries.get(&front_id) else {
                self.order.pop_front();
                continue;
            };
            if entry.order_seq != front_seq {
                self.order.pop_front();
                continue;
            }
            let entry_bytes = entry.upload.payload.bytes().len();
            let exceeds_budget = total_bytes.saturating_add(entry_bytes) > budget.max_bytes;
            if exceeds_budget && !items.is_empty() {
                break;
            }
            self.order.pop_front();
            if let Some(removed) = self.entries.remove(&front_id) {
                total_bytes = total_bytes.saturating_add(entry_bytes);
                items.push(removed.upload);
            }
            if exceeds_budget {
                break;
            }
        }

        CompressedAtlasUploadBatch { items, total_bytes }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造指定尺寸的纯色 BC7 Mode 6 测试载荷。
    fn make_solid_bc7_payload(
        width: u32,
        height: u32,
        r: u8,
        g: u8,
        b: u8,
        a: u8,
    ) -> CompressedTexturePayload {
        let block = bc7_solid_mode6_block(r, g, b, a);
        let block_count = ((width / BC7_BLOCK_DIM) * (height / BC7_BLOCK_DIM)) as usize;
        let mut bytes = Vec::with_capacity(block_count * BC7_BLOCK_BYTES);
        for _ in 0..block_count {
            bytes.extend_from_slice(&block);
        }
        CompressedTexturePayload::bc7_unorm(width, height, bytes).unwrap()
    }

    #[test]
    fn payload_rejects_zero_unaligned_and_mismatched_byte_lengths() {
        assert_eq!(
            CompressedTexturePayload::bc7_unorm(0, 4, Vec::new()),
            Err(CompressedTextureError::ZeroDimension {
                width: 0,
                height: 4,
            })
        );
        assert_eq!(
            CompressedTexturePayload::bc7_unorm(4, 0, Vec::new()),
            Err(CompressedTextureError::ZeroDimension {
                width: 4,
                height: 0,
            })
        );
        assert_eq!(
            CompressedTexturePayload::bc7_unorm(6, 4, vec![0; 32]),
            Err(CompressedTextureError::UnalignedDimension {
                width: 6,
                height: 4,
                block_dim: 4,
            })
        );
        assert_eq!(
            CompressedTexturePayload::bc7_unorm(4, 5, vec![0; 32]),
            Err(CompressedTextureError::UnalignedDimension {
                width: 4,
                height: 5,
                block_dim: 4,
            })
        );
        assert_eq!(
            CompressedTexturePayload::bc7_unorm(8, 8, vec![0; 60]),
            Err(CompressedTextureError::ByteLengthMismatch {
                expected: 64,
                actual: 60,
                width: 8,
                height: 8,
            })
        );

        let valid = make_solid_bc7_payload(128, 64, 10, 20, 30, 255);
        assert_eq!(valid.format(), CompressedPixelFormat::Bc7Unorm);
        assert_eq!(valid.width(), 128);
        assert_eq!(valid.height(), 64);
        assert_eq!(valid.vram_bytes(), 128 * 64);
        assert_eq!(
            CompressedPixelFormat::Bc7Unorm.expected_byte_len(2048, 2048),
            Some(BC7_ATLAS_PAGE_BYTES as usize)
        );
        assert_eq!(
            CompressedPixelFormat::Bc7Unorm.expected_byte_len(0, 4),
            None
        );
        assert_eq!(
            CompressedPixelFormat::Bc7Unorm.expected_byte_len(5, 4),
            None
        );
    }

    #[test]
    fn bc7_mode6_transparent_black_and_fallback_decode_roundtrip() {
        assert_eq!(
            bc7_solid_mode6_block(0, 0, 0, 0),
            BC7_MODE6_TRANSPARENT_BLACK_BLOCK
        );

        // 验证纯透明黑块与纯白块无损往返。
        let black_payload = make_solid_bc7_payload(4, 4, 0, 0, 0, 0);
        let black_rgba = decode_bc7_to_rgba8_fallback(&black_payload);
        assert_eq!(black_rgba.len(), 4 * 4 * 4);
        assert!(black_rgba.chunks_exact(4).all(|px| px == [0, 0, 0, 0]));

        let white_payload = make_solid_bc7_payload(4, 4, 255, 255, 255, 255);
        let white_rgba = decode_bc7_to_rgba8_fallback(&white_payload);
        assert!(
            white_rgba
                .chunks_exact(4)
                .all(|px| px == [255, 255, 255, 255])
        );

        // 验证任意颜色 Mode 6 纯色块误差不超过 1 LSB（共享 p-bit 的理论极限）。
        let target = [200u8, 121, 64, 255];
        let color_payload =
            make_solid_bc7_payload(8, 4, target[0], target[1], target[2], target[3]);
        let decoded = decode_bc7_to_rgba8_fallback(&color_payload);
        assert_eq!(decoded.len(), 8 * 4 * 4);
        for px in decoded.chunks_exact(4) {
            for ch in 0..4 {
                let diff = px[ch].abs_diff(target[ch]);
                assert!(diff <= 1, "channel {ch} diff {diff} exceeded 1 LSB");
            }
        }

        // 验证其他模式（如 Mode 0）与保留无效块（全 0）均安全解出确定性像素且不崩溃。
        let mode0_payload = CompressedTexturePayload::bc7_unorm(
            4,
            4,
            vec![0x01, 0x22, 0x44, 0x66, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        )
        .unwrap();
        let mode0_rgba = decode_bc7_to_rgba8_fallback(&mode0_payload);
        assert_eq!(mode0_rgba.len(), 64);
        assert!(mode0_rgba.chunks_exact(4).all(|px| px[3] == 0xFF));

        let reserved_payload = CompressedTexturePayload::bc7_unorm(4, 4, vec![0u8; 16]).unwrap();
        let reserved_rgba = decode_bc7_to_rgba8_fallback(&reserved_payload);
        assert!(reserved_rgba.chunks_exact(4).all(|px| px == [0, 0, 0, 0]));
    }

    #[test]
    fn route_compressed_texture_splits_atlas_and_external_at_threshold() {
        assert_eq!(
            route_compressed_texture(512, 512, DEFAULT_COMPRESSED_ATLAS_THRESHOLD),
            CompressedTextureRoute::AtlasPage
        );
        assert_eq!(
            route_compressed_texture(256, 512, DEFAULT_COMPRESSED_ATLAS_THRESHOLD),
            CompressedTextureRoute::AtlasPage
        );
        assert_eq!(
            route_compressed_texture(516, 256, DEFAULT_COMPRESSED_ATLAS_THRESHOLD),
            CompressedTextureRoute::ExternalStandalone
        );
        assert_eq!(
            route_compressed_texture(256, 516, DEFAULT_COMPRESSED_ATLAS_THRESHOLD),
            CompressedTextureRoute::ExternalStandalone
        );
        assert_eq!(
            route_compressed_texture(1024, 1024, DEFAULT_COMPRESSED_ATLAS_THRESHOLD),
            CompressedTextureRoute::ExternalStandalone
        );
    }

    /// 轻量确定性伪随机数生成器（SplitMix64），确保压测在各平台 100% 可复现。
    struct DeterministicRng {
        state: u64,
    }

    impl DeterministicRng {
        const fn new(seed: u64) -> Self {
            Self { state: seed }
        }

        fn next_u64(&mut self) -> u64 {
            self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn next_f64(&mut self) -> f64 {
            ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
        }

        fn range_u32(&mut self, lo: u32, hi_inclusive: u32) -> u32 {
            let span = u64::from(hi_inclusive - lo) + 1;
            lo + (self.next_u64() % span) as u32
        }
    }

    fn align4(v: u32) -> u32 {
        v.div_ceil(BC7_BLOCK_DIM).max(1) * BC7_BLOCK_DIM
    }

    /// 校验全部活跃分配严格满足 4×4 块对齐、边界守恒与同页两两零重叠不变量。
    fn assert_invariants(allocs: &[AtlasAllocation], page_size: u32) {
        for (i, a) in allocs.iter().enumerate() {
            assert_eq!(a.x % BC7_BLOCK_DIM, 0, "unaligned x: {a:?}");
            assert_eq!(a.y % BC7_BLOCK_DIM, 0, "unaligned y: {a:?}");
            assert_eq!(a.width % BC7_BLOCK_DIM, 0, "unaligned width: {a:?}");
            assert_eq!(a.height % BC7_BLOCK_DIM, 0, "unaligned height: {a:?}");
            assert!(a.width > 0 && a.height > 0, "zero dim: {a:?}");
            assert_eq!(a.page_size, page_size);
            assert!(a.x + a.width <= page_size, "x out of bounds: {a:?}");
            assert!(a.y + a.height <= page_size, "y out of bounds: {a:?}");

            for b in &allocs[i + 1..] {
                if a.page != b.page {
                    continue;
                }
                let overlaps = a.x < b.x + b.width
                    && b.x < a.x + a.width
                    && a.y < b.y + b.height
                    && b.y < a.y + a.height;
                assert!(!overlaps, "overlap on {:?}: {a:?} vs {b:?}", a.page);
            }
        }
    }

    /// 按真实常见照片/媒体长宽比分布采样长宽比（>= 1.0）。
    fn sample_aspect(rng: &mut DeterministicRng) -> f64 {
        const CHOICES: [(f64, f64); 8] = [
            (16.0 / 9.0, 0.25),
            (3.0 / 2.0, 0.25),
            (4.0 / 3.0, 0.15),
            (1.0, 0.10),
            (16.0 / 9.0, 0.10),
            (3.0 / 2.0, 0.08),
            (21.0 / 9.0, 0.04),
            (3.0, 0.03),
        ];
        let r = rng.next_f64();
        let mut acc = 0.0;
        for (ar, prob) in CHOICES {
            acc += prob;
            if r <= acc {
                let jitter = if (ar - 1.0).abs() < f64::EPSILON {
                    1.0
                } else {
                    0.98 + rng.next_f64() * 0.04
                };
                return (ar * jitter).max(1.0);
            }
        }
        1.5
    }

    /// 生成规整宽（512/256）高密度网格负载序列。
    fn gen_regular_width_items(
        count: usize,
        rng: &mut DeterministicRng,
        p512: f64,
    ) -> Vec<(u32, u32)> {
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            let long_edge: u32 = if rng.next_f64() < p512 { 512 } else { 256 };
            let ar = sample_aspect(rng);
            let h = align4((f64::from(long_edge) / ar).round().max(4.0) as u32).min(long_edge);
            items.push((long_edge, h));
        }
        items
    }

    /// 生成通用任意 4px 对齐尺寸负载序列（[32..512]，未预旋转）。
    fn gen_generic_items(count: usize, rng: &mut DeterministicRng) -> Vec<(u32, u32)> {
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            let kind = rng.next_f64();
            let (w, h) = if kind < 0.50 {
                (
                    align4(rng.range_u32(32, 512)),
                    align4(rng.range_u32(32, 512)),
                )
            } else if kind < 0.75 {
                let long_e = align4(rng.range_u32(128, 512));
                let ar = sample_aspect(rng);
                let short_e = align4((f64::from(long_e) / ar).round().max(32.0) as u32).min(long_e);
                if rng.next_f64() < 0.5 {
                    (short_e, long_e)
                } else {
                    (long_e, short_e)
                }
            } else if rng.next_f64() < 0.5 {
                (
                    align4(rng.range_u32(256, 512)),
                    align4(rng.range_u32(32, 96)),
                )
            } else {
                (
                    align4(rng.range_u32(32, 96)),
                    align4(rng.range_u32(256, 512)),
                )
            };
            items.push((w, h));
        }
        items
    }

    #[test]
    fn allocator_packs_arbitrary_aspects_expands_pages_and_coalesces_free_spans() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();

        // 验证非法尺寸被严格拒绝。
        assert_eq!(
            alloc.allocate(0, 64),
            Err(CompressedTextureError::ZeroDimension {
                width: 0,
                height: 64,
            })
        );
        assert_eq!(
            alloc.allocate(66, 64),
            Err(CompressedTextureError::UnalignedDimension {
                width: 66,
                height: 64,
                block_dim: BC7_BLOCK_DIM,
            })
        );
        assert_eq!(
            alloc.allocate(2052, 64),
            Err(CompressedTextureError::InvalidRegion {
                x: 0,
                y: 0,
                width: 2052,
                height: 64,
                page_size: BC7_ATLAS_PAGE_SIZE,
            })
        );

        // 验证精确宽列与任意非标长宽比（极宽、极窄）可同页共存并输出合法 UV。
        let (wide, created0) = alloc.allocate(512, 32).unwrap();
        assert!(created0);
        assert_eq!(wide.uv_bounds(), [0.0, 0.0, 0.25, 32.0 / 2048.0]);

        let (tall, created1) = alloc.allocate(20, 300).unwrap();
        assert!(!created1);
        assert_eq!(tall.page, wide.page);
        assert_invariants(&[wide, tall], BC7_ATLAS_PAGE_SIZE);

        // 释放两条记录，验证重复释放被拒、页变空后立即 O(1) 重置为单自由矩形。
        assert!(alloc.free(wide));
        assert!(!alloc.free(wide));
        assert!(alloc.free(tall));
        assert!(!alloc.free(tall));
        assert!(alloc.is_page_empty(wide.page));
        assert_eq!(alloc.empty_pages(), vec![wide.page]);
        assert_eq!(alloc.page_free_span_count(wide.page), Some(1));
        assert!(alloc.remove_empty_page(wide.page));
        assert_eq!(alloc.active_page_count(), 0);

        // 高密度跨页扩展：2048×2048 单页最多容纳 4×4 = 16 个 512×512 条目，第 17 个必须开辟新页。
        let mut page0_items = Vec::new();
        for i in 0..16 {
            let (entry, created) = alloc.allocate(512, 512).unwrap();
            assert_eq!(created, i == 0);
            page0_items.push(entry);
        }
        assert_invariants(&page0_items, BC7_ATLAS_PAGE_SIZE);
        assert_eq!(alloc.active_page_count(), 1);
        let page0 = page0_items[0].page;
        assert_eq!(alloc.page_active_count(page0), 16);

        let (entry17, created_page1) = alloc.allocate(512, 512).unwrap();
        assert!(created_page1);
        assert_ne!(entry17.page, page0);
        assert_eq!(alloc.active_page_count(), 2);

        // 释放第 1 页所有条目后回收该空页，不影响第 2 页。
        for item in page0_items {
            assert!(alloc.free(item));
        }
        assert!(alloc.is_page_empty(page0));
        assert!(!alloc.is_page_empty(entry17.page));
        assert!(alloc.remove_empty_page(page0));
        assert!(!alloc.remove_empty_page(entry17.page));
        assert_eq!(alloc.page_ids(), vec![entry17.page]);
    }

    #[test]
    fn allocator_repeated_alloc_free_cycles_produce_zero_fragmentation_or_extra_pages() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();
        let (seed, created) = alloc.allocate(256, 128).unwrap();
        assert!(created);
        let page = seed.page;
        assert!(alloc.free(seed));
        assert_eq!(alloc.page_free_span_count(page), Some(1));

        // 连续 2000 轮精确列与非标宽度混装及乱序释放，绝不新建第二页且释放后重置为 1。
        for _ in 0..2000 {
            let (a, c1) = alloc.allocate(128, 100).unwrap();
            let (b, c2) = alloc.allocate(256, 128).unwrap();
            let (c, c3) = alloc.allocate(384, 96).unwrap();
            let (d, c4) = alloc.allocate(512, 120).unwrap();
            assert!(!c1 && !c2 && !c3 && !c4);
            assert_invariants(&[a, b, c, d], BC7_ATLAS_PAGE_SIZE);

            assert!(alloc.free(b));
            assert!(alloc.free(d));
            assert!(alloc.free(a));
            assert!(alloc.free(c));
        }

        assert_eq!(alloc.active_page_count(), 1);
        assert_eq!(alloc.page_active_count(page), 0);
        assert_eq!(alloc.page_free_span_count(page), Some(1));
    }

    #[test]
    fn allocator_rejects_double_free_and_invalid_regions_without_state_corruption() {
        let mut alloc = HybridMultiPageAtlasAllocator::with_config(
            BC7_ATLAS_PAGE_SIZE,
            vec![0, 62, 64, 128, 128, 256, 512, 4096],
        );

        // 同时构造精确宽列分配与 Guillotine 自由矩形分配。
        let (col_a, _) = alloc.allocate(256, 200).unwrap();
        let (col_b, _) = alloc.allocate(256, 200).unwrap();
        let (guil_a, _) = alloc.allocate(180, 140).unwrap();
        let (guil_b, _) = alloc.allocate(180, 140).unwrap();
        let page = col_a.page;
        assert_eq!(alloc.page_active_count(page), 4);

        // 1. 合法释放列条目与 Guillotine 条目后，重复释放必须返回 false 且不扣减 active_count。
        assert!(alloc.free(col_a));
        assert!(!alloc.free(col_a));
        assert_eq!(alloc.page_active_count(page), 3);

        assert!(alloc.free(guil_a));
        assert!(!alloc.free(guil_a));
        assert_eq!(alloc.page_active_count(page), 2);

        // 2. 篡改坐标/对齐/越界/页尺寸/宽度的非法释放均须返回 false 且零状态污染。
        let mut bad_zero = col_b;
        bad_zero.width = 0;
        assert!(!alloc.free(bad_zero));

        let mut bad_unaligned = col_b;
        bad_unaligned.y += 2;
        assert!(!alloc.free(bad_unaligned));

        let mut bad_oob = guil_b;
        bad_oob.x = BC7_ATLAS_PAGE_SIZE - 4;
        assert!(!alloc.free(bad_oob));

        let mut bad_page_size = guil_b;
        bad_page_size.page_size = 1024;
        assert!(!alloc.free(bad_page_size));

        let mut bad_page = guil_b;
        bad_page.page = AtlasPageId(999);
        assert!(!alloc.free(bad_page));

        let mut bad_col_width = col_b;
        bad_col_width.width = 128;
        assert!(!alloc.free(bad_col_width));

        // 构造一个与现有列重叠的 Guillotine 伪造句柄，必须被拦截。
        let mut guil_overlap_col = guil_b;
        guil_overlap_col.x = col_b.x;
        guil_overlap_col.y = 1000;
        assert!(!alloc.free(guil_overlap_col));

        // 确认上述非法操作均未污染剩余 2 个活跃条目，后续合法释放可干净归零。
        assert_eq!(alloc.page_active_count(page), 2);
        assert!(alloc.free(col_b));
        assert!(alloc.free(guil_b));
        assert_eq!(alloc.page_active_count(page), 0);
        assert!(alloc.is_page_empty(page));
        assert_eq!(alloc.page_free_span_count(page), Some(1));
    }

    #[test]
    fn allocator_reclaims_empty_columns_into_coalesced_free_rects_and_resets_empty_pages() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();

        // 开辟 1 条 512 列（保留存活以防触发整页重置）+ 6 条 256 列（共占 512 + 1536 = 2048 全页宽）。
        let (keep_col, _) = alloc.allocate(512, 2048).unwrap();
        let mut cols_256 = Vec::new();
        for _ in 0..6 {
            let (item, created) = alloc.allocate(256, 2048).unwrap();
            assert!(!created);
            cols_256.push(item);
        }
        assert_eq!(alloc.active_page_count(), 1);
        assert_invariants(
            &[keep_col]
                .into_iter()
                .chain(cols_256.iter().copied())
                .collect::<Vec<_>>(),
            BC7_ATLAS_PAGE_SIZE,
        );

        // 释放相邻两条 256 列（第 0、1 条），触发空列注销并共边合并为 512×2048 全高自由条带。
        assert!(alloc.free(cols_256[0]));
        assert!(alloc.free(cols_256[1]));

        // 现在申请 512×2048 必须直接复用到同页合并后的 512 全高条带，不得新建第二页。
        let (reclaimed_512, created_new) = alloc.allocate(512, 2048).unwrap();
        assert!(
            !created_new,
            "coalesced empty columns must fit a 512 column on the same page"
        );
        assert_eq!(reclaimed_512.page, keep_col.page);

        // 释放全部条目后验证 O(1) 整页重置为 1 个自由矩形。
        assert!(alloc.free(keep_col));
        assert!(alloc.free(reclaimed_512));
        for item in &cols_256[2..] {
            assert!(alloc.free(*item));
        }
        assert!(alloc.is_page_empty(keep_col.page));
        assert_eq!(alloc.page_free_span_count(keep_col.page), Some(1));
    }

    #[test]
    fn allocator_protects_full_height_strip_from_nonstandard_small_allocations() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();

        // 在空白页上先分配非标小图 100×100（rem_w == rem_h == 1948）。
        // 全高条带垂直切保护应强制垂直切割，保留右侧 (100, 0, 1948, 2048) 供后续开列。
        let (small, created0) = alloc.allocate(100, 100).unwrap();
        assert!(created0);
        assert_eq!((small.x, small.y), (0, 0));

        // 随后分配两条 512 宽条目，必须在同页右侧切出 512 精确宽列并垂直紧密堆叠。
        let (c1, created1) = alloc.allocate(512, 344).unwrap();
        let (c2, created2) = alloc.allocate(512, 400).unwrap();
        assert!(!created1 && !created2);
        assert_eq!(c1.page, small.page);
        assert_eq!(c2.page, small.page);
        assert_eq!(c1.x, 100);
        assert_eq!(c1.y, 0);
        assert_eq!(c2.x, 100);
        assert_eq!(c2.y, 344);
        assert_invariants(&[small, c1, c2], BC7_ATLAS_PAGE_SIZE);
    }

    #[test]
    fn allocator_isolates_cooling_empty_pages_and_reuses_only_when_active_pages_full() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();

        // 填满 Page 0（16 张 512×512），并在 Page 1 放 1 张 512×512。
        let mut page0_items = Vec::new();
        for _ in 0..16 {
            let (item, _) = alloc.allocate(512, 512).unwrap();
            page0_items.push(item);
        }
        let page0 = page0_items[0].page;
        let (p1_seed, created_p1) = alloc.allocate(512, 512).unwrap();
        assert!(created_p1);
        let page1 = p1_seed.page;
        assert_eq!(alloc.active_page_count(), 2);

        // 清空 Page 0 但不移除（模拟 60 帧冷页保留窗口）。
        for item in page0_items {
            assert!(alloc.free(item));
        }
        assert!(alloc.is_page_empty(page0));
        assert_eq!(alloc.page_active_count(page1), 1);

        // 零星新分配在活跃页 Page 1 可容纳时，绝不得误唤醒冷却空页 Page 0。
        let mut page1_items = vec![p1_seed];
        for _ in 0..15 {
            let (item, created) = alloc.allocate(512, 512).unwrap();
            assert!(!created);
            assert_eq!(
                item.page, page1,
                "active page must be filled before waking cooling empty page"
            );
            page1_items.push(item);
        }
        assert!(alloc.is_page_empty(page0));
        assert_eq!(alloc.page_active_count(page1), 16);

        // 此时全部活跃页已满，再分配 512×512 必须零开销复用冷却空页 Page 0（created_page = false）。
        let (reused, created_extra) = alloc.allocate(512, 512).unwrap();
        assert!(
            !created_extra,
            "must reuse cooling empty page instead of creating page 2"
        );
        assert_eq!(reused.page, page0);
        assert_eq!(alloc.active_page_count(), 2);
        assert!(!alloc.is_page_empty(page0));
        assert_invariants(
            &page1_items
                .into_iter()
                .chain(core::iter::once(reused))
                .collect::<Vec<_>>(),
            BC7_ATLAS_PAGE_SIZE,
        );
    }

    #[test]
    fn allocator_bounded_coalescing_handles_extreme_fragmentation() {
        // 禁用列池，强制 256 个小矩形全部进入 Guillotine 自由矩形池制造高碎片释放场景。
        let mut alloc = HybridMultiPageAtlasAllocator::with_config(BC7_ATLAS_PAGE_SIZE, Vec::new());
        let mut items = Vec::with_capacity(256);
        for _ in 0..256 {
            let (entry, _) = alloc.allocate(64, 64).unwrap();
            items.push(entry);
        }
        let page = items[0].page;
        assert_eq!(alloc.active_page_count(), 1);
        assert_invariants(&items, BC7_ATLAS_PAGE_SIZE);

        // 先交替释放偶数项，制造高度棋盘碎片；再逐一释放奇数项触发级联前沿合并。
        for item in items.iter().step_by(2) {
            assert!(alloc.free(*item));
        }
        let remaining: Vec<AtlasAllocation> = items.iter().skip(1).step_by(2).copied().collect();
        assert_invariants(&remaining, BC7_ATLAS_PAGE_SIZE);

        for item in remaining {
            assert!(alloc.free(item));
        }
        assert!(alloc.is_page_empty(page));
        assert_eq!(alloc.page_free_span_count(page), Some(1));
    }

    #[test]
    fn allocator_w1_to_w5_deterministic_benchmarks_meet_gates() {
        const SEED: u64 = 20_261_214;

        // W1：13 张规整宽混装（7×256 档 + 6×512 档）-> 单页紧密排布。
        {
            let w1_items = [
                (256, 172),
                (256, 172),
                (256, 192),
                (256, 172),
                (256, 204),
                (256, 256),
                (256, 172),
                (512, 344),
                (512, 364),
                (512, 264),
                (512, 388),
                (512, 352),
                (512, 512),
            ];
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let live: Vec<_> = w1_items
                .into_iter()
                .map(|(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            assert_invariants(&live, BC7_ATLAS_PAGE_SIZE);
            assert_eq!(alloc.active_page_count(), 1);
        }

        // W2：规整宽静态大目录（200 张，85% 512 档 + 15% 256 档）-> 门禁 <= 8 页。
        {
            let mut rng = DeterministicRng::new(SEED ^ 0x02);
            let items = gen_regular_width_items(200, &mut rng, 0.85);
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let live: Vec<_> = items
                .into_iter()
                .map(|(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            assert_invariants(&live, BC7_ATLAS_PAGE_SIZE);
            assert!(
                alloc.active_page_count() <= 8,
                "W2 regular-width static 200 items exceeded 8 pages: got {}",
                alloc.active_page_count()
            );
        }

        // W3：规整宽动态滚动 Churn（1080 张库，窗口 80，每轮淘汰 20 + 新增 20 × 50 轮）-> 稳态 <= 4 页。
        {
            let mut rng = DeterministicRng::new(SEED ^ 0x03);
            let items = gen_regular_width_items(80 + 20 * 50, &mut rng, 0.85);
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let mut live: VecDeque<AtlasAllocation> = VecDeque::with_capacity(80);
            let mut cursor = 0usize;
            for _ in 0..80 {
                let (w, h) = items[cursor];
                cursor += 1;
                live.push_back(alloc.allocate(w, h).unwrap().0);
            }
            let mut steady_pages_sum = 0usize;
            let mut steady_samples = 0usize;
            for round in 0..50 {
                for _ in 0..20 {
                    let old = live.pop_front().unwrap();
                    assert!(alloc.free(old));
                }
                for empty in alloc.empty_pages() {
                    assert!(alloc.remove_empty_page(empty));
                }
                for _ in 0..20 {
                    let (w, h) = items[cursor];
                    cursor += 1;
                    live.push_back(alloc.allocate(w, h).unwrap().0);
                }
                for empty in alloc.empty_pages() {
                    assert!(alloc.remove_empty_page(empty));
                }
                if round % 10 == 0 || round == 49 {
                    let snapshot: Vec<_> = live.iter().copied().collect();
                    assert_invariants(&snapshot, BC7_ATLAS_PAGE_SIZE);
                }
                if round >= 25 {
                    steady_pages_sum += alloc.active_page_count();
                    steady_samples += 1;
                }
            }
            let steady_avg = (steady_pages_sum as f64) / (steady_samples as f64);
            assert!(
                steady_avg <= 4.0,
                "W3 dynamic churn steady-state pages exceeded 4.0: got {steady_avg:.2}"
            );
        }

        // W4：档位切换与混装 Churn（80×256 -> 40+40 -> 80×512 -> 40+40 -> 80×256）-> 峰值 <= 4 页、终态 <= 2 页。
        {
            let mut rng = DeterministicRng::new(SEED ^ 0x04);
            let t256_init = gen_regular_width_items(80, &mut rng, 0.0);
            let t512_mid = gen_regular_width_items(80, &mut rng, 1.0);
            let t256_end = gen_regular_width_items(80, &mut rng, 0.0);
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let mut live_256: VecDeque<_> = t256_init
                .into_iter()
                .map(|(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            let mut peak_pages = alloc.active_page_count();

            for _ in 0..40 {
                assert!(alloc.free(live_256.pop_front().unwrap()));
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            let mut live_512: VecDeque<_> = t512_mid[..40]
                .iter()
                .map(|&(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            peak_pages = peak_pages.max(alloc.active_page_count());

            for _ in 0..40 {
                assert!(alloc.free(live_256.pop_front().unwrap()));
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            for &(w, h) in &t512_mid[40..] {
                live_512.push_back(alloc.allocate(w, h).unwrap().0);
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            peak_pages = peak_pages.max(alloc.active_page_count());

            for _ in 0..40 {
                assert!(alloc.free(live_512.pop_front().unwrap()));
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            let mut live_256_end: VecDeque<_> = t256_end[..40]
                .iter()
                .map(|&(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            peak_pages = peak_pages.max(alloc.active_page_count());

            for _ in 0..40 {
                assert!(alloc.free(live_512.pop_front().unwrap()));
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            for &(w, h) in &t256_end[40..] {
                live_256_end.push_back(alloc.allocate(w, h).unwrap().0);
            }
            for empty in alloc.empty_pages() {
                assert!(alloc.remove_empty_page(empty));
            }
            let final_snapshot: Vec<_> = live_256_end.iter().copied().collect();
            assert_invariants(&final_snapshot, BC7_ATLAS_PAGE_SIZE);
            assert!(
                peak_pages <= 4,
                "W4 tier-switch peak pages exceeded 4: got {peak_pages}"
            );
            assert!(
                alloc.active_page_count() <= 2,
                "W4 tier-switch final pages exceeded 2: got {}",
                alloc.active_page_count()
            );
        }

        // W5a：通用任意 4px 对齐尺寸静态 200 张 -> 门禁 <= 4 页。
        {
            let mut rng = DeterministicRng::new(SEED ^ 0x05);
            let items = gen_generic_items(200, &mut rng);
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let live: Vec<_> = items
                .into_iter()
                .map(|(w, h)| alloc.allocate(w, h).unwrap().0)
                .collect();
            assert_invariants(&live, BC7_ATLAS_PAGE_SIZE);
            assert!(
                alloc.active_page_count() <= 4,
                "W5a generic static 200 items exceeded 4 pages: got {}",
                alloc.active_page_count()
            );
        }

        // W5b：通用任意 4px 对齐尺寸动态 Churn（窗口 80，每轮淘汰 20 + 新增 20 × 50 轮）-> 稳态 <= 3 页。
        {
            let mut rng = DeterministicRng::new(SEED ^ 0x5B);
            let items = gen_generic_items(80 + 20 * 50, &mut rng);
            let mut alloc = HybridMultiPageAtlasAllocator::new();
            let mut live: VecDeque<AtlasAllocation> = VecDeque::with_capacity(80);
            let mut cursor = 0usize;
            for _ in 0..80 {
                let (w, h) = items[cursor];
                cursor += 1;
                live.push_back(alloc.allocate(w, h).unwrap().0);
            }
            let mut steady_pages_sum = 0usize;
            let mut steady_samples = 0usize;
            for round in 0..50 {
                for _ in 0..20 {
                    let old = live.pop_front().unwrap();
                    assert!(alloc.free(old));
                }
                for empty in alloc.empty_pages() {
                    assert!(alloc.remove_empty_page(empty));
                }
                for _ in 0..20 {
                    let (w, h) = items[cursor];
                    cursor += 1;
                    live.push_back(alloc.allocate(w, h).unwrap().0);
                }
                for empty in alloc.empty_pages() {
                    assert!(alloc.remove_empty_page(empty));
                }
                if round % 10 == 0 || round == 49 {
                    let snapshot: Vec<_> = live.iter().copied().collect();
                    assert_invariants(&snapshot, BC7_ATLAS_PAGE_SIZE);
                }
                if round >= 25 {
                    steady_pages_sum += alloc.active_page_count();
                    steady_samples += 1;
                }
            }
            let steady_avg = (steady_pages_sum as f64) / (steady_samples as f64);
            assert!(
                steady_avg <= 3.0,
                "W5b generic dynamic churn steady-state pages exceeded 3.0: got {steady_avg:.2}"
            );
        }
    }

    #[test]
    fn upload_queue_enforces_count_and_byte_budgets_dedup_cancel_and_capacity() {
        let mut queue = CompressedUploadQueue::new(3);
        let p_small = make_solid_bc7_payload(64, 64, 10, 20, 30, 255); // 4096 bytes
        let p_updated = make_solid_bc7_payload(64, 64, 40, 50, 60, 255); // 4096 bytes
        let p_large = make_solid_bc7_payload(128, 128, 70, 80, 90, 255); // 16384 bytes

        let g1 = queue.enqueue(AssetId(1), p_small.clone()).unwrap();
        let g2 = queue.enqueue(AssetId(2), p_large.clone()).unwrap();
        let g3 = queue.enqueue(AssetId(3), p_small.clone()).unwrap();
        assert!(g1 < g2 && g2 < g3);
        assert_eq!(queue.len(), 3);

        // 队列满时拒收新 AssetId。
        assert_eq!(
            queue.enqueue(AssetId(4), p_small.clone()),
            Err(AssetError::QueueFull)
        );

        // 已在队列中的 AssetId 允许去重覆写且递增版本号、不增加队列长度。
        let g1_overwrite = queue.enqueue(AssetId(1), p_updated.clone()).unwrap();
        assert!(g1_overwrite > g3);
        assert_eq!(queue.len(), 3);

        // 离屏取消 AssetId(2) 后可重新入队 AssetId(4)。
        assert!(queue.cancel(AssetId(2)));
        assert!(!queue.contains(AssetId(2)));
        assert!(!queue.cancel(AssetId(2)));
        queue.enqueue(AssetId(4), p_large.clone()).unwrap();
        assert_eq!(queue.len(), 3);

        // 字节数封顶测试：允许最多 10 条，但字节上限 8192 仅放行前两条 4096B（AssetId 1 与 3）。
        let batch1 = queue.drain_batch(UploadPacingBudget::new(10, 8192));
        assert_eq!(batch1.items.len(), 2);
        assert_eq!(batch1.total_bytes, 8192);
        assert_eq!(batch1.items[0].id, AssetId(1));
        assert_eq!(batch1.items[0].generation, g1_overwrite);
        assert_eq!(batch1.items[0].payload, p_updated);
        assert_eq!(batch1.items[1].id, AssetId(3));
        assert_eq!(queue.len(), 1);

        // 下一帧：字节预算为 0 时不放行任何条目，安全顺延。
        let batch_blocked = queue.drain_batch(UploadPacingBudget::new(4, 0));
        assert!(batch_blocked.items.is_empty());
        assert_eq!(batch_blocked.total_bytes, 0);
        assert_eq!(queue.len(), 1);

        // 再下一帧：条数封顶 1 且字节充足时放行剩余条目。
        let batch2 = queue.drain_batch(UploadPacingBudget::new(1, 32768));
        assert_eq!(batch2.items.len(), 1);
        assert_eq!(batch2.items[0].id, AssetId(4));
        assert_eq!(batch2.total_bytes, 16384);
        assert!(queue.is_empty());
    }

    #[test]
    fn upload_queue_drain_batch_admits_oversized_front_entry_without_deadlock() {
        let mut queue = CompressedUploadQueue::new(4);
        let p_small = make_solid_bc7_payload(64, 64, 10, 20, 30, 255); // 4096 bytes
        let p_oversized = make_solid_bc7_payload(128, 128, 70, 80, 90, 255); // 16384 bytes

        // 场景 1：队首单条资产字节数超过 max_bytes 且本批为空时，必须保底放行该条目并立即结束本批。
        queue.enqueue(AssetId(1), p_oversized.clone()).unwrap();
        queue.enqueue(AssetId(2), p_small.clone()).unwrap();
        queue.enqueue(AssetId(3), p_small.clone()).unwrap();

        let batch1 = queue.drain_batch(UploadPacingBudget::new(4, 8192));
        assert_eq!(batch1.items.len(), 1);
        assert_eq!(batch1.items[0].id, AssetId(1));
        assert_eq!(batch1.total_bytes, 16384);
        assert_eq!(queue.len(), 2);

        // 后续条目未被卡死，且仍严格受字节与条数预算约束。
        let batch2 = queue.drain_batch(UploadPacingBudget::new(4, 8192));
        assert_eq!(batch2.items.len(), 2);
        assert_eq!(batch2.items[0].id, AssetId(2));
        assert_eq!(batch2.items[1].id, AssetId(3));
        assert_eq!(batch2.total_bytes, 8192);
        assert!(queue.is_empty());

        // 场景 2：非空批次遇到超预算条目时必须停止，留待下一帧作为队首保底放行。
        queue.enqueue(AssetId(10), p_small.clone()).unwrap();
        queue.enqueue(AssetId(11), p_oversized).unwrap();
        queue.enqueue(AssetId(12), p_small).unwrap();

        let batch3 = queue.drain_batch(UploadPacingBudget::new(4, 8192));
        assert_eq!(batch3.items.len(), 1);
        assert_eq!(batch3.items[0].id, AssetId(10));
        assert_eq!(batch3.total_bytes, 4096);
        assert_eq!(queue.len(), 2);

        let batch4 = queue.drain_batch(UploadPacingBudget::new(4, 8192));
        assert_eq!(batch4.items.len(), 1);
        assert_eq!(batch4.items[0].id, AssetId(11));
        assert_eq!(batch4.total_bytes, 16384);
        assert_eq!(queue.len(), 1);

        let batch5 = queue.drain_batch(UploadPacingBudget::new(4, 8192));
        assert_eq!(batch5.items.len(), 1);
        assert_eq!(batch5.items[0].id, AssetId(12));
        assert_eq!(batch5.total_bytes, 4096);
        assert!(queue.is_empty());
    }

    #[test]
    fn allocator_packs_landscape_exact_height_rows_and_reclaims_coalesced_free_rects() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();

        // 横排短边 POT 纹理（高度命中 256，宽度非档位）应沿同一精确高行水平紧密排布。
        let (r1, c1) = alloc.allocate(340, 256).unwrap();
        let (r2, c2) = alloc.allocate(400, 256).unwrap();
        let (r3, c3) = alloc.allocate(500, 256).unwrap();
        assert!(c1 && !c2 && !c3);
        assert_eq!(r1.page, r2.page);
        assert_eq!(r1.page, r3.page);
        assert_eq!((r1.x, r1.y), (0, 0));
        assert_eq!((r2.x, r2.y), (340, 0));
        assert_eq!((r3.x, r3.y), (740, 0));

        // 同页混入竖排短边 POT（宽命中 256，高非档位）与非标 Guillotine 条目，零重叠共存。
        let (v1, cv1) = alloc.allocate(256, 340).unwrap();
        let (v2, cv2) = alloc.allocate(256, 400).unwrap();
        let (g1, cg1) = alloc.allocate(180, 140).unwrap();
        assert!(!cv1 && !cv2 && !cg1);
        assert_eq!(v1.page, r1.page);
        assert_eq!(v2.page, r1.page);
        assert_eq!(g1.page, r1.page);
        assert_eq!(
            v1.x, v2.x,
            "vertical POT items should stack in the same exact-width column"
        );
        assert_eq!(v2.y, v1.y + v1.height);
        assert_invariants(&[r1, r2, r3, v1, v2, g1], BC7_ATLAS_PAGE_SIZE);

        // 双释与伪造篡改必须拒绝且不污染状态。
        assert!(alloc.free(r2));
        assert!(!alloc.free(r2));
        let mut bad_row_height = r1;
        bad_row_height.height = 128;
        assert!(!alloc.free(bad_row_height));
        for item in [r1, r3, v1, v2, g1] {
            assert!(alloc.free(item));
        }
        assert!(alloc.is_page_empty(r1.page));
        assert_eq!(alloc.page_free_span_count(r1.page), Some(1));

        // 验证空精确高行清空后即时归还同页 Guillotine 空闲池并完成共边合并：
        // 开辟 1 条 512 全宽行（保留存活）+ 6 条 256 全宽行（占满 512 + 1536 = 2048 高度）。
        let (keep_row, _) = alloc.allocate(2048, 512).unwrap();
        let mut rows_256 = Vec::new();
        for _ in 0..6 {
            let (item, created) = alloc.allocate(2048, 256).unwrap();
            assert!(!created);
            rows_256.push(item);
        }
        assert_eq!(alloc.active_page_count(), 1);
        assert_invariants(
            &[keep_row]
                .into_iter()
                .chain(rows_256.iter().copied())
                .collect::<Vec<_>>(),
            BC7_ATLAS_PAGE_SIZE,
        );

        // 释放相邻两条 256 高行，归还后合并为 2048×512 全宽自由条带，再次申请必须复用同页。
        assert!(alloc.free(rows_256[0]));
        assert!(alloc.free(rows_256[1]));
        let (reclaimed_512, created_new) = alloc.allocate(2048, 512).unwrap();
        assert!(
            !created_new,
            "coalesced empty rows must fit a 2048x512 row on the same page"
        );
        assert_eq!(reclaimed_512.page, keep_row.page);

        assert!(alloc.free(keep_row));
        assert!(alloc.free(reclaimed_512));
        for item in &rows_256[2..] {
            assert!(alloc.free(*item));
        }
        assert!(alloc.is_page_empty(keep_row.page));
        assert_eq!(alloc.page_free_span_count(keep_row.page), Some(1));
    }

    #[test]
    fn allocator_thirty_plus_active_pages_index_stays_consistent_across_churn() {
        let mut alloc = HybridMultiPageAtlasAllocator::new();
        let mut live: Vec<AtlasAllocation> = Vec::new();

        // 构造 34 张活跃页：每页塞满 16 张 512×512，再额外放混合双轴与非标尺寸。
        for _ in 0..(32 * 16) {
            let (entry, _) = alloc.allocate(512, 512).unwrap();
            live.push(entry);
        }
        // 在后续两页混装精确宽列、精确高行与非标矩形。
        for _ in 0..24 {
            live.push(alloc.allocate(256, 300).unwrap().0);
            live.push(alloc.allocate(300, 256).unwrap().0);
            live.push(alloc.allocate(180, 140).unwrap().0);
        }
        let initial_pages = alloc.active_page_count();
        assert!(
            initial_pages >= 33,
            "expected at least 33 active pages, got {initial_pages}"
        );

        // 在第 3 页与第 20 页各腾出一个 512×512 空位；第 10 页整页清空并保留为冷却空页。
        let page_ids = alloc.page_ids();
        let p3 = page_ids[3];
        let p10 = page_ids[10];
        let p20 = page_ids[20];

        let mut freed_p3 = false;
        let mut freed_p20 = false;
        live.retain(|item| {
            if item.page == p10 {
                assert!(alloc.free(*item));
                false
            } else if item.page == p3 && !freed_p3 {
                assert!(alloc.free(*item));
                freed_p3 = true;
                false
            } else if item.page == p20 && !freed_p20 {
                assert!(alloc.free(*item));
                freed_p20 = true;
                false
            } else {
                true
            }
        });
        assert!(alloc.is_page_empty(p10));

        // 连续分配两张 512×512：必须按 Page-First 顺序先命中 p3、再命中 p20，且不唤醒冷却空页 p10。
        let (re1, created1) = alloc.allocate(512, 512).unwrap();
        let (re2, created2) = alloc.allocate(512, 512).unwrap();
        assert!(!created1 && !created2);
        assert_eq!(
            re1.page, p3,
            "Page-First index must hit lowest active page with space"
        );
        assert_eq!(
            re2.page, p20,
            "Page-First index must hit next active page with space"
        );
        assert!(
            alloc.is_page_empty(p10),
            "cooling empty page must stay isolated"
        );
        live.push(re1);
        live.push(re2);

        // 移除冷却空页 p10 后，索引必须保持与剩余页严格同步。
        assert!(alloc.remove_empty_page(p10));
        assert_eq!(alloc.active_page_count(), initial_pages - 1);

        // 在末尾活跃页再腾出一条横排精确高行空位与非标空位，验证再次分配能精准命中。
        let tail_row_idx = live
            .iter()
            .position(|item| item.width == 300 && item.height == 256)
            .unwrap();
        let tail_row = live.swap_remove(tail_row_idx);
        let tail_row_page = tail_row.page;
        assert!(alloc.free(tail_row));
        let (re_row, created_row) = alloc.allocate(300, 256).unwrap();
        assert!(!created_row);
        assert_eq!(re_row.page, tail_row_page);
        live.push(re_row);

        assert_invariants(&live, BC7_ATLAS_PAGE_SIZE);
        for item in live {
            assert!(alloc.free(item));
        }
        assert_eq!(alloc.empty_pages().len(), alloc.active_page_count());
    }

    #[test]
    fn allocator_default_1024_tier_packs_exact_columns_and_rows_with_clean_reclaim() {
        assert_eq!(DEFAULT_COLUMN_WIDTHS, [64, 128, 256, 512, 1024]);

        let mut alloc = HybridMultiPageAtlasAllocator::new();

        // 1024px 宽度精确条带命中：16:9 (1024×576)、4:3 (1024×768)、1:1 (1024×1024) 均走精确宽列。
        let (c1, created1) = alloc.allocate(1024, 576).unwrap();
        let (c2, created2) = alloc.allocate(1024, 768).unwrap();
        let (c3, created3) = alloc.allocate(1024, 1024).unwrap();
        assert!(created1 && !created2 && !created3);
        assert_eq!(c1.page, c2.page);
        assert_eq!(c1.page, c3.page);
        assert_eq!(c1.placement, AtlasPlacement::Column { width: 1024 });
        assert_eq!(c2.placement, AtlasPlacement::Column { width: 1024 });
        assert_eq!(c3.placement, AtlasPlacement::Column { width: 1024 });
        // 前两条同列垂直紧密堆叠（576 + 768 = 1344 <= 2048），第三条 1024 高开右侧第二条 1024 列。
        assert_eq!((c1.x, c1.y), (0, 0));
        assert_eq!((c2.x, c2.y), (0, 576));
        assert_eq!((c3.x, c3.y), (1024, 0));

        // 剩余右侧下半区（1024×1024）正好再容纳一张 1024×1024，整页保持单页无外溢。
        let (c4, created4) = alloc.allocate(1024, 1024).unwrap();
        assert!(!created4);
        assert_eq!(c4.page, c1.page);
        assert_eq!(c4.placement, AtlasPlacement::Column { width: 1024 });
        assert_invariants(&[c1, c2, c3, c4], BC7_ATLAS_PAGE_SIZE);
        assert_eq!(alloc.active_page_count(), 1);

        // 全部释放后整页清空并重置为单一自由矩形。
        for item in [c1, c2, c3, c4] {
            assert!(alloc.free(item));
        }
        assert!(alloc.is_page_empty(c1.page));
        assert_eq!(alloc.page_free_span_count(c1.page), Some(1));

        // 1024px 高度精确条带命中：竖屏 9:16 (576×1024) 与 3:4 (768×1024) 沿同一精确高行水平紧排。
        let (r1, rc1) = alloc.allocate(576, 1024).unwrap();
        let (r2, rc2) = alloc.allocate(768, 1024).unwrap();
        assert!(!rc1 && !rc2);
        assert_eq!(r1.page, r2.page);
        assert_eq!(r1.placement, AtlasPlacement::Row { height: 1024 });
        assert_eq!(r2.placement, AtlasPlacement::Row { height: 1024 });
        assert_eq!((r1.x, r1.y), (0, 0));
        assert_eq!((r2.x, r2.y), (576, 0));
        assert_invariants(&[r1, r2], BC7_ATLAS_PAGE_SIZE);

        assert!(alloc.free(r1));
        assert!(alloc.free(r2));
        assert!(alloc.is_page_empty(r1.page));
        assert_eq!(alloc.page_free_span_count(r1.page), Some(1));
    }

    #[test]
    fn allocator_1024_mixed_aspect_ratios_improve_fragmentation_over_legacy_tiers() {
        // 构造确定性 400 张 1024px 混合宽高比序列（16:9 / 4:3 / 3:2 / 1:1 及竖屏变体）。
        let mixed_variants: [(u32, u32); 6] = [
            (1024, 576),  // 16:9 横图
            (1024, 768),  // 4:3 横图
            (1024, 684),  // 3:2 横图（4px 对齐）
            (1024, 1024), // 1:1 方图
            (576, 1024),  // 9:16 竖图
            (768, 1024),  // 3:4 竖图
        ];
        let mut rng = DeterministicRng::new(20_261_741);
        let items: Vec<(u32, u32)> = (0..400)
            .map(|_| {
                let idx = (rng.next_u64() as usize) % mixed_variants.len();
                mixed_variants[idx]
            })
            .collect();
        let total_used_pixels: u64 = items
            .iter()
            .map(|&(w, h)| u64::from(w) * u64::from(h))
            .sum();

        // 默认配置（含 1024 档位）装箱。
        let mut alloc_1024 = HybridMultiPageAtlasAllocator::new();
        let live_1024: Vec<AtlasAllocation> = items
            .iter()
            .map(|&(w, h)| alloc_1024.allocate(w, h).unwrap().0)
            .collect();
        assert_invariants(&live_1024, BC7_ATLAS_PAGE_SIZE);
        let strip_1024_hits = live_1024
            .iter()
            .filter(|alloc| {
                matches!(
                    alloc.placement,
                    AtlasPlacement::Column { width: 1024 } | AtlasPlacement::Row { height: 1024 }
                )
            })
            .count();
        assert!(
            strip_1024_hits * 10 >= live_1024.len() * 8,
            "expected >= 80% of 1024px items to hit 1024 exact strip tier, got {strip_1024_hits}/{}",
            live_1024.len()
        );

        // 旧默认配置（仅 [64, 128, 256, 512]，不含 1024 档位）作为基线对照。
        let mut alloc_legacy = HybridMultiPageAtlasAllocator::with_config(
            BC7_ATLAS_PAGE_SIZE,
            vec![64, 128, 256, 512],
        );
        let live_legacy: Vec<AtlasAllocation> = items
            .iter()
            .map(|&(w, h)| alloc_legacy.allocate(w, h).unwrap().0)
            .collect();
        assert_invariants(&live_legacy, BC7_ATLAS_PAGE_SIZE);

        let pages_1024 = alloc_1024.active_page_count();
        let pages_legacy = alloc_legacy.active_page_count();
        let capacity_1024 = (pages_1024 as u64) * BC7_ATLAS_PAGE_BYTES;
        let capacity_legacy = (pages_legacy as u64) * BC7_ATLAS_PAGE_BYTES;
        let frag_1024 = 1.0 - (total_used_pixels as f64) / (capacity_1024 as f64);
        let frag_legacy = 1.0 - (total_used_pixels as f64) / (capacity_legacy as f64);

        assert!(
            pages_1024 < pages_legacy,
            "1024 tier should require fewer pages than legacy tiers: 1024={pages_1024}, legacy={pages_legacy}"
        );
        assert!(
            frag_1024 < frag_legacy,
            "1024 tier should reduce fragmentation ratio: 1024={frag_1024:.4}, legacy={frag_legacy:.4}"
        );
        assert!(
            pages_1024 <= 104,
            "400 mixed 1024px items should fit in <= 104 pages, got {pages_1024} (frag={frag_1024:.4})"
        );
        assert!(
            frag_1024 <= 0.25,
            "1024 tier mixed-aspect fragmentation should stay <= 25%, got {frag_1024:.4}"
        );
    }

    #[test]
    fn pad_rgba8_edge_replicate_for_bc7_replicates_outermost_texels_and_validates_inputs() {
        assert_eq!(align_up_bc7_block(0), 0);
        assert_eq!(align_up_bc7_block(1), 4);
        assert_eq!(align_up_bc7_block(4), 4);
        assert_eq!(align_up_bc7_block(5), 8);
        assert_eq!(align_up_bc7_block(13), 16);

        // 非法尺寸与长度校验。
        assert_eq!(
            pad_rgba8_edge_replicate_for_bc7(&[], 0, 3),
            Err(CompressedTextureError::ZeroDimension {
                width: 0,
                height: 3,
            })
        );
        assert_eq!(
            pad_rgba8_edge_replicate_for_bc7(&[], 5, 0),
            Err(CompressedTextureError::ZeroDimension {
                width: 5,
                height: 0,
            })
        );
        assert_eq!(
            pad_rgba8_edge_replicate_for_bc7(&[0u8; 12], 5, 3),
            Err(CompressedTextureError::ByteLengthMismatch {
                expected: 5 * 3 * 4,
                actual: 12,
                width: 5,
                height: 3,
            })
        );

        // 5×3 非 4 倍数内容：对齐至 8×4，右边缘复制 x=4，底边缘复制 y=2，右下角复制 (4, 2)。
        let mut src = Vec::with_capacity(5 * 3 * 4);
        for y in 0..3u8 {
            for x in 0..5u8 {
                src.extend_from_slice(&[20 + x * 40, 30 + y * 60, 100 + x * 10 + y, 255]);
            }
        }
        let (aw, ah, padded) = pad_rgba8_edge_replicate_for_bc7(&src, 5, 3).unwrap();
        assert_eq!((aw, ah), (8, 4));
        assert_eq!(padded.len(), 8 * 4 * 4);
        for y in 0..4usize {
            let sy = y.min(2);
            for x in 0..8usize {
                let sx = x.min(4);
                let dst_off = (y * 8 + x) * 4;
                let src_off = (sy * 5 + sx) * 4;
                assert_eq!(
                    &padded[dst_off..dst_off + 4],
                    &src[src_off..src_off + 4],
                    "pixel ({x}, {y}) must replicate ({sx}, {sy}) rather than transparent black"
                );
            }
        }

        // 1×1 最小边界：4×4 全像素严格等于原像素。
        let px1 = [180u8, 90, 45, 255];
        let (w1, h1, pad1) = pad_rgba8_edge_replicate_for_bc7(&px1, 1, 1).unwrap();
        assert_eq!((w1, h1), (4, 4));
        assert!(pad1.chunks_exact(4).all(|px| px == px1));

        // 已 4 对齐的 8×4 输入原样保持。
        let aligned_src = vec![77u8; 8 * 4 * 4];
        let (w2, h2, pad2) = pad_rgba8_edge_replicate_for_bc7(&aligned_src, 8, 4).unwrap();
        assert_eq!((w2, h2), (8, 4));
        assert_eq!(pad2, aligned_src);
    }

    #[test]
    fn upload_queue_cancel_and_reenqueue_preserves_fifo_and_compacts_tombstones() {
        let mut queue = CompressedUploadQueue::new(128);
        let p = make_solid_bc7_payload(4, 4, 10, 20, 30, 255);

        let a = AssetId(1);
        let b = AssetId(2);
        let c = AssetId(3);

        queue.enqueue(a, p.clone()).unwrap();
        queue.enqueue(b, p.clone()).unwrap();
        assert!(queue.cancel(a));
        assert!(!queue.cancel(a));
        // 重新入队 A 后必须排在 B 之后，不能被旧墓碑误弹。
        queue.enqueue(a, p.clone()).unwrap();
        queue.enqueue(c, p.clone()).unwrap();

        let batch = queue.drain_batch(UploadPacingBudget::new(8, usize::MAX));
        let ids: Vec<AssetId> = batch.items.iter().map(|item| item.id).collect();
        assert_eq!(ids, vec![b, a, c]);
        assert!(queue.is_empty());

        // 高频入队/取消震荡下应自动压缩墓碑队列，防止内存无限增长。
        queue.enqueue(a, p.clone()).unwrap();
        for raw in 10u32..200 {
            let id = AssetId(raw);
            queue.enqueue(id, p.clone()).unwrap();
            assert!(queue.cancel(id));
        }
        assert!(queue.order.len() <= 64);
        assert_eq!(queue.len(), 1);
    }
}
