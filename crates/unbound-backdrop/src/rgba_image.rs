//! 轻量内置 RGBA8 图像缓冲区、PNG/JPEG 编解码与可分离三角滤波缩放。
//!
//! 用于替代重量级的 `image` crate：本 crate 仅需要读取桌面壁纸（PNG / JPEG）、
//! 按 `Triangle` 滤波降采样以及把磨砂结果编码为不透明 PNG。

use std::io::Cursor;

use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

/// PNG 文件头魔数。
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// 单张输入图像字节流体积上限（64 MiB），防止恶意超大文件触发 OOM。
pub(crate) const MAX_IMAGE_INPUT_BYTES: usize = 64 * 1024 * 1024;
/// 单边最大像素尺寸上限（16384 px），拦截超大维度畸形文件头。
const MAX_IMAGE_DIMENSION: u32 = 16_384;
/// 单张图像最大总像素数上限（64M 像素 ≈ 256 MiB RGBA8），防止解压缩炸弹。
const MAX_IMAGE_PIXELS: u64 = 64_000_000;
/// PNG 解码器内部内存配额上限（256 MiB）。
const MAX_PNG_DECODE_BYTES: usize = 256 * 1024 * 1024;

/// 轻量 RGBA8 图像容器（每像素 4 字节：`[R, G, B, A]`，按行优先存储）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl RgbaImage {
    /// 创建全零填充的 RGBA8 图像。
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        Self {
            width,
            height,
            data: vec![0; len],
        }
    }

    /// 用单一像素值填充整张图像。
    #[must_use]
    pub fn from_pixel(width: u32, height: u32, pixel: [u8; 4]) -> Self {
        let count = (width as usize).saturating_mul(height as usize);
        let mut data = Vec::with_capacity(count.saturating_mul(4));
        for _ in 0..count {
            data.extend_from_slice(&pixel);
        }
        Self {
            width,
            height,
            data,
        }
    }

    /// 从原始 RGBA8 字节数组构造图像；长度不匹配时返回 `None`。
    #[must_use]
    pub fn from_raw(width: u32, height: u32, data: Vec<u8>) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if data.len() != expected {
            return None;
        }
        Some(Self {
            width,
            height,
            data,
        })
    }

    /// 按像素坐标回调生成图像。
    #[must_use]
    pub fn from_fn<F>(width: u32, height: u32, mut f: F) -> Self
    where
        F: FnMut(u32, u32) -> [u8; 4],
    {
        let mut data = Vec::with_capacity(
            (width as usize)
                .saturating_mul(height as usize)
                .saturating_mul(4),
        );
        for y in 0..height {
            for x in 0..width {
                data.extend_from_slice(&f(x, y));
            }
        }
        Self {
            width,
            height,
            data,
        }
    }

    /// 图像宽度（像素）。
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// 图像高度（像素）。
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// 图像尺寸 `(width, height)`。
    #[must_use]
    pub const fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// 只读访问底层 RGBA8 字节切片。
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// 可变访问底层 RGBA8 字节切片（供内部原地模糊与着色热路径复用）。
    #[must_use]
    pub(crate) fn as_bytes_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// 消费图像并取回底层 RGBA8 字节数组。
    #[must_use]
    pub fn into_raw(self) -> Vec<u8> {
        self.data
    }

    /// 读取 `(x, y)` 处的 RGBA 像素。
    #[must_use]
    pub fn get_pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        [
            self.data[idx],
            self.data[idx + 1],
            self.data[idx + 2],
            self.data[idx + 3],
        ]
    }

    /// 写入 `(x, y)` 处的 RGBA 像素。
    pub fn put_pixel(&mut self, x: u32, y: u32, pixel: [u8; 4]) {
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        self.data[idx..idx + 4].copy_from_slice(&pixel);
    }

    /// 按行优先遍历全部像素（每项为 4 字节切片 `[r, g, b, a]`）。
    pub fn pixels(&self) -> std::slice::ChunksExact<'_, u8> {
        self.data.chunks_exact(4)
    }

    /// 不可变子矩形裁剪，越界部分自动钳位到源图边界。
    #[must_use]
    pub fn crop_imm(&self, x: u32, y: u32, width: u32, height: u32) -> Self {
        let start_x = x.min(self.width);
        let start_y = y.min(self.height);
        let crop_w = width.min(self.width.saturating_sub(start_x));
        let crop_h = height.min(self.height.saturating_sub(start_y));
        if crop_w == 0 || crop_h == 0 {
            return Self::new(0, 0);
        }
        let mut data = Vec::with_capacity((crop_w as usize) * (crop_h as usize) * 4);
        let src_stride = (self.width as usize) * 4;
        let row_bytes = (crop_w as usize) * 4;
        let x_offset = (start_x as usize) * 4;
        for row in 0..crop_h as usize {
            let src_start = ((start_y as usize) + row) * src_stride + x_offset;
            data.extend_from_slice(&self.data[src_start..src_start + row_bytes]);
        }
        Self {
            width: crop_w,
            height: crop_h,
            data,
        }
    }

    /// 使用可分离三角（Triangle / Tent）滤波器缩放图像。
    ///
    /// 降采样时按 `scale = src / dst` 展宽滤核支撑区间，与 `image::imageops::FilterType::Triangle`
    /// 保持一致的低通抗混叠行为，确保不同壁纸分辨率下的纹理统计漂移保持在阈值内。
    #[must_use]
    pub(crate) fn resize_triangle(&self, dst_width: u32, dst_height: u32) -> Self {
        if dst_width == 0 || dst_height == 0 || self.width == 0 || self.height == 0 {
            return Self::new(dst_width, dst_height);
        }
        if self.width == dst_width && self.height == dst_height {
            return self.clone();
        }
        if self.width == dst_width {
            return resize_vertical_triangle(self, dst_height);
        }
        if self.height == dst_height {
            return resize_horizontal_triangle(self, dst_width);
        }
        let intermediate = resize_horizontal_triangle(self, dst_width);
        resize_vertical_triangle(&intermediate, dst_height)
    }

    /// 把当前 RGBA8 图像编码为 PNG 字节流。
    #[must_use]
    pub(crate) fn encode_png(&self) -> Option<Vec<u8>> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().ok()?;
            writer.write_image_data(&self.data).ok()?;
        }
        Some(out)
    }
}

