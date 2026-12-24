//! 后台解码器。
//!
//! 解码是资产加载中最耗时的部分：一张 4K PNG 需要数毫秒，KTX2 转码耗时更长。
//! 这些操作绝不能在绘制帧的线程上执行。
//!
//!
//! [`Decoder`] trait 是解耦边界：管线本身不了解 PNG 等格式细节，
//! 只负责将字节流转换为 [`DecodedAsset`]。

use crate::transfer::{AssetError, AssetKind, DecodedAsset};

/// 将原始字节解码为资产载荷。
pub trait Decoder: Send + Sync {
    /// 解码单个载荷。
    ///
    /// # Errors
    /// 当载荷格式损坏时返回可读的错误描述。
    fn decode(&self, kind: AssetKind, bytes: &[u8]) -> Result<DecodedAsset, AssetError>;
}

/// 原样保留载荷的解码器。
///
/// 用于由应用自行解释的资产，或作为未知类型的回退解码器。
///
#[derive(Copy, Clone, Debug, Default)]
pub struct RawDecoder;

impl Decoder for RawDecoder {
    fn decode(&self, kind: AssetKind, bytes: &[u8]) -> Result<DecodedAsset, AssetError> {
        Ok(DecodedAsset {
            kind,
            bytes: bytes.to_vec(),
            width: 0,
            height: 0,
        })
    }
}

/// PNG 图像解码器。
///
/// 输出始终为 RGBA8，这正是无绑定图集（bindless atlas）所期望的格式。
///
#[derive(Copy, Clone, Debug, Default)]
pub struct PngDecoder;

/// 单个 PNG 图像解码后的最大单边像素数（16384），防御畸形 IHDR 引发 OOM。
pub const MAX_PNG_DIMENSION: u32 = 16_384;

/// 单个 PNG 图像归一化为 RGBA8 后的最大字节预算（64 MiB，对齐 `png::Limits` 默认值）。
pub const MAX_PNG_DECODED_BYTES: usize = 64 * 1024 * 1024;

impl Decoder for PngDecoder {
    fn decode(&self, kind: AssetKind, bytes: &[u8]) -> Result<DecodedAsset, AssetError> {
        if bytes.is_empty() {
            return Err(AssetError::Decode("empty PNG payload".to_owned()));
        }
        // png 0.18 起解码器要求输入同时可读可寻址（`BufRead + Seek`），
        // 裸切片只满足可读。用游标包一层即可，无需把数据拷进内存。
        let limits = png::Limits {
            bytes: MAX_PNG_DECODED_BYTES,
        };
        let mut decoder = png::Decoder::new_with_limits(std::io::Cursor::new(bytes), limits);
        // 展开调色板/低位深并截断 16-bit 通道至 8-bit，确保输出字节布局稳定对齐 8-bit 像素。
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|error| AssetError::Decode(error.to_string()))?;
        let header_info = reader.info();
        if header_info.width == 0
            || header_info.height == 0
            || header_info.width > MAX_PNG_DIMENSION
            || header_info.height > MAX_PNG_DIMENSION
        {
            return Err(AssetError::Decode(format!(
                "PNG dimensions {}x{} exceed supported bounds (1..={MAX_PNG_DIMENSION})",
                header_info.width, header_info.height
            )));
        }
        let rgba_len = usize::try_from(header_info.width)
            .ok()
            .and_then(|w| {
                usize::try_from(header_info.height)
                    .ok()
                    .and_then(|h| w.checked_mul(h))
            })
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| {
                AssetError::Decode("PNG decoded RGBA8 size overflows address space".to_owned())
            })?;
        if rgba_len > MAX_PNG_DECODED_BYTES {
            return Err(AssetError::Decode(format!(
                "PNG decoded RGBA8 size ({rgba_len} bytes) exceeds limit ({MAX_PNG_DECODED_BYTES} bytes)"
            )));
        }
        // png 0.18 起输出缓冲区大小可能算不出来：只有当图像大到本机地址空间
        // 装不下时才会这样，属于该明确报出的失败，而不是该猜的尺寸。
        let buffer_size = reader.output_buffer_size().ok_or_else(|| {
            AssetError::Decode("PNG image is too large to decode on this machine".to_owned())
        })?;
        if buffer_size > MAX_PNG_DECODED_BYTES {
            return Err(AssetError::Decode(format!(
                "PNG frame buffer ({buffer_size} bytes) exceeds limit ({MAX_PNG_DECODED_BYTES} bytes)"
            )));
        }
        let mut buffer = vec![0u8; buffer_size];
        let info = reader
            .next_frame(&mut buffer)
            .map_err(|error| AssetError::Decode(error.to_string()))?;
        let width = info.width;
        let height = info.height;
        let frame_bytes = info.buffer_size();
        // 将所有输入归一化为 RGBA8：图集使用统一格式，
        // 在此处完成转换可避免着色器中出现按格式分支。
        let rgba = match info.color_type {
            // 零拷贝复用解码缓冲区，消除 RGBA8 路径的整帧二次分配与 memcpy。
            png::ColorType::Rgba => {
                buffer.truncate(frame_bytes);
                buffer
            }
            png::ColorType::Rgb => {
                let mut out = Vec::with_capacity(rgba_len);
                for pixel in buffer[..frame_bytes].chunks_exact(3) {
                    out.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
                }
                out
            }
            png::ColorType::Grayscale => {
                let mut out = Vec::with_capacity(rgba_len);
                for &luma in &buffer[..frame_bytes] {
                    out.extend_from_slice(&[luma, luma, luma, 255]);
                }
                out
            }
            png::ColorType::GrayscaleAlpha => {
                let mut out = Vec::with_capacity(rgba_len);
                for pixel in buffer[..frame_bytes].chunks_exact(2) {
                    out.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
                }
                out
            }
            png::ColorType::Indexed => {
                let mut out = Vec::with_capacity(rgba_len);
                for &index in &buffer[..frame_bytes] {
                    out.extend_from_slice(&[index, index, index, 255]);
                }
                out
            }
        };
        Ok(DecodedAsset {
            kind: if kind == AssetKind::Raw {
                AssetKind::Image
            } else {
                kind
            },
            bytes: rgba,
            width,
            height,
        })
    }
}

