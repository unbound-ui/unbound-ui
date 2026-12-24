//! 零外部依赖的确定性 RGBA8 -> PNG 编码器（仅供 `MockWebViewHost` 截屏使用）。

use crate::error::{WebViewError, WebViewResult};
use crate::types::WebViewPreviewPng;

/// RFC 1951 未压缩存储块的最大载荷字节数。
const MAX_STORED_BLOCK_LEN: usize = 65_535;

/// 将紧凑排列的 RGBA8 像素缓冲区编码为标准 PNG 字节流。
///
/// 采用无压缩 zlib stored blocks，确保零第三方依赖、跨平台逐字节确定且可被任意标准 PNG 解码器解析。
pub(crate) fn encode_rgba8_to_png(
    width: u32,
    height: u32,
    rgba8: &[u8],
) -> WebViewResult<WebViewPreviewPng> {
    if width == 0 || height == 0 {
        return Err(WebViewError::CapturePreviewFailed {
            reason: String::from("cannot encode empty image dimensions"),
        });
    }

    let expected_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| WebViewError::CapturePreviewFailed {
            reason: String::from("image dimensions overflow buffer length"),
        })?;
    if rgba8.len() != expected_len {
        return Err(WebViewError::CapturePreviewFailed {
            reason: format!(
                "rgba8 buffer length mismatch: expected {expected_len}, got {}",
                rgba8.len()
            ),
        });
    }

    let row_bytes = (width as usize) * 4;
    let raw_len = (row_bytes + 1)
        .checked_mul(height as usize)
        .ok_or_else(|| WebViewError::CapturePreviewFailed {
            reason: String::from("scanline buffer length overflow"),
        })?;
    let mut raw_scanlines = Vec::with_capacity(raw_len);
    for row in 0..(height as usize) {
        // 每行前缀 1 字节滤波器类型（0 = None）。
        raw_scanlines.push(0);
        let start = row * row_bytes;
        raw_scanlines.extend_from_slice(&rgba8[start..start + row_bytes]);
    }

    let zlib_stream = wrap_zlib_stored(&raw_scanlines);

    let mut out = Vec::with_capacity(8 + 25 + 12 + zlib_stream.len() + 12);
    out.extend_from_slice(&WebViewPreviewPng::PNG_SIGNATURE);

    // IHDR: 8-bit RGBA (color_type = 6), compression = 0, filter = 0, interlace = 0.
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    ihdr[10] = 0;
    ihdr[11] = 0;
    ihdr[12] = 0;
    write_png_chunk(&mut out, *b"IHDR", &ihdr)?;
    write_png_chunk(&mut out, *b"IDAT", &zlib_stream)?;
    write_png_chunk(&mut out, *b"IEND", &[])?;

    Ok(WebViewPreviewPng {
        width,
        height,
        bytes: out,
    })
}

/// 将原始字节包装为符合 RFC 1950 + RFC 1951 的未压缩 zlib 数据流。
fn wrap_zlib_stored(data: &[u8]) -> Vec<u8> {
    let block_count = data.len().div_ceil(MAX_STORED_BLOCK_LEN).max(1);
    let mut out = Vec::with_capacity(2 + data.len() + block_count * 5 + 4);
    // Zlib 头部：CM=8 (deflate), CINFO=7 (32K window), FCHECK 使 (CMF*256 + FLG) % 31 == 0。
    out.push(0x78);
    out.push(0x01);

    if data.is_empty() {
        // 单个空的最终 stored block。
        out.push(0x01);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(!0u16).to_le_bytes());
    } else {
        let mut offset = 0usize;
        while offset < data.len() {
            let remaining = data.len() - offset;
            let chunk_len = remaining.min(MAX_STORED_BLOCK_LEN);
            let is_final = offset + chunk_len == data.len();
            out.push(u8::from(is_final));
            let len_u16 = u16::try_from(chunk_len).unwrap_or(u16::MAX);
            out.extend_from_slice(&len_u16.to_le_bytes());
            out.extend_from_slice(&(!len_u16).to_le_bytes());
            out.extend_from_slice(&data[offset..offset + chunk_len]);
            offset += chunk_len;
        }
    }

    let adler = adler32(data);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

/// 写入单个标准 PNG chunk（长度 + 类型 + 数据 + IEEE CRC-32）。
fn write_png_chunk(out: &mut Vec<u8>, chunk_type: [u8; 4], payload: &[u8]) -> WebViewResult<()> {
    let payload_len =
        u32::try_from(payload.len()).map_err(|_| WebViewError::CapturePreviewFailed {
            reason: String::from("png chunk payload exceeds u32::MAX"),
        })?;
    out.extend_from_slice(&payload_len.to_be_bytes());
    out.extend_from_slice(&chunk_type);
    out.extend_from_slice(payload);
    let crc = crc32(chunk_type, payload);
    out.extend_from_slice(&crc.to_be_bytes());
    Ok(())
}

/// 计算 Adler-32 校验和（RFC 1950，采用 5552 字节分块延迟取模减少热路径除法开销）。
fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    // 在 `u32` 不溢出前提下，单批次最多可累加 5552 字节再执行一次取模。
    const NMAX: usize = 5552;
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for chunk in data.chunks(NMAX) {
        for &byte in chunk {
            s1 += u32::from(byte);
            s2 += s1;
        }
        s1 %= MOD_ADLER;
        s2 %= MOD_ADLER;
    }
    (s2 << 16) | s1
}

/// 编译期生成的 256 项 IEEE 802.3 CRC-32 查找表（多项式 `0xEDB8_8320`）。
const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// 计算 PNG 规范使用的 IEEE 802.3 CRC-32（多项式 `0xEDB8_8320`，查表加速）。
pub(crate) fn crc32(chunk_type: [u8; 4], payload: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in chunk_type.iter().chain(payload.iter()) {
        let idx = ((crc ^ u32::from(byte)) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
    }
    !crc
}