/// 三角滤核函数：`max(0, 1 - |x|)`。
#[inline]
fn triangle_kernel(x: f64) -> f64 {
    let abs = x.abs();
    if abs < 1.0 { 1.0 - abs } else { 0.0 }
}

/// 扁平化一维三角滤波采样描述符：所有权重打包进单一连续 `Vec<f64>`，消除逐像素小堆分配。
struct FilterTapRange {
    src_start: usize,
    weight_start: usize,
    len: usize,
}

struct TriangleTaps {
    ranges: Vec<FilterTapRange>,
    weights: Vec<f64>,
}

fn build_triangle_taps(src_len: usize, dst_len: usize) -> TriangleTaps {
    let ratio = src_len as f64 / dst_len as f64;
    let filter_scale = ratio.max(1.0);
    let support = filter_scale;

    let est_taps_per_pixel = (support * 2.0).ceil() as usize + 1;
    let mut ranges = Vec::with_capacity(dst_len);
    let mut weights = Vec::with_capacity(dst_len.saturating_mul(est_taps_per_pixel));

    for dst_idx in 0..dst_len {
        let center = (dst_idx as f64 + 0.5) * ratio - 0.5;
        let left = (center - support).ceil().max(0.0) as usize;
        let right = (center + support)
            .floor()
            .min((src_len - 1) as f64)
            .max(left as f64) as usize;

        let weight_start = weights.len();
        let mut weight_sum = 0.0;
        for src_idx in left..=right {
            let w = triangle_kernel((src_idx as f64 - center) / filter_scale);
            weights.push(w);
            weight_sum += w;
        }
        let slice = &mut weights[weight_start..];
        if weight_sum > 0.0 {
            let inv_sum = 1.0 / weight_sum;
            for w in slice {
                *w *= inv_sum;
            }
        } else if let Some(first) = slice.first_mut() {
            *first = 1.0;
        }
        ranges.push(FilterTapRange {
            src_start: left,
            weight_start,
            len: right - left + 1,
        });
    }
    TriangleTaps { ranges, weights }
}