/// 按资产类型分发的组合解码器。
pub struct KindDecoder {
    png: PngDecoder,
    raw: RawDecoder,
}

impl Default for KindDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl KindDecoder {
    /// 构建解码分发器。
    #[must_use]
    pub fn new() -> Self {
        Self {
            png: PngDecoder,
            raw: RawDecoder,
        }
    }
}

impl Decoder for KindDecoder {
    fn decode(&self, kind: AssetKind, bytes: &[u8]) -> Result<DecodedAsset, AssetError> {
        match kind {
            AssetKind::Image => self.png.decode(kind, bytes),
            _ => self.raw.decode(kind, bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 在内存中构造一个极小的 PNG，使测试无需依赖外部夹具文件。
    fn tiny_png() -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&[
                    255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
                ])
                .unwrap();
        }
        bytes
    }

    #[test]
    fn a_png_is_decoded_to_rgba8() {
        let decoder = PngDecoder;
        let asset = decoder.decode(AssetKind::Image, &tiny_png()).unwrap();
        assert_eq!(asset.width, 2);
        assert_eq!(asset.height, 2);
        assert_eq!(asset.bytes.len(), 2 * 2 * 4);
        assert_eq!(&asset.bytes[0..4], &[255, 0, 0, 255]);
        assert_eq!(&asset.bytes[4..8], &[0, 255, 0, 255]);
    }

    #[test]
    fn a_broken_png_reports_a_decode_error() {
        let decoder = PngDecoder;
        let error = decoder.decode(AssetKind::Image, b"not a png").unwrap_err();
        assert!(matches!(error, AssetError::Decode(_)));
    }

    #[test]
    fn the_kind_dispatcher_routes_images_to_the_png_decoder() {
        let decoder = KindDecoder::new();
        let asset = decoder.decode(AssetKind::Image, &tiny_png()).unwrap();
        assert_eq!(asset.width, 2);
        let raw = decoder.decode(AssetKind::Raw, b"payload").unwrap();
        assert_eq!(raw.bytes, b"payload");
        assert_eq!(raw.width, 0);
    }

    #[test]
    fn empty_png_payload_is_rejected_cleanly() {
        let error = PngDecoder.decode(AssetKind::Image, &[]).unwrap_err();
        assert!(matches!(error, AssetError::Decode(_)));
    }

    #[test]
    fn rgb_and_grayscale_pngs_normalize_to_rgba8() {
        let mut rgb_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut rgb_bytes, 2, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[10, 20, 30, 40, 50, 60]).unwrap();
        }
        let rgb = PngDecoder.decode(AssetKind::Image, &rgb_bytes).unwrap();
        assert_eq!(rgb.bytes, vec![10, 20, 30, 255, 40, 50, 60, 255]);

        let mut gray_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut gray_bytes, 2, 1);
            encoder.set_color(png::ColorType::Grayscale);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[12, 200]).unwrap();
        }
        let gray = PngDecoder.decode(AssetKind::Image, &gray_bytes).unwrap();
        assert_eq!(gray.bytes, vec![12, 12, 12, 255, 200, 200, 200, 255]);
    }

    #[test]
    fn oversized_png_header_is_rejected_before_allocation() {
        // Construct a valid PNG signature + IHDR claiming 20000x20000 RGBA8 (1.6 GiB).
        let mut crafted = Vec::new();
        crafted.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&20_000u32.to_be_bytes());
        ihdr.extend_from_slice(&20_000u32.to_be_bytes());
        ihdr.push(8); // bit depth
        ihdr.push(6); // RGBA
        ihdr.push(0); // compression
        ihdr.push(0); // filter
        ihdr.push(0); // interlace
        crafted.extend_from_slice(&(ihdr.len() as u32).to_be_bytes());
        crafted.extend_from_slice(b"IHDR");
        crafted.extend_from_slice(&ihdr);
        // CRC32 over "IHDR" + ihdr payload (precomputed or dummy: png checks dimensions before IDAT,
        // wait: png validates IHDR CRC; compute IEEE CRC32 inline).
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in b"IHDR".iter().chain(ihdr.iter()) {
            crc ^= u32::from(b);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        crafted.extend_from_slice(&(!crc).to_be_bytes());

        let err = PngDecoder.decode(AssetKind::Image, &crafted).unwrap_err();
        assert!(matches!(err, AssetError::Decode(_)));
    }
}