fn resize_horizontal_triangle(src: &RgbaImage, dst_width: u32) -> RgbaImage {
    let src_w = src.width as usize;
    let dst_w = dst_width as usize;
    let height = src.height as usize;
    let taps = build_triangle_taps(src_w, dst_w);

    let mut data = vec![0u8; dst_w.saturating_mul(height).saturating_mul(4)];
    let src_stride = src_w * 4;
    let dst_stride = dst_w * 4;

    for y in 0..height {
        let src_row = &src.data[y * src_stride..(y + 1) * src_stride];
        let dst_row = &mut data[y * dst_stride..(y + 1) * dst_stride];
        for (x, tap) in taps.ranges.iter().enumerate() {
            let tap_weights = &taps.weights[tap.weight_start..tap.weight_start + tap.len];
            let mut acc = [0.0f64; 4];
            for (offset, &weight) in tap_weights.iter().enumerate() {
                let p_idx = (tap.src_start + offset) * 4;
                acc[0] += f64::from(src_row[p_idx]) * weight;
                acc[1] += f64::from(src_row[p_idx + 1]) * weight;
                acc[2] += f64::from(src_row[p_idx + 2]) * weight;
                acc[3] += f64::from(src_row[p_idx + 3]) * weight;
            }
            let out_idx = x * 4;
            dst_row[out_idx] = acc[0].clamp(0.0, 255.0).round() as u8;
            dst_row[out_idx + 1] = acc[1].clamp(0.0, 255.0).round() as u8;
            dst_row[out_idx + 2] = acc[2].clamp(0.0, 255.0).round() as u8;
            dst_row[out_idx + 3] = acc[3].clamp(0.0, 255.0).round() as u8;
        }
    }

    RgbaImage {
        width: dst_width,
        height: src.height,
        data,
    }
}

fn resize_vertical_triangle(src: &RgbaImage, dst_height: u32) -> RgbaImage {
    let width = src.width as usize;
    let src_h = src.height as usize;
    let dst_h = dst_height as usize;
    let taps = build_triangle_taps(src_h, dst_h);

    let mut data = vec![0u8; width.saturating_mul(dst_h).saturating_mul(4)];
    let stride = width * 4;
    // 复用单行累加缓冲并按源行顺序连续扫描，消除逐像素跨行大步幅访存导致的缓存抖动。
    let mut row_acc = vec![0.0f64; stride];

    for (y, tap) in taps.ranges.iter().enumerate() {
        let tap_weights = &taps.weights[tap.weight_start..tap.weight_start + tap.len];
        row_acc.fill(0.0);
        for (offset, &weight) in tap_weights.iter().enumerate() {
            let src_start = (tap.src_start + offset) * stride;
            let src_row = &src.data[src_start..src_start + stride];
            for (acc, &sample) in row_acc.iter_mut().zip(src_row.iter()) {
                *acc += f64::from(sample) * weight;
            }
        }
        let dst_row = &mut data[y * stride..(y + 1) * stride];
        for (dst, &acc) in dst_row.iter_mut().zip(row_acc.iter()) {
            *dst = acc.clamp(0.0, 255.0).round() as u8;
        }
    }

    RgbaImage {
        width: src.width,
        height: dst_height,
        data,
    }
}

/// 校验解码前的图像尺寸与总像素数是否在安全边界内。
fn validate_image_dimensions(width: u32, height: u32, codec: &str) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err(format!("{codec} image has zero dimensions"));
    }
    if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(format!(
            "{codec} dimensions {width}x{height} exceed limit {MAX_IMAGE_DIMENSION}"
        ));
    }
    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if pixels > MAX_IMAGE_PIXELS {
        return Err(format!(
            "{codec} pixel count {pixels} exceeds limit {MAX_IMAGE_PIXELS}"
        ));
    }
    Ok(())
}

/// 按文件内容魔数嗅探并解码 PNG 或 JPEG 图像为 RGBA8。
///
/// Windows `TranscodedWallpaper` 等壁纸文件没有扩展名，因此只根据文件头判断格式。
pub(crate) fn decode_image(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.len() > MAX_IMAGE_INPUT_BYTES {
        return Err(format!(
            "wallpaper image size {} exceeds limit {MAX_IMAGE_INPUT_BYTES} bytes",
            bytes.len()
        ));
    }
    if bytes.starts_with(PNG_SIGNATURE) {
        return decode_png(bytes);
    }
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        return decode_jpeg(bytes);
    }
    Err("unsupported wallpaper image format (expected PNG or JPEG)".to_string())
}

/// 解码 PNG/JPEG 字节流并按最长边上限等比降采样为轻量缩略图 PNG（供后台线程异步生成预览图）。
pub fn decode_and_resize_thumbnail_png(bytes: &[u8], max_dim: u32) -> Result<Vec<u8>, String> {
    let img = decode_image(bytes)?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return Err("image has zero dimensions".to_string());
    }
    let cap = max_dim.max(1);
    let scaled = if w > cap || h > cap {
        let scale = (cap as f64 / f64::from(w)).min(cap as f64 / f64::from(h));
        let dst_w = ((f64::from(w) * scale).round() as u32).max(1);
        let dst_h = ((f64::from(h) * scale).round() as u32).max(1);
        img.resize_triangle(dst_w, dst_h)
    } else {
        img
    };
    scaled
        .encode_png()
        .ok_or_else(|| "failed to encode thumbnail PNG".to_string())
}

fn decode_png(bytes: &[u8]) -> Result<RgbaImage, String> {
    let mut decoder = png::Decoder::new_with_limits(
        Cursor::new(bytes),
        png::Limits {
            bytes: MAX_PNG_DECODE_BYTES,
        },
    );
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|error| format!("png header decode failed: {error}"))?;
    let header_info = reader.info();
    validate_image_dimensions(header_info.width, header_info.height, "png")?;
    let output_len = reader
        .output_buffer_size()
        .ok_or("png buffer size overflow")?;
    if output_len > MAX_PNG_DECODE_BYTES {
        return Err(format!(
            "png decoded buffer size {output_len} exceeds limit {MAX_PNG_DECODE_BYTES}"
        ));
    }
    let mut buf = vec![0u8; output_len];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|error| format!("png frame decode failed: {error}"))?;
    let frame_len = info.buffer_size();
    let expected_rgba = (info.width as usize)
        .checked_mul(info.height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "png dimensions overflow".to_string())?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => {
            buf.truncate(frame_len);
            buf
        }
        png::ColorType::Rgb => {
            let src = &buf[..frame_len];
            let mut out = Vec::with_capacity(expected_rgba);
            for chunk in src.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let src = &buf[..frame_len];
            let mut out = Vec::with_capacity(expected_rgba);
            for chunk in src.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let src = &buf[..frame_len];
            let mut out = Vec::with_capacity(expected_rgba);
            for &luma in src {
                out.extend_from_slice(&[luma, luma, luma, 255]);
            }
            out
        }
        other => {
            return Err(format!("unsupported png color type: {other:?}"));
        }
    };
    RgbaImage::from_raw(info.width, info.height, rgba)
        .ok_or_else(|| "decoded png dimensions did not match pixel buffer length".to_string())
}

fn decode_jpeg(bytes: &[u8]) -> Result<RgbaImage, String> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(MAX_IMAGE_DIMENSION as usize)
        .set_max_height(MAX_IMAGE_DIMENSION as usize);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder
        .decode_headers()
        .map_err(|error| format!("jpeg header decode failed: {error:?}"))?;
    let header_info = decoder
        .info()
        .ok_or_else(|| "jpeg decoder produced no image info".to_string())?;
    validate_image_dimensions(
        u32::from(header_info.width),
        u32::from(header_info.height),
        "jpeg",
    )?;
    let pixels = decoder
        .decode()
        .map_err(|error| format!("jpeg decode failed: {error:?}"))?;
    let info = decoder
        .info()
        .ok_or_else(|| "jpeg decoder produced no image info".to_string())?;
    let width = u32::from(info.width);
    let height = u32::from(info.height);
    let expected_rgba = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "jpeg dimensions overflow".to_string())?;

    let rgba = if pixels.len() == expected_rgba {
        pixels
    } else if pixels.len() == (width as usize) * (height as usize) * 3 {
        let mut out = Vec::with_capacity(expected_rgba);
        for chunk in pixels.chunks_exact(3) {
            out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
        }
        out
    } else if pixels.len() == (width as usize) * (height as usize) {
        let mut out = Vec::with_capacity(expected_rgba);
        for &luma in &pixels {
            out.extend_from_slice(&[luma, luma, luma, 255]);
        }
        out
    } else {
        return Err(format!(
            "unexpected jpeg decoded buffer length {} for {}x{}",
            pixels.len(),
            width,
            height
        ));
    };

    RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "decoded jpeg dimensions did not match pixel buffer length".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_encode_and_decode_roundtrip_preserves_pixels() {
        let original = RgbaImage::from_fn(4, 3, |x, y| {
            [(x * 40) as u8, (y * 70) as u8, ((x + y) * 30) as u8, 255]
        });
        let png_bytes = original.encode_png().expect("png encode must succeed");
        let decoded = decode_image(&png_bytes).expect("png decode must succeed");
        assert_eq!(decoded, original);
    }

    #[test]
    fn decode_image_rejects_unknown_header() {
        let err = decode_image(b"not-an-image").expect_err("unknown header must fail");
        assert!(err.contains("unsupported"));
    }

    #[test]
    fn uniform_image_stays_uniform_after_triangle_resize() {
        let img = RgbaImage::from_pixel(16, 12, [42, 128, 210, 255]);
        let resized = img.resize_triangle(5, 7);
        assert_eq!(resized.dimensions(), (5, 7));
        for px in resized.pixels() {
            assert_eq!(px, &[42, 128, 210, 255]);
        }
    }

    #[test]
    fn single_axis_and_zero_dimension_resizes_are_handled_safely() {
        let img = RgbaImage::from_pixel(16, 12, [90, 140, 200, 255]);
        let h_only = img.resize_triangle(8, 12);
        assert_eq!(h_only.dimensions(), (8, 12));
        assert!(h_only.pixels().all(|px| px == [90, 140, 200, 255]));

        let v_only = img.resize_triangle(16, 6);
        assert_eq!(v_only.dimensions(), (16, 6));
        assert!(v_only.pixels().all(|px| px == [90, 140, 200, 255]));

        let zero = img.resize_triangle(0, 6);
        assert_eq!(zero.dimensions(), (0, 6));
        assert!(zero.as_bytes().is_empty());
    }

    #[test]
    fn decode_image_rejects_decompression_bomb_png_header() {
        // 构造声明 65535x65535 维度的极小 PNG 文件头，验证在分配像素缓冲前即被拦截。
        let mut fake_png = Vec::new();
        fake_png.extend_from_slice(PNG_SIGNATURE);
        fake_png.extend_from_slice(&13u32.to_be_bytes());
        let mut ihdr = Vec::with_capacity(17);
        ihdr.extend_from_slice(b"IHDR");
        ihdr.extend_from_slice(&65535u32.to_be_bytes());
        ihdr.extend_from_slice(&65535u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in &ihdr {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if (crc & 1) != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        crc = !crc;
        fake_png.extend_from_slice(&ihdr);
        fake_png.extend_from_slice(&crc.to_be_bytes());
        // 附带空 IDAT 块使 png::Decoder::read_info 完成头部解析，从而触发维度/上限校验。
        fake_png.extend_from_slice(&0u32.to_be_bytes());
        fake_png.extend_from_slice(b"IDAT");
        let mut idat_crc: u32 = 0xFFFF_FFFF;
        for &b in b"IDAT" {
            idat_crc ^= u32::from(b);
            for _ in 0..8 {
                idat_crc = if (idat_crc & 1) != 0 {
                    (idat_crc >> 1) ^ 0xEDB8_8320
                } else {
                    idat_crc >> 1
                };
            }
        }
        fake_png.extend_from_slice(&(!idat_crc).to_be_bytes());

        let err = decode_image(&fake_png).expect_err("oversized PNG header must be rejected");
        assert!(
            err.contains("exceed") || err.contains("limit") || err.contains("memory"),
            "expected dimension/limit error, got: {err}"
        );
    }

    #[test]
    fn vertical_triangle_resize_preserves_gradient_monotonicity() {
        let img = RgbaImage::from_fn(8, 16, |x, y| [(x * 20) as u8, (y * 16) as u8, 128, 255]);
        let resized = img.resize_triangle(8, 4);
        assert_eq!(resized.dimensions(), (8, 4));
        for x in 0..8 {
            let mut prev_g = 0u8;
            for y in 0..4 {
                let px = resized.get_pixel(x, y);
                assert_eq!(px[0], (x * 20) as u8);
                assert!(px[1] >= prev_g, "green gradient must stay monotonic");
                prev_g = px[1];
                assert_eq!(px[2], 128);
                assert_eq!(px[3], 255);
            }
        }
    }
}
