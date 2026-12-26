use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub const MAX_CLIPBOARD_BYTES: usize = 16 * 1024 * 1024;

pub const MAX_CLIPBOARD_IMAGE_DIMENSION: u32 = 8192;

pub const OPEN_CLIPBOARD_MAX_ATTEMPTS: usize = 5;

pub const OPEN_CLIPBOARD_RETRY_BACKOFF: Duration = Duration::from_millis(10);

pub const GNOME_COPIED_FILES_MIME: &str = "x-special/gnome-copied-files";

pub const KDE_CUT_SELECTION_MIME: &str = "application/x-kde-cutselection";

pub const IMAGE_PNG_MIME: &str = "image/png";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClipboardFileDropEffect {
    #[default]
    Copy,
    Move,
}

impl ClipboardFileDropEffect {
    #[must_use]
    pub const fn win32_drop_effect_mask(self) -> u32 {
        match self {
            Self::Copy => crate::ole_drag::DROPEFFECT_COPY_MASK,
            Self::Move => crate::ole_drag::DROPEFFECT_MOVE_MASK,
        }
    }

    #[must_use]
    pub const fn from_win32_drop_effect_mask(mask: u32) -> Option<Self> {
        if (mask & crate::ole_drag::DROPEFFECT_MOVE_MASK) != 0 {
            Some(Self::Move)
        } else if (mask & crate::ole_drag::DROPEFFECT_COPY_MASK) != 0 {
            Some(Self::Copy)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn gnome_action_name(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "cut",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipboardPasteCompletedEvent {
    pub effect: ClipboardFileDropEffect,
    pub is_paste_succeeded: bool,
    pub sequence_number: u64,
}

pub type ClipboardPasteCallback = Arc<dyn Fn(ClipboardPasteCompletedEvent) + Send + Sync>;

static PASTE_COMPLETED_CALLBACK: OnceLock<Mutex<Option<ClipboardPasteCallback>>> = OnceLock::new();

pub fn register_clipboard_paste_completed_callback(callback: Option<ClipboardPasteCallback>) {
    let lock = PASTE_COMPLETED_CALLBACK.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        *guard = callback;
    }
}

pub(crate) fn notify_clipboard_paste_completed(event: ClipboardPasteCompletedEvent) {
    let lock = PASTE_COMPLETED_CALLBACK.get_or_init(|| Mutex::new(None));
    let cb = lock.lock().ok().and_then(|g| g.clone());
    if let Some(callback) = cb {
        callback(event);
    }
}

#[must_use]
pub fn normalize_win32_cf_hdrop_path(raw: &str) -> String {
    let (prefix_unc, body) = if let Some(rest) = strip_prefix_ascii_case(raw, r"\\?\UNC\") {
        (true, rest)
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        (false, rest)
    } else {
        (false, raw)
    };
    let mut normalized = String::with_capacity(body.len() + if prefix_unc { 2 } else { 0 });
    if prefix_unc {
        normalized.push_str(r"\\");
    }
    if body.contains('/') {
        for ch in body.chars() {
            normalized.push(if ch == '/' { '\\' } else { ch });
        }
    } else {
        normalized.push_str(body);
    }
    while normalized.ends_with('\\') {
        let bytes = normalized.as_bytes();
        let is_drive_root = bytes.len() == 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\';
        let is_unc_root = normalized == r"\\";
        if is_drive_root || is_unc_root || normalized.len() <= 1 {
            break;
        }
        normalized.pop();
    }
    normalized
}

fn strip_prefix_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        s.get(prefix.len()..)
    } else {
        None
    }
}

pub fn build_canonical_cf_hdrop_payload(paths: &[PathBuf]) -> Result<Vec<u8>, ClipboardError> {
    if paths.is_empty() {
        return Err(ClipboardError::Os);
    }
    let mut normalized_paths = Vec::with_capacity(paths.len());
    for path in paths {
        let raw = path.to_string_lossy();
        let norm = normalize_win32_cf_hdrop_path(&raw);
        if norm.is_empty() || norm.contains('\0') {
            return Err(ClipboardError::Os);
        }
        normalized_paths.push(PathBuf::from(norm));
    }
    crate::ole_drag::build_cf_hdrop_payload(&normalized_paths).map_err(|_| ClipboardError::Os)
}

#[must_use]
pub fn encode_gnome_copied_files(paths: &[PathBuf], effect: ClipboardFileDropEffect) -> String {
    let uri_list = crate::linux_dnd::encode_uri_list(paths);
    let mut out = String::with_capacity(uri_list.len() + 8);
    out.push_str(effect.gnome_action_name());
    for line in uri_list.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            out.push('\n');
            out.push_str(trimmed);
        }
    }
    out
}

#[must_use]
pub fn decode_gnome_copied_files(raw: &str) -> Option<(ClipboardFileDropEffect, Vec<PathBuf>)> {
    if raw.len() > MAX_CLIPBOARD_BYTES {
        return None;
    }
    let cleaned = raw.trim_end_matches('\0');
    let (header_raw, rest) = match cleaned.split_once('\n') {
        Some((head, tail)) => (head, tail),
        None => (cleaned, ""),
    };
    let header = header_raw.trim();
    let effect = match header {
        "copy" => ClipboardFileDropEffect::Copy,
        "cut" => ClipboardFileDropEffect::Move,
        _ => return None,
    };
    let paths = crate::linux_dnd::decode_uri_list(rest);
    Some((effect, paths))
}

#[must_use]
pub const fn encode_kde_cut_selection(effect: ClipboardFileDropEffect) -> &'static str {
    match effect {
        ClipboardFileDropEffect::Move => "1",
        ClipboardFileDropEffect::Copy => "0",
    }
}

#[must_use]
pub fn decode_kde_cut_selection(raw: &[u8]) -> Option<ClipboardFileDropEffect> {
    let first = raw
        .iter()
        .copied()
        .find(|b| !b.is_ascii_whitespace() && *b != 0)?;
    match first {
        b'1' => Some(ClipboardFileDropEffect::Move),
        b'0' => Some(ClipboardFileDropEffect::Copy),
        _ => None,
    }
}

#[must_use]
pub fn decode_linux_clipboard_files(
    gnome_copied_files: Option<&str>,
    uri_list: Option<&str>,
    kde_cut_selection: Option<&[u8]>,
) -> (Vec<PathBuf>, Option<ClipboardFileDropEffect>) {
    if let Some(gnome) = gnome_copied_files {
        if let Some((effect, paths)) = decode_gnome_copied_files(gnome) {
            if !paths.is_empty() {
                return (paths, Some(effect));
            }
        }
    }
    if let Some(uris) = uri_list {
        let paths = crate::linux_dnd::decode_uri_list(uris);
        if !paths.is_empty() {
            let effect = kde_cut_selection
                .and_then(decode_kde_cut_selection)
                .unwrap_or(ClipboardFileDropEffect::Copy);
            return (paths, Some(effect));
        }
    }
    (Vec::new(), None)
}

pub fn encode_rgba_to_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, ClipboardError> {
    validate_image_dimensions(width, height, rgba.len())?;
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|_| ClipboardError::Os)?;
        writer
            .write_image_data(rgba)
            .map_err(|_| ClipboardError::Os)?;
    }
    if out.len() > MAX_CLIPBOARD_BYTES {
        return Err(ClipboardError::TooLarge {
            bytes: out.len(),
            limit: MAX_CLIPBOARD_BYTES,
        });
    }
    Ok(out)
}

pub fn decode_png_to_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), ClipboardError> {
    if bytes.is_empty() {
        return Err(ClipboardError::Os);
    }
    if bytes.len() > MAX_CLIPBOARD_BYTES {
        return Err(ClipboardError::TooLarge {
            bytes: bytes.len(),
            limit: MAX_CLIPBOARD_BYTES,
        });
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| ClipboardError::Os)?;
    let info = reader.info();
    if info.width == 0
        || info.height == 0
        || info.width > MAX_CLIPBOARD_IMAGE_DIMENSION
        || info.height > MAX_CLIPBOARD_IMAGE_DIMENSION
    {
        return Err(ClipboardError::Os);
    }
    let buf_size = reader.output_buffer_size().ok_or(ClipboardError::Os)?;
    let mut raw = vec![0u8; buf_size];
    let frame = reader
        .next_frame(&mut raw)
        .map_err(|_| ClipboardError::Os)?;
    let width = frame.width;
    let height = frame.height;
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or(ClipboardError::Os)?;
    let frame_bytes = frame.buffer_size();
    let rgba = match frame.color_type {
        png::ColorType::Rgba => {
            let needed = pixel_count.checked_mul(4).ok_or(ClipboardError::Os)?;
            if frame_bytes < needed || raw.len() < needed {
                return Err(ClipboardError::Os);
            }
            raw.truncate(needed);
            raw
        }
        png::ColorType::Rgb => {
            let src = &raw[..frame_bytes];
            if src.len() < pixel_count.saturating_mul(3) {
                return Err(ClipboardError::Os);
            }
            let mut out = Vec::with_capacity(pixel_count * 4);
            for chunk in src[..pixel_count * 3].chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let src = &raw[..frame_bytes];
            if src.len() < pixel_count.saturating_mul(2) {
                return Err(ClipboardError::Os);
            }
            let mut out = Vec::with_capacity(pixel_count * 4);
            for chunk in src[..pixel_count * 2].chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let src = &raw[..frame_bytes];
            if src.len() < pixel_count {
                return Err(ClipboardError::Os);
            }
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &g in &src[..pixel_count] {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => return Err(ClipboardError::Os),
    };
    Ok((width, height, rgba))
}

pub fn encode_rgba_to_bottom_up_dib(
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<Vec<u8>, ClipboardError> {
    validate_image_dimensions(width, height, rgba.len())?;
    let header_size = 40usize;
    let row_bytes = (width as usize).checked_mul(4).ok_or(ClipboardError::Os)?;
    let image_size = row_bytes
        .checked_mul(height as usize)
        .ok_or(ClipboardError::Os)?;
    let total_size = header_size
        .checked_add(image_size)
        .ok_or(ClipboardError::Os)?;
    let mut out = Vec::with_capacity(total_size);

    out.extend_from_slice(&(header_size as u32).to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(image_size as u32).to_le_bytes());
    out.extend_from_slice(&3780i32.to_le_bytes());
    out.extend_from_slice(&3780i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    for y in (0..height as usize).rev() {
        let src_row = &rgba[y * row_bytes..(y + 1) * row_bytes];
        for px in src_row.chunks_exact(4) {
            out.push(px[2]);
            out.push(px[1]);
            out.push(px[0]);
            out.push(px[3]);
        }
    }
    Ok(out)
}

pub fn decode_dib_to_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), ClipboardError> {
    const BI_RGB_VAL: u32 = 0;
    const BI_BITFIELDS_VAL: u32 = 3;
    const BI_ALPHABITFIELDS_VAL: u32 = 6;

    if bytes.len() < 40 {
        return Err(ClipboardError::Os);
    }
    let bi_size = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if bi_size < 40 || bi_size > bytes.len() {
        return Err(ClipboardError::Os);
    }
    let bi_width = i32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let bi_height = i32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let bi_bit_count = u16::from_le_bytes([bytes[14], bytes[15]]);
    let bi_compression = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let bi_clr_used = u32::from_le_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]) as usize;

    if bi_width <= 0 || bi_height == 0 || bi_height == i32::MIN {
        return Err(ClipboardError::Os);
    }
    let width = bi_width as u32;
    let height = bi_height.unsigned_abs();
    if width > MAX_CLIPBOARD_IMAGE_DIMENSION || height > MAX_CLIPBOARD_IMAGE_DIMENSION {
        return Err(ClipboardError::Os);
    }
    if bi_bit_count != 24 && bi_bit_count != 32 {
        return Err(ClipboardError::Os);
    }
    if bi_compression != BI_RGB_VAL
        && bi_compression != BI_BITFIELDS_VAL
        && bi_compression != BI_ALPHABITFIELDS_VAL
    {
        return Err(ClipboardError::Os);
    }

    let (masks, extra_mask_bytes): (Option<(u32, u32, u32, u32)>, usize) =
        if bi_compression == BI_BITFIELDS_VAL || bi_compression == BI_ALPHABITFIELDS_VAL {
            if bi_bit_count != 32 {
                return Err(ClipboardError::Os);
            }
            if bi_size >= 56 {
                let r = read_u32_le(bytes, 40)?;
                let g = read_u32_le(bytes, 44)?;
                let b = read_u32_le(bytes, 48)?;
                let a = read_u32_le(bytes, 52)?;
                (Some((r, g, b, a)), 0)
            } else {
                let mask_count = if bi_compression == BI_ALPHABITFIELDS_VAL {
                    4
                } else {
                    3
                };
                let needed = bi_size
                    .checked_add(mask_count * 4)
                    .ok_or(ClipboardError::Os)?;
                if needed > bytes.len() {
                    return Err(ClipboardError::Os);
                }
                let r = read_u32_le(bytes, bi_size)?;
                let g = read_u32_le(bytes, bi_size + 4)?;
                let b = read_u32_le(bytes, bi_size + 8)?;
                let a = if mask_count == 4 {
                    read_u32_le(bytes, bi_size + 12)?
                } else {
                    0
                };
                (Some((r, g, b, a)), mask_count * 4)
            }
        } else {
            (None, 0)
        };

    let palette_bytes = bi_clr_used.checked_mul(4).ok_or(ClipboardError::Os)?;
    let pixel_offset = bi_size
        .checked_add(extra_mask_bytes)
        .and_then(|v| v.checked_add(palette_bytes))
        .ok_or(ClipboardError::Os)?;

    let row_bits = (width as usize)
        .checked_mul(usize::from(bi_bit_count))
        .ok_or(ClipboardError::Os)?;
    let row_stride = ((row_bits.checked_add(31).ok_or(ClipboardError::Os)?) & !31) / 8;
    let needed_pixel_bytes = row_stride
        .checked_mul(height as usize)
        .ok_or(ClipboardError::Os)?;
    let end_offset = pixel_offset
        .checked_add(needed_pixel_bytes)
        .ok_or(ClipboardError::Os)?;
    if end_offset > bytes.len() {
        return Err(ClipboardError::Os);
    }

    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or(ClipboardError::Os)?;
    let mut rgba = vec![0u8; pixel_count.checked_mul(4).ok_or(ClipboardError::Os)?];
    let is_top_down = bi_height < 0;
    let mut any_nonzero_alpha = false;
    let has_alpha_channel = bi_bit_count == 32 && masks.is_none_or(|(_, _, _, a_mask)| a_mask != 0);

    for y in 0..height as usize {
        let src_y = if is_top_down {
            y
        } else {
            height as usize - 1 - y
        };
        let src_row_start = pixel_offset + src_y * row_stride;
        let dst_row_start = y * (width as usize) * 4;

        if bi_bit_count == 32 {
            if let Some((r_mask, g_mask, b_mask, a_mask)) = masks {
                for x in 0..width as usize {
                    let word = read_u32_le(bytes, src_row_start + x * 4)?;
                    let r = extract_masked_channel(word, r_mask);
                    let g = extract_masked_channel(word, g_mask);
                    let b = extract_masked_channel(word, b_mask);
                    let a = if a_mask != 0 {
                        extract_masked_channel(word, a_mask)
                    } else {
                        255
                    };
                    if a != 0 {
                        any_nonzero_alpha = true;
                    }
                    let dst = dst_row_start + x * 4;
                    rgba[dst] = r;
                    rgba[dst + 1] = g;
                    rgba[dst + 2] = b;
                    rgba[dst + 3] = a;
                }
            } else {
                for x in 0..width as usize {
                    let base = src_row_start + x * 4;
                    let b = bytes[base];
                    let g = bytes[base + 1];
                    let r = bytes[base + 2];
                    let a = bytes[base + 3];
                    if a != 0 {
                        any_nonzero_alpha = true;
                    }
                    let dst = dst_row_start + x * 4;
                    rgba[dst] = r;
                    rgba[dst + 1] = g;
                    rgba[dst + 2] = b;
                    rgba[dst + 3] = a;
                }
            }
        } else {
            for x in 0..width as usize {
                let base = src_row_start + x * 3;
                let b = bytes[base];
                let g = bytes[base + 1];
                let r = bytes[base + 2];
                let dst = dst_row_start + x * 4;
                rgba[dst] = r;
                rgba[dst + 1] = g;
                rgba[dst + 2] = b;
                rgba[dst + 3] = 255;
            }
        }
    }

    if has_alpha_channel && !any_nonzero_alpha {
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }

    Ok((width, height, rgba))
}

fn validate_image_dimensions(
    width: u32,
    height: u32,
    byte_len: usize,
) -> Result<(), ClipboardError> {
    if width == 0
        || height == 0
        || width > MAX_CLIPBOARD_IMAGE_DIMENSION
        || height > MAX_CLIPBOARD_IMAGE_DIMENSION
    {
        return Err(ClipboardError::Os);
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|v| v.checked_mul(4))
        .ok_or(ClipboardError::Os)?;
    if byte_len != expected {
        return Err(ClipboardError::Os);
    }
    Ok(())
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, ClipboardError> {
    let slice = bytes
        .get(offset..offset.checked_add(4).ok_or(ClipboardError::Os)?)
        .ok_or(ClipboardError::Os)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn extract_masked_channel(word: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_val = mask >> shift;
    if max_val == 0 {
        return 0;
    }
    let raw = (word & mask) >> shift;
    if max_val == 255 {
        raw as u8
    } else {
        ((u64::from(raw) * 255 + u64::from(max_val) / 2) / u64::from(max_val)) as u8
    }
}

#[cfg(any(windows, test))]
pub(crate) fn retry_open_clipboard<T, F>(
    max_attempts: usize,
    backoff: Duration,
    mut attempt: F,
) -> Result<T, ClipboardError>
where
    F: FnMut(usize) -> Result<T, ClipboardError>,
{
    let total = max_attempts.max(1);
    for idx in 0..total {
        match attempt(idx) {
            Ok(val) => return Ok(val),
            Err(ClipboardError::Unavailable) if idx + 1 < total => {
                if !backoff.is_zero() {
                    std::thread::sleep(backoff);
                }
            }
            Err(err) => return Err(err),
        }
    }
    Err(ClipboardError::Unavailable)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HeadlessClipboardState {
    text: Option<String>,
    image: Option<(u32, u32, Vec<u8>)>,
    paths: Vec<PathBuf>,
    effect: ClipboardFileDropEffect,
    injected_error: Option<ClipboardError>,
}

static HEADLESS_CLIPBOARD_LOOPBACK: OnceLock<Mutex<Option<HeadlessClipboardState>>> =
    OnceLock::new();

static CLIPBOARD_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[inline]
fn bump_clipboard_sequence() -> u64 {
    CLIPBOARD_SEQUENCE
        .fetch_add(1, Ordering::AcqRel)
        .saturating_add(1)
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
pub(crate) fn bump_clipboard_sequence_external() -> u64 {
    bump_clipboard_sequence()
}

pub fn set_headless_clipboard_loopback(enabled: bool) {
    let lock = HEADLESS_CLIPBOARD_LOOPBACK.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        if enabled {
            *guard = Some(HeadlessClipboardState::default());
        } else {
            *guard = None;
        }
    }
}

#[must_use]
pub fn is_headless_clipboard_loopback_enabled() -> bool {
    let lock = HEADLESS_CLIPBOARD_LOOPBACK.get_or_init(|| Mutex::new(None));
    lock.lock().ok().is_some_and(|guard| guard.is_some())
}

pub fn set_headless_clipboard_injected_error(error: Option<ClipboardError>) {
    let lock = HEADLESS_CLIPBOARD_LOOPBACK.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
        if let Some(state) = guard.as_mut() {
            state.injected_error = error;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardError {
    Unavailable,
    TooLarge { bytes: usize, limit: usize },
    Os,
}

impl core::fmt::Display for ClipboardError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("clipboard unavailable"),
            Self::TooLarge { bytes, limit } => {
                write!(formatter, "clipboard payload {bytes} exceeds {limit}")
            }
            Self::Os => formatter.write_str("clipboard operation failed"),
        }
    }
}

impl std::error::Error for ClipboardError {}

pub trait ClipboardProvider {
    fn read_text(&mut self) -> Result<Option<String>, ClipboardError>;

    fn write_text(&mut self, text: &str) -> Result<(), ClipboardError>;

    fn clear(&mut self) -> Result<(), ClipboardError>;

    fn read_image_rgba(&mut self) -> Result<Option<(u32, u32, Vec<u8>)>, ClipboardError> {
        Err(ClipboardError::Unavailable)
    }

    fn write_image_rgba(
        &mut self,
        _width: u32,
        _height: u32,
        _rgba: &[u8],
    ) -> Result<(), ClipboardError> {
        Err(ClipboardError::Unavailable)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryClipboard {
    text: Option<String>,
    image: Option<(u32, u32, Vec<u8>)>,
    files: Vec<PathBuf>,
    file_effect: ClipboardFileDropEffect,
    max_bytes: usize,
}

impl Default for MemoryClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryClipboard {
    #[must_use]
    pub fn new() -> Self {
        Self {
            text: None,
            image: None,
            files: Vec::new(),
            file_effect: ClipboardFileDropEffect::Copy,
            max_bytes: MAX_CLIPBOARD_BYTES,
        }
    }

    #[must_use]
    pub fn read_file_paths(&self) -> Vec<PathBuf> {
        self.files.clone()
    }

    pub fn write_file_paths(&mut self, paths: Vec<PathBuf>) {
        self.files = paths;
        self.file_effect = ClipboardFileDropEffect::Copy;
    }

    pub fn write_file_paths_with_effect(
        &mut self,
        paths: Vec<PathBuf>,
        effect: ClipboardFileDropEffect,
    ) {
        self.files = paths;
        self.file_effect = effect;
    }

    #[must_use]
    pub const fn read_file_drop_effect(&self) -> ClipboardFileDropEffect {
        self.file_effect
    }

    #[must_use]
    pub fn read_image_rgba(&self) -> Option<(u32, u32, Vec<u8>)> {
        self.image.clone()
    }

    pub fn write_image_rgba(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        self.image = Some((width, height, rgba));
    }

    #[must_use]
    pub fn with_limit(max_bytes: usize) -> Self {
        Self {
            text: None,
            image: None,
            files: Vec::new(),
            file_effect: ClipboardFileDropEffect::Copy,
            max_bytes,
        }
    }

    #[must_use]
    pub fn peek(&self) -> Option<&str> {
        self.text.as_deref()
    }
}

impl ClipboardProvider for MemoryClipboard {
    fn read_text(&mut self) -> Result<Option<String>, ClipboardError> {
        Ok(self.text.clone())
    }

    fn write_text(&mut self, text: &str) -> Result<(), ClipboardError> {
        if text.len() > self.max_bytes {
            return Err(ClipboardError::TooLarge {
                bytes: text.len(),
                limit: self.max_bytes,
            });
        }
        self.text = Some(text.to_owned());
        Ok(())
    }

    fn clear(&mut self) -> Result<(), ClipboardError> {
        self.text = None;
        Ok(())
    }

    fn read_image_rgba(&mut self) -> Result<Option<(u32, u32, Vec<u8>)>, ClipboardError> {
        Ok(self.image.clone())
    }

    fn write_image_rgba(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), ClipboardError> {
        validate_image_dimensions(width, height, rgba.len())?;
        if rgba.len() > self.max_bytes {
            return Err(ClipboardError::TooLarge {
                bytes: rgba.len(),
                limit: self.max_bytes,
            });
        }
        self.image = Some((width, height, rgba.to_vec()));
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemClipboard {
    max_bytes: usize,
}

impl SystemClipboard {
    #[must_use]
    pub fn new() -> Self {
        Self {
            max_bytes: MAX_CLIPBOARD_BYTES,
        }
    }

    #[must_use]
    pub const fn with_limit(max_bytes: usize) -> Self {
        Self { max_bytes }
    }

    fn effective_limit(&self) -> usize {
        if self.max_bytes == 0 {
            MAX_CLIPBOARD_BYTES
        } else {
            self.max_bytes
        }
    }

    #[must_use]
    pub fn sequence_number() -> u64 {
        if is_headless_clipboard_loopback_enabled() {
            return CLIPBOARD_SEQUENCE.load(Ordering::Acquire);
        }
        #[cfg(windows)]
        {
            win32::sequence_number()
        }
        #[cfg(not(windows))]
        {
            CLIPBOARD_SEQUENCE.load(Ordering::Acquire)
        }
    }

    pub fn clear() -> bool {
        if let Some(lock) = HEADLESS_CLIPBOARD_LOOPBACK.get() {
            if let Ok(mut guard) = lock.lock() {
                if let Some(loopback) = guard.as_mut() {
                    if loopback.injected_error.is_some() {
                        return false;
                    }
                    loopback.text = None;
                    loopback.image = None;
                    loopback.paths.clear();
                    loopback.effect = ClipboardFileDropEffect::Copy;
                    let _ = bump_clipboard_sequence();
                    return true;
                }
            }
        }
        #[cfg(windows)]
        {
            win32::clear()
        }
        #[cfg(not(windows))]
        {
            let _ = crate::wayland_logic::write_wayland_clipboard_text("");
            let _ = bump_clipboard_sequence();
            true
        }
    }

    pub fn flush_clipboard() -> Result<(), ClipboardError> {
        if let Some(lock) = HEADLESS_CLIPBOARD_LOOPBACK.get() {
            if let Ok(guard) = lock.lock() {
                if let Some(loopback) = guard.as_ref() {
                    if let Some(err) = loopback.injected_error {
                        return Err(err);
                    }
                    return Ok(());
                }
            }
        }
        #[cfg(windows)]
        {
            win32::flush_clipboard()
        }
        #[cfg(not(windows))]
        {
            Ok(())
        }
    }

    pub fn read_files_with_effect(
        &self,
    ) -> Result<(Vec<PathBuf>, Option<ClipboardFileDropEffect>), ClipboardError> {
        if let Some(lock) = HEADLESS_CLIPBOARD_LOOPBACK.get() {
            if let Ok(guard) = lock.lock() {
                if let Some(loopback) = guard.as_ref() {
                    if let Some(err) = loopback.injected_error {
                        return Err(err);
                    }
                    let effect = (!loopback.paths.is_empty()).then_some(loopback.effect);
                    return Ok((loopback.paths.clone(), effect));
                }
            }
        }
        #[cfg(windows)]
        {
            win32::read_files_with_effect()
        }
        #[cfg(not(windows))]
        {
            Ok(
                crate::wayland_logic::read_wayland_clipboard_files_with_effect()
                    .unwrap_or_else(|| (Vec::new(), None)),
            )
        }
    }

    pub fn read_file_paths(&self) -> Result<Vec<PathBuf>, ClipboardError> {
        let (paths, _) = self.read_files_with_effect()?;
        Ok(paths)
    }

    pub fn read_file_drop_effect(&self) -> Result<Option<ClipboardFileDropEffect>, ClipboardError> {
        if let Some(lock) = HEADLESS_CLIPBOARD_LOOPBACK.get() {
            if let Ok(guard) = lock.lock() {
                if let Some(loopback) = guard.as_ref() {
                    if let Some(err) = loopback.injected_error {
                        return Err(err);
                    }
                    return Ok((!loopback.paths.is_empty()).then_some(loopback.effect));
                }
            }
        }
        #[cfg(windows)]
        {
            win32::read_preferred_drop_effect()
        }
        #[cfg(not(windows))]
        {
            Ok(crate::wayland_logic::read_wayland_clipboard_file_drop_effect())
        }
    }

    pub fn write_file_paths(
        &self,
        paths: &[PathBuf],
        effect: ClipboardFileDropEffect,
    ) -> Result<(), ClipboardError> {
        let hdrop_payload = build_canonical_cf_hdrop_payload(paths)?;
        let limit = self.effective_limit();
        if hdrop_payload.len() > limit {
            return Err(ClipboardError::TooLarge {
                bytes: hdrop_payload.len(),
                limit,
            });
        }
        if let Some(lock) = HEADLESS_CLIPBOARD_LOOPBACK.get() {
            if let Ok(mut guard) = lock.lock() {
                if let Some(loopback) = guard.as_mut() {
                    if let Some(err) = loopback.injected_error {
                        return Err(err);
                    }
                    loopback.paths = paths.to_vec();
                    loopback.effect = effect;
                    let _ = bump_clipboard_sequence();
                    return Ok(());
                }
            }
        }
        #[cfg(windows)]
        {
            win32::write_files_ole(hdrop_payload, effect)
        }
        #[cfg(not(windows))]
        {
            let uri_list = crate::linux_dnd::encode_uri_list(paths);
            let gnome_payload = encode_gnome_copied_files(paths, effect);
            if uri_list.len() > limit || gnome_payload.len() > limit {
                return Err(ClipboardError::TooLarge {
                    bytes: uri_list.len().max(gnome_payload.len()),
                    limit,
                });
            }
            if crate::wayland_logic::write_wayland_clipboard_file_paths(
                paths,
                effect,
                &uri_list,
                &gnome_payload,
            ) {
                let _ = bump_clipboard_sequence();
                Ok(())
            } else {
                Err(ClipboardError::Unavailable)
            }
        }
    }

    pub fn write_performed_drop_effect(
        &self,
        effect: ClipboardFileDropEffect,
        paste_succeeded: bool,
    ) -> Result<(), ClipboardError> {
        let loopback_outcome = HEADLESS_CLIPBOARD_LOOPBACK.get().and_then(|lock| {
            let guard = lock.lock().ok()?;
            guard.as_ref().map(|loopback| loopback.injected_error)
        });
        if let Some(injected_err) = loopback_outcome {
            if let Some(err) = injected_err {
                return Err(err);
            }
            let seq = Self::sequence_number();
            notify_clipboard_paste_completed(ClipboardPasteCompletedEvent {
                effect,
                is_paste_succeeded: paste_succeeded,
                sequence_number: seq,
            });
            return Ok(());
        }
        #[cfg(windows)]
        {
            win32::write_performed_drop_effect(effect, paste_succeeded)
        }
        #[cfg(not(windows))]
        {
            let _ = (effect, paste_succeeded);
            Ok(())
        }
    }

    pub fn read_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>, ClipboardError> {
        if let Some(lock) = HEADLESS_CLIPBOARD_LOOPBACK.get() {
            if let Ok(guard) = lock.lock() {
                if let Some(loopback) = guard.as_ref() {
                    if let Some(err) = loopback.injected_error {
                        return Err(err);
                    }
                    return Ok(loopback.image.clone());
                }
            }
        }
        #[cfg(windows)]
        {
            win32::read_image()
        }
        #[cfg(not(windows))]
        {
            let Some(png_bytes) = crate::wayland_logic::read_wayland_clipboard_image_png() else {
                return Ok(None);
            };
            decode_png_to_rgba(&png_bytes).map(Some)
        }
    }

    pub fn write_image_rgba(
        &self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), ClipboardError> {
        validate_image_dimensions(width, height, rgba.len())?;
        if let Some(lock) = HEADLESS_CLIPBOARD_LOOPBACK.get() {
            if let Ok(mut guard) = lock.lock() {
                if let Some(loopback) = guard.as_mut() {
                    if let Some(err) = loopback.injected_error {
                        return Err(err);
                    }
                    let limit = self.effective_limit();
                    if rgba.len() > limit {
                        return Err(ClipboardError::TooLarge {
                            bytes: rgba.len(),
                            limit,
                        });
                    }
                    loopback.image = Some((width, height, rgba.to_vec()));
                    let _ = bump_clipboard_sequence();
                    return Ok(());
                }
            }
        }
        #[cfg(windows)]
        {
            win32::write_image(width, height, rgba)
        }
        #[cfg(not(windows))]
        {
            let png_bytes = encode_rgba_to_png(width, height, rgba)?;
            if crate::wayland_logic::write_wayland_clipboard_image_png(&png_bytes) {
                let _ = bump_clipboard_sequence();
                Ok(())
            } else {
                Err(ClipboardError::Unavailable)
            }
        }
    }
}

#[cfg(any(windows, test))]
pub(crate) fn decode_utf16_with_utf8_limit(
    raw_units: &[u16],
    max_bytes: usize,
) -> Result<Option<String>, ClipboardError> {
    let nul_pos = raw_units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(raw_units.len());
    let units = &raw_units[..nul_pos];
    if units.is_empty() {
        return Ok(None);
    }
    if units.len() > max_bytes {
        return Err(ClipboardError::TooLarge {
            bytes: units.len(),
            limit: max_bytes,
        });
    }
    let mut utf8_bytes = 0usize;
    for decoded in char::decode_utf16(units.iter().copied()) {
        let ch = decoded.unwrap_or(char::REPLACEMENT_CHARACTER);
        utf8_bytes = utf8_bytes.saturating_add(ch.len_utf8());
        if utf8_bytes > max_bytes {
            return Err(ClipboardError::TooLarge {
                bytes: utf8_bytes,
                limit: max_bytes,
            });
        }
    }
    let mut out = String::with_capacity(utf8_bytes);
    for decoded in char::decode_utf16(units.iter().copied()) {
        out.push(decoded.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    Ok(Some(out))
}

#[cfg(windows)]
mod win32 {

    use core::ffi::c_void;
    use core::mem::ManuallyDrop;
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock, mpsc};

    use ::windows::Win32::Foundation::{
        DATA_S_SAMEFORMATETC, DV_E_FORMATETC, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, GlobalFree,
        HANDLE, HGLOBAL, HINSTANCE, HWND, LPARAM, LRESULT, OLE_E_ADVISENOTSUPPORTED, S_OK, WPARAM,
    };
    use ::windows::Win32::System::Com::{
        DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl,
        IEnumFORMATETC, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
    };
    use ::windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber,
        IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use ::windows::Win32::System::Memory::{
        GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
    };
    use ::windows::Win32::System::Ole::{
        OleFlushClipboard, OleGetClipboard, OleInitialize, OleSetClipboard, OleUninitialize,
        ReleaseStgMedium,
    };
    use ::windows::Win32::UI::Shell::{DragQueryFileW, HDROP, SHCreateStdEnumFmtEtc};
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG,
        PostMessageW, RegisterClassExW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
        WNDCLASSEXW,
    };
    use ::windows::core::{BOOL, Error, HRESULT, Ref, implement, w};

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;
    const CF_DIBV5: u32 = 17;
    const WM_CLIPBOARD_STA_CMD: u32 = WM_APP + 0x41;

    struct ClipboardOpenGuard;

    impl ClipboardOpenGuard {
        fn acquire() -> Result<Self, super::ClipboardError> {
            super::retry_open_clipboard(
                super::OPEN_CLIPBOARD_MAX_ATTEMPTS,
                super::OPEN_CLIPBOARD_RETRY_BACKOFF,
                |_| {
                    if unsafe { OpenClipboard(None) }.is_ok() {
                        Ok(Self)
                    } else {
                        Err(super::ClipboardError::Unavailable)
                    }
                },
            )
        }
    }

    impl Drop for ClipboardOpenGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }

    fn alloc_hglobal_bytes(bytes: &[u8]) -> Result<HGLOBAL, super::ClipboardError> {
        unsafe {
            let mem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len())
                .map_err(|_| super::ClipboardError::Os)?;
            let dst = GlobalLock(mem).cast::<u8>();
            if dst.is_null() {
                let _ = GlobalFree(Some(mem));
                return Err(super::ClipboardError::Os);
            }
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
            let _ = GlobalUnlock(mem);
            Ok(mem)
        }
    }

    fn read_hglobal_bytes(
        handle: HANDLE,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, super::ClipboardError> {
        if handle.is_invalid() {
            return Ok(None);
        }
        unsafe {
            let hglobal = HGLOBAL(handle.0);
            let size = GlobalSize(hglobal);
            if size == 0 {
                return Ok(None);
            }
            if size > max_bytes {
                return Err(super::ClipboardError::TooLarge {
                    bytes: size,
                    limit: max_bytes,
                });
            }
            let ptr = GlobalLock(hglobal).cast::<u8>();
            if ptr.is_null() {
                return Err(super::ClipboardError::Os);
            }
            let slice = core::slice::from_raw_parts(ptr, size);
            let out = slice.to_vec();
            let _ = GlobalUnlock(hglobal);
            Ok(Some(out))
        }
    }

    pub(super) fn sequence_number() -> u64 {
        u64::from(unsafe { GetClipboardSequenceNumber() })
    }

    pub(super) fn clear() -> bool {
        let Ok(_guard) = ClipboardOpenGuard::acquire() else {
            return false;
        };
        unsafe { EmptyClipboard().is_ok() }
    }

    pub(super) fn read(max_bytes: usize) -> Result<Option<String>, super::ClipboardError> {
        let _guard = ClipboardOpenGuard::acquire()?;
        unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
                return Ok(None);
            }
            let Ok(handle) = GetClipboardData(CF_UNICODETEXT) else {
                return Ok(None);
            };
            if handle.is_invalid() {
                return Ok(None);
            }
            let hglobal = HGLOBAL(handle.0);
            let max_units = GlobalSize(hglobal) / core::mem::size_of::<u16>();
            let pointer = GlobalLock(hglobal).cast::<u16>();
            if pointer.is_null() {
                return Err(super::ClipboardError::Os);
            }
            let scan_limit = max_units.min(max_bytes.saturating_add(1));
            let mut units = 0usize;
            while units < scan_limit && *pointer.add(units) != 0 {
                units += 1;
            }
            let slice = core::slice::from_raw_parts(pointer, units);
            let decoded = super::decode_utf16_with_utf8_limit(slice, max_bytes);
            let _ = GlobalUnlock(hglobal);
            decoded
        }
    }

    pub(super) fn write(text: &str, max_bytes: usize) -> Result<(), super::ClipboardError> {
        if text.len() > max_bytes {
            return Err(super::ClipboardError::TooLarge {
                bytes: text.len(),
                limit: max_bytes,
            });
        }
        let wide: Vec<u16> = text.encode_utf16().chain(core::iter::once(0)).collect();
        let bytes = core::mem::size_of_val(wide.as_slice());
        let _guard = ClipboardOpenGuard::acquire()?;
        unsafe {
            if EmptyClipboard().is_err() {
                return Err(super::ClipboardError::Os);
            }
            let memory =
                GlobalAlloc(GMEM_MOVEABLE, bytes).map_err(|_| super::ClipboardError::Os)?;
            let destination = GlobalLock(memory).cast::<u16>();
            if destination.is_null() {
                let _ = GlobalFree(Some(memory));
                return Err(super::ClipboardError::Os);
            }
            core::ptr::copy_nonoverlapping(wide.as_ptr(), destination, wide.len());
            let _ = GlobalUnlock(memory);
            if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))).is_err() {
                let _ = GlobalFree(Some(memory));
                return Err(super::ClipboardError::Os);
            }
        }
        Ok(())
    }

    unsafe fn read_files_locked() -> Vec<PathBuf> {
        unsafe {
            if IsClipboardFormatAvailable(CF_HDROP).is_err() {
                return Vec::new();
            }
            let Ok(handle) = GetClipboardData(CF_HDROP) else {
                return Vec::new();
            };
            if handle.is_invalid() {
                return Vec::new();
            }
            let hdrop = HDROP(handle.0);
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            let mut out = Vec::new();
            let mut buffer = vec![0u16; 1024];
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None) as usize;
                if len >= buffer.len() {
                    buffer.resize(len + 1, 0);
                }
                let copied = DragQueryFileW(hdrop, i, Some(&mut buffer)) as usize;
                if copied > 0 {
                    let path_str = String::from_utf16_lossy(&buffer[..copied]);
                    out.push(PathBuf::from(path_str));
                }
            }
            out
        }
    }

    unsafe fn read_preferred_drop_effect_locked()
    -> Result<Option<super::ClipboardFileDropEffect>, super::ClipboardError> {
        unsafe {
            let format = RegisterClipboardFormatW(w!("Preferred DropEffect"));
            if format == 0 || IsClipboardFormatAvailable(format).is_err() {
                return Ok(None);
            }
            let Ok(handle) = GetClipboardData(format) else {
                return Ok(None);
            };
            if handle.is_invalid() {
                return Ok(None);
            }
            let hglobal = HGLOBAL(handle.0);
            if GlobalSize(hglobal) < core::mem::size_of::<u32>() {
                return Ok(None);
            }
            let pointer = GlobalLock(hglobal).cast::<u8>();
            if pointer.is_null() {
                return Err(super::ClipboardError::Os);
            }
            let mut raw = [0u8; 4];
            core::ptr::copy_nonoverlapping(pointer, raw.as_mut_ptr(), 4);
            let _ = GlobalUnlock(hglobal);
            let mask = u32::from_le_bytes(raw);
            Ok(super::ClipboardFileDropEffect::from_win32_drop_effect_mask(
                mask,
            ))
        }
    }

    pub(super) fn read_files_with_effect()
    -> Result<(Vec<PathBuf>, Option<super::ClipboardFileDropEffect>), super::ClipboardError> {
        let _guard = ClipboardOpenGuard::acquire()?;
        let paths = unsafe { read_files_locked() };
        if paths.is_empty() {
            return Ok((paths, None));
        }
        let effect = unsafe { read_preferred_drop_effect_locked()? };
        Ok((paths, effect))
    }

    pub(super) fn read_preferred_drop_effect()
    -> Result<Option<super::ClipboardFileDropEffect>, super::ClipboardError> {
        let _guard = ClipboardOpenGuard::acquire()?;
        unsafe { read_preferred_drop_effect_locked() }
    }

    pub(super) fn read_image() -> Result<Option<(u32, u32, Vec<u8>)>, super::ClipboardError> {
        let _guard = ClipboardOpenGuard::acquire()?;
        unsafe {
            let png_fmt = RegisterClipboardFormatW(w!("PNG"));
            if png_fmt != 0 && IsClipboardFormatAvailable(png_fmt).is_ok() {
                if let Ok(handle) = GetClipboardData(png_fmt) {
                    if let Some(bytes) = read_hglobal_bytes(handle, super::MAX_CLIPBOARD_BYTES)? {
                        if let Ok(img) = super::decode_png_to_rgba(&bytes) {
                            return Ok(Some(img));
                        }
                    }
                }
            }
            if IsClipboardFormatAvailable(CF_DIBV5).is_ok() {
                if let Ok(handle) = GetClipboardData(CF_DIBV5) {
                    if let Some(bytes) = read_hglobal_bytes(handle, super::MAX_CLIPBOARD_BYTES * 4)?
                    {
                        if let Ok(img) = super::decode_dib_to_rgba(&bytes) {
                            return Ok(Some(img));
                        }
                    }
                }
            }
            if IsClipboardFormatAvailable(CF_DIB).is_ok() {
                if let Ok(handle) = GetClipboardData(CF_DIB) {
                    if let Some(bytes) = read_hglobal_bytes(handle, super::MAX_CLIPBOARD_BYTES * 4)?
                    {
                        if let Ok(img) = super::decode_dib_to_rgba(&bytes) {
                            return Ok(Some(img));
                        }
                    }
                }
            }
        }
        Ok(None)
    }

    pub(super) fn write_image(
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), super::ClipboardError> {
        let png_bytes = super::encode_rgba_to_png(width, height, rgba)?;
        let dib_bytes = super::encode_rgba_to_bottom_up_dib(width, height, rgba)?;

        let _guard = ClipboardOpenGuard::acquire()?;
        unsafe {
            if EmptyClipboard().is_err() {
                return Err(super::ClipboardError::Os);
            }
            let png_fmt = RegisterClipboardFormatW(w!("PNG"));
            if png_fmt != 0 {
                let png_mem = alloc_hglobal_bytes(&png_bytes)?;
                if SetClipboardData(png_fmt, Some(HANDLE(png_mem.0))).is_err() {
                    let _ = GlobalFree(Some(png_mem));
                    return Err(super::ClipboardError::Os);
                }
            }
            let dib_mem = alloc_hglobal_bytes(&dib_bytes)?;
            if SetClipboardData(CF_DIB, Some(HANDLE(dib_mem.0))).is_err() {
                let _ = GlobalFree(Some(dib_mem));
                return Err(super::ClipboardError::Os);
            }
        }
        Ok(())
    }

    #[implement(IDataObject)]
    struct ClipboardFileDataObject {
        hdrop_payload: Vec<u8>,
        preferred_effect_bytes: [u8; 4],
        cf_preferred_drop_effect: u16,
        cf_paste_succeeded: u16,
        cf_performed_drop_effect: u16,
        cf_logical_performed_drop_effect: u16,
    }

    impl ClipboardFileDataObject {
        fn new(hdrop_payload: Vec<u8>, effect: super::ClipboardFileDropEffect) -> Self {
            let cf_preferred_drop_effect =
                unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) } as u16;
            let cf_paste_succeeded =
                unsafe { RegisterClipboardFormatW(w!("Paste Succeeded")) } as u16;
            let cf_performed_drop_effect =
                unsafe { RegisterClipboardFormatW(w!("Performed DropEffect")) } as u16;
            let cf_logical_performed_drop_effect =
                unsafe { RegisterClipboardFormatW(w!("Logical Performed DropEffect")) } as u16;
            Self {
                hdrop_payload,
                preferred_effect_bytes: effect.win32_drop_effect_mask().to_le_bytes(),
                cf_preferred_drop_effect,
                cf_paste_succeeded,
                cf_performed_drop_effect,
                cf_logical_performed_drop_effect,
            }
        }

        fn make_formatetc(cf: u16) -> FORMATETC {
            FORMATETC {
                cfFormat: cf,
                ptd: core::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            }
        }

        fn payload_for_format(&self, fmt: &FORMATETC) -> Option<&[u8]> {
            if fmt.dwAspect != DVASPECT_CONTENT.0 || (fmt.tymed & (TYMED_HGLOBAL.0 as u32)) == 0 {
                return None;
            }
            if fmt.cfFormat == CF_HDROP as u16 {
                Some(&self.hdrop_payload)
            } else if self.cf_preferred_drop_effect != 0
                && fmt.cfFormat == self.cf_preferred_drop_effect
            {
                Some(&self.preferred_effect_bytes)
            } else {
                None
            }
        }

        fn supported_formats(&self) -> Vec<FORMATETC> {
            let mut list = Vec::with_capacity(2);
            list.push(Self::make_formatetc(CF_HDROP as u16));
            if self.cf_preferred_drop_effect != 0 {
                list.push(Self::make_formatetc(self.cf_preferred_drop_effect));
            }
            list
        }
    }

    impl IDataObject_Impl for ClipboardFileDataObject_Impl {
        fn GetData(&self, pformatetcin: *const FORMATETC) -> ::windows::core::Result<STGMEDIUM> {
            if pformatetcin.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            let fmt = unsafe { &*pformatetcin };
            let Some(bytes) = self.payload_for_format(fmt) else {
                return Err(Error::from(DV_E_FORMATETC));
            };
            let hglobal = alloc_hglobal_bytes(bytes).map_err(|_| Error::from(E_OUTOFMEMORY))?;
            Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: hglobal },
                pUnkForRelease: ManuallyDrop::new(None),
            })
        }

        fn GetDataHere(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *mut STGMEDIUM,
        ) -> ::windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }

        fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
            if pformatetc.is_null() {
                return E_INVALIDARG;
            }
            let fmt = unsafe { &*pformatetc };
            if self.payload_for_format(fmt).is_some() {
                S_OK
            } else {
                DV_E_FORMATETC
            }
        }

        fn GetCanonicalFormatEtc(
            &self,
            _pformatectin: *const FORMATETC,
            pformatetcout: *mut FORMATETC,
        ) -> HRESULT {
            if !pformatetcout.is_null() {
                unsafe {
                    (*pformatetcout).ptd = core::ptr::null_mut();
                }
            }
            DATA_S_SAMEFORMATETC
        }

        fn SetData(
            &self,
            pformatetc: *const FORMATETC,
            pmedium: *const STGMEDIUM,
            frelease: BOOL,
        ) -> ::windows::core::Result<()> {
            if pformatetc.is_null() || pmedium.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            let fmt = unsafe { &*pformatetc };
            let is_paste_succeeded =
                self.cf_paste_succeeded != 0 && fmt.cfFormat == self.cf_paste_succeeded;
            let is_performed =
                self.cf_performed_drop_effect != 0 && fmt.cfFormat == self.cf_performed_drop_effect;
            let is_logical = self.cf_logical_performed_drop_effect != 0
                && fmt.cfFormat == self.cf_logical_performed_drop_effect;

            if !is_paste_succeeded && !is_performed && !is_logical {
                return Err(Error::from(E_NOTIMPL));
            }

            let mask_opt = unsafe {
                let med = &*pmedium;
                if (med.tymed & (TYMED_HGLOBAL.0 as u32)) != 0 {
                    let hglobal = med.u.hGlobal;
                    if !hglobal.0.is_null() && GlobalSize(hglobal) >= core::mem::size_of::<u32>() {
                        let ptr = GlobalLock(hglobal).cast::<u8>();
                        if ptr.is_null() {
                            None
                        } else {
                            let mut raw = [0u8; 4];
                            core::ptr::copy_nonoverlapping(ptr, raw.as_mut_ptr(), 4);
                            let _ = GlobalUnlock(hglobal);
                            Some(u32::from_le_bytes(raw))
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            };

            if frelease.as_bool() {
                // SAFETY: 按 COM `IDataObject::SetData` 契约，fRelease 为 TRUE 时由被调方释放介质。
                unsafe {
                    ReleaseStgMedium(pmedium.cast_mut());
                }
            }

            if let Some(mask) = mask_opt {
                if let Some(effect) =
                    super::ClipboardFileDropEffect::from_win32_drop_effect_mask(mask)
                {
                    super::notify_clipboard_paste_completed(super::ClipboardPasteCompletedEvent {
                        effect,
                        is_paste_succeeded,
                        sequence_number: sequence_number(),
                    });
                }
            }
            Ok(())
        }

        fn EnumFormatEtc(&self, dwdirection: u32) -> ::windows::core::Result<IEnumFORMATETC> {
            if dwdirection == DATADIR_GET.0 as u32 {
                let formats = self.supported_formats();
                unsafe { SHCreateStdEnumFmtEtc(&formats) }
            } else {
                Err(Error::from(E_NOTIMPL))
            }
        }

        fn DAdvise(
            &self,
            _pformatetc: *const FORMATETC,
            _advf: u32,
            _padvsink: Ref<'_, IAdviseSink>,
        ) -> ::windows::core::Result<u32> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }

        fn DUnadvise(&self, _dwconnection: u32) -> ::windows::core::Result<()> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }

        fn EnumDAdvise(&self) -> ::windows::core::Result<IEnumSTATDATA> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }
    }

    enum StaClipboardCmd {
        SetFiles {
            hdrop_payload: Vec<u8>,
            effect: super::ClipboardFileDropEffect,
            reply: mpsc::SyncSender<Result<(), super::ClipboardError>>,
        },
        Flush {
            reply: mpsc::SyncSender<Result<(), super::ClipboardError>>,
        },
        WritePerformedDropEffect {
            effect: super::ClipboardFileDropEffect,
            paste_succeeded: bool,
            reply: mpsc::SyncSender<Result<(), super::ClipboardError>>,
        },
    }

    struct StaClipboardWorker {
        msg_hwnd: isize,
        tx: Mutex<mpsc::Sender<StaClipboardCmd>>,
    }

    static STA_CLIPBOARD_WORKER: OnceLock<Result<StaClipboardWorker, super::ClipboardError>> =
        OnceLock::new();

    unsafe extern "system" fn sta_clipboard_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        crate::crash_guard::guard_ffi_callback(
            "sta_clipboard_wnd_proc",
            || format!("hwnd=0x{:X} msg=0x{msg:04X}", hwnd.0 as usize),
            || {
                if msg == WM_CLIPBOARD_STA_CMD {
                    return LRESULT(0);
                }
                // SAFETY: 其余 STA 隐藏窗消息交给系统默认窗口过程处理。
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            },
            || LRESULT(0),
        )
    }

    fn execute_sta_cmd(cmd: StaClipboardCmd) {
        match cmd {
            StaClipboardCmd::SetFiles {
                hdrop_payload,
                effect,
                reply,
            } => {
                let data_obj: IDataObject =
                    ClipboardFileDataObject::new(hdrop_payload, effect).into();
                let res = super::retry_open_clipboard(
                    super::OPEN_CLIPBOARD_MAX_ATTEMPTS,
                    super::OPEN_CLIPBOARD_RETRY_BACKOFF,
                    |_| {
                        if unsafe { OleSetClipboard(&data_obj) }.is_ok() {
                            Ok(())
                        } else {
                            Err(super::ClipboardError::Unavailable)
                        }
                    },
                );
                let _ = reply.send(res);
            }
            StaClipboardCmd::Flush { reply } => {
                let res = if unsafe { OleFlushClipboard() }.is_ok() {
                    Ok(())
                } else {
                    Err(super::ClipboardError::Os)
                };
                let _ = reply.send(res);
            }
            StaClipboardCmd::WritePerformedDropEffect {
                effect,
                paste_succeeded,
                reply,
            } => {
                let res = write_performed_drop_effect_on_sta(effect, paste_succeeded);
                let _ = reply.send(res);
            }
        }
    }

    fn write_performed_drop_effect_on_sta(
        effect: super::ClipboardFileDropEffect,
        paste_succeeded: bool,
    ) -> Result<(), super::ClipboardError> {
        let data_obj = super::retry_open_clipboard(
            super::OPEN_CLIPBOARD_MAX_ATTEMPTS,
            super::OPEN_CLIPBOARD_RETRY_BACKOFF,
            |_| unsafe { OleGetClipboard() }.map_err(|_| super::ClipboardError::Unavailable),
        )?;

        let set_dword_format =
            |cf_name: ::windows::core::PCWSTR, mask: u32| -> Result<(), super::ClipboardError> {
                let cf = unsafe { RegisterClipboardFormatW(cf_name) } as u16;
                if cf == 0 {
                    return Err(super::ClipboardError::Os);
                }
                let bytes = mask.to_le_bytes();
                let hglobal = alloc_hglobal_bytes(&bytes)?;
                let fmt = FORMATETC {
                    cfFormat: cf,
                    ptd: core::ptr::null_mut(),
                    dwAspect: DVASPECT_CONTENT.0,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL.0 as u32,
                };
                let mut medium = STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: hglobal },
                    pUnkForRelease: ManuallyDrop::new(None),
                };
                let res = unsafe { data_obj.SetData(&fmt, &medium, true) };
                if res.is_err() {
                    unsafe {
                        ReleaseStgMedium(&mut medium);
                    }
                }
                Ok(())
            };

        let effect_mask = effect.win32_drop_effect_mask();
        if effect == super::ClipboardFileDropEffect::Move && paste_succeeded {
            let _ = set_dword_format(
                w!("Performed DropEffect"),
                crate::ole_drag::DROPEFFECT_NONE_MASK,
            );
            let _ = set_dword_format(w!("Paste Succeeded"), effect_mask);
        } else {
            let _ = set_dword_format(w!("Performed DropEffect"), effect_mask);
            if paste_succeeded {
                let _ = set_dword_format(w!("Paste Succeeded"), effect_mask);
            }
        }
        Ok(())
    }

    fn sta_worker() -> Result<&'static StaClipboardWorker, super::ClipboardError> {
        let entry = STA_CLIPBOARD_WORKER.get_or_init(|| {
            let (cmd_tx, cmd_rx) = mpsc::channel::<StaClipboardCmd>();
            let (ready_tx, ready_rx) =
                mpsc::sync_channel::<Result<isize, super::ClipboardError>>(1);
            let spawn_res = std::thread::Builder::new()
                .name("unbound-clipboard-sta".to_owned())
                .spawn(move || {
                    let ole_ok = unsafe { OleInitialize(None) }.is_ok();
                    if !ole_ok {
                        let _ = ready_tx.send(Err(super::ClipboardError::Os));
                        return;
                    }
                    let _ = crate::ole_drag::init_com_low_mandatory_security();

                    let hmodule = match unsafe { GetModuleHandleW(None) } {
                        Ok(m) => m,
                        Err(_) => {
                            unsafe { OleUninitialize() };
                            let _ = ready_tx.send(Err(super::ClipboardError::Os));
                            return;
                        }
                    };
                    let class_name = w!("UnboundClipboardStaWorkerClass");
                    let wc = WNDCLASSEXW {
                        cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
                        lpfnWndProc: Some(sta_clipboard_wnd_proc),
                        hInstance: HINSTANCE(hmodule.0),
                        lpszClassName: class_name,
                        ..Default::default()
                    };
                    unsafe {
                        let _ = RegisterClassExW(&wc);
                    }
                    let hwnd = match unsafe {
                        CreateWindowExW(
                            WINDOW_EX_STYLE(0),
                            class_name,
                            w!(""),
                            WINDOW_STYLE(0),
                            0,
                            0,
                            0,
                            0,
                            Some(HWND_MESSAGE),
                            None,
                            Some(HINSTANCE(hmodule.0)),
                            None,
                        )
                    } {
                        Ok(h) => h,
                        Err(_) => {
                            unsafe { OleUninitialize() };
                            let _ = ready_tx.send(Err(super::ClipboardError::Os));
                            return;
                        }
                    };
                    let _ = ready_tx.send(Ok(hwnd.0 as isize));

                    let mut msg = MSG::default();
                    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                        if msg.message == WM_CLIPBOARD_STA_CMD {
                            while let Ok(cmd) = cmd_rx.try_recv() {
                                execute_sta_cmd(cmd);
                            }
                        } else {
                            unsafe {
                                let _ = TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                        }
                    }
                    unsafe {
                        let _ = OleFlushClipboard();
                        OleUninitialize();
                    }
                });

            if spawn_res.is_err() {
                return Err(super::ClipboardError::Os);
            }
            let msg_hwnd = ready_rx.recv().map_err(|_| super::ClipboardError::Os)??;
            Ok(StaClipboardWorker {
                msg_hwnd,
                tx: Mutex::new(cmd_tx),
            })
        });
        entry.as_ref().map_err(|e| *e)
    }

    fn send_sta_cmd(cmd: StaClipboardCmd) -> Result<(), super::ClipboardError> {
        let worker = sta_worker()?;
        {
            let guard = worker.tx.lock().map_err(|_| super::ClipboardError::Os)?;
            guard.send(cmd).map_err(|_| super::ClipboardError::Os)?;
        }
        let hwnd = HWND(worker.msg_hwnd as *mut c_void);
        unsafe {
            PostMessageW(Some(hwnd), WM_CLIPBOARD_STA_CMD, WPARAM(0), LPARAM(0))
                .map_err(|_| super::ClipboardError::Os)?;
        }
        Ok(())
    }

    pub(super) fn write_files_ole(
        hdrop_payload: Vec<u8>,
        effect: super::ClipboardFileDropEffect,
    ) -> Result<(), super::ClipboardError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        send_sta_cmd(StaClipboardCmd::SetFiles {
            hdrop_payload,
            effect,
            reply: reply_tx,
        })?;
        reply_rx.recv().map_err(|_| super::ClipboardError::Os)?
    }

    pub(super) fn flush_clipboard() -> Result<(), super::ClipboardError> {
        let Some(Ok(_)) = STA_CLIPBOARD_WORKER.get() else {
            return Ok(());
        };
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        send_sta_cmd(StaClipboardCmd::Flush { reply: reply_tx })?;
        reply_rx.recv().map_err(|_| super::ClipboardError::Os)?
    }

    pub(super) fn write_performed_drop_effect(
        effect: super::ClipboardFileDropEffect,
        paste_succeeded: bool,
    ) -> Result<(), super::ClipboardError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        send_sta_cmd(StaClipboardCmd::WritePerformedDropEffect {
            effect,
            paste_succeeded,
            reply: reply_tx,
        })?;
        reply_rx.recv().map_err(|_| super::ClipboardError::Os)?
    }
}

impl ClipboardProvider for SystemClipboard {
    fn read_text(&mut self) -> Result<Option<String>, ClipboardError> {
        let limit = self.effective_limit();
        if let Some(lock) = HEADLESS_CLIPBOARD_LOOPBACK.get() {
            if let Ok(guard) = lock.lock() {
                if let Some(loopback) = guard.as_ref() {
                    if let Some(err) = loopback.injected_error {
                        return Err(err);
                    }
                    if let Some(ref text) = loopback.text {
                        if text.len() > limit {
                            return Err(ClipboardError::TooLarge {
                                bytes: text.len(),
                                limit,
                            });
                        }
                    }
                    return Ok(loopback.text.clone());
                }
            }
        }
        #[cfg(windows)]
        {
            win32::read(limit)
        }
        #[cfg(not(windows))]
        {
            let Some(text) = crate::wayland_logic::read_wayland_clipboard_text() else {
                return Ok(None);
            };
            if text.len() > limit {
                return Err(ClipboardError::TooLarge {
                    bytes: text.len(),
                    limit,
                });
            }
            Ok(Some(text))
        }
    }

    fn write_text(&mut self, text: &str) -> Result<(), ClipboardError> {
        let limit = self.effective_limit();
        if text.len() > limit {
            return Err(ClipboardError::TooLarge {
                bytes: text.len(),
                limit,
            });
        }
        if let Some(lock) = HEADLESS_CLIPBOARD_LOOPBACK.get() {
            if let Ok(mut guard) = lock.lock() {
                if let Some(loopback) = guard.as_mut() {
                    if let Some(err) = loopback.injected_error {
                        return Err(err);
                    }
                    loopback.text = Some(text.to_owned());
                    let _ = bump_clipboard_sequence();
                    return Ok(());
                }
            }
        }
        #[cfg(windows)]
        {
            win32::write(text, limit)
        }
        #[cfg(not(windows))]
        {
            if crate::wayland_logic::write_wayland_clipboard_text(text) {
                let _ = bump_clipboard_sequence();
                Ok(())
            } else {
                Err(ClipboardError::Unavailable)
            }
        }
    }

    fn clear(&mut self) -> Result<(), ClipboardError> {
        if let Some(lock) = HEADLESS_CLIPBOARD_LOOPBACK.get() {
            if let Ok(mut guard) = lock.lock() {
                if let Some(loopback) = guard.as_mut() {
                    if let Some(err) = loopback.injected_error {
                        return Err(err);
                    }
                    loopback.text = None;
                    loopback.image = None;
                    loopback.paths.clear();
                    loopback.effect = ClipboardFileDropEffect::Copy;
                    let _ = bump_clipboard_sequence();
                    return Ok(());
                }
            }
        }
        #[cfg(windows)]
        {
            if win32::clear() {
                Ok(())
            } else {
                Err(ClipboardError::Unavailable)
            }
        }
        #[cfg(not(windows))]
        {
            self.write_text("")
        }
    }

    fn read_image_rgba(&mut self) -> Result<Option<(u32, u32, Vec<u8>)>, ClipboardError> {
        Self::read_image_rgba(self)
    }

    fn write_image_rgba(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), ClipboardError> {
        Self::write_image_rgba(self, width, height, rgba)
    }
}

#[must_use]
pub fn has_win32_extended_path_prefix(path: &Path) -> bool {
    path.to_string_lossy().starts_with(r"\\?\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memory_clipboard_round_trips_text() {
        let mut clipboard = MemoryClipboard::new();
        assert_eq!(clipboard.read_text(), Ok(None));
        clipboard.write_text("你好, unbound").unwrap(); // lang-ok: CJK clipboard sample
        assert_eq!(
            clipboard.read_text().unwrap().as_deref(),
            Some("你好, unbound") // lang-ok: CJK clipboard round-trip
        );
        clipboard.clear().unwrap();
        assert_eq!(clipboard.read_text(), Ok(None));
    }

    #[test]
    fn an_oversized_payload_is_refused_before_it_is_stored() {
        let mut clipboard = MemoryClipboard::with_limit(8);
        let error = clipboard.write_text("more than eight bytes").unwrap_err();
        assert_eq!(
            error,
            ClipboardError::TooLarge {
                bytes: 21,
                limit: 8
            }
        );
        assert_eq!(clipboard.peek(), None);
    }

    #[test]
    fn a_system_clipboard_is_constructed_with_the_default_limit() {
        let mut clipboard = SystemClipboard::new();
        match clipboard.read_text() {
            Ok(Some(text)) => assert!(text.len() <= MAX_CLIPBOARD_BYTES),
            Ok(None) | Err(ClipboardError::Unavailable) | Err(ClipboardError::Os) => {}
            Err(ClipboardError::TooLarge { limit, .. }) => assert_eq!(limit, MAX_CLIPBOARD_BYTES),
        }
    }

    #[test]
    fn memory_clipboard_supports_files_and_images() {
        let mut clipboard = MemoryClipboard::new();
        assert_eq!(clipboard.read_file_paths(), Vec::<PathBuf>::new());
        assert_eq!(clipboard.read_image_rgba(), None);

        let files = vec![
            PathBuf::from(r"C:\test\sample.png"),
            PathBuf::from(r"C:\test\document.pdf"),
        ];
        clipboard.write_file_paths(files.clone());
        assert_eq!(clipboard.read_file_paths(), files);

        let rgba = vec![255, 0, 0, 255, 0, 255, 0, 255];
        clipboard.write_image_rgba(2, 1, rgba.clone());
        assert_eq!(clipboard.read_image_rgba(), Some((2, 1, rgba)));
    }

    #[test]
    fn memory_clipboard_tracks_file_drop_effect() {
        let mut clipboard = MemoryClipboard::new();
        assert_eq!(
            clipboard.read_file_drop_effect(),
            ClipboardFileDropEffect::Copy
        );
        let files = vec![PathBuf::from("/tmp/example.txt")];
        clipboard.write_file_paths_with_effect(files.clone(), ClipboardFileDropEffect::Move);
        assert_eq!(clipboard.read_file_paths(), files);
        assert_eq!(
            clipboard.read_file_drop_effect(),
            ClipboardFileDropEffect::Move
        );
    }

    static LOOPBACK_TEST_GUARD: Mutex<()> = Mutex::new(());

    #[test]
    fn system_clipboard_headless_loopback_covers_text_image_files_effect_seq_and_injected_error() {
        let _guard = LOOPBACK_TEST_GUARD.lock().unwrap();
        set_headless_clipboard_loopback(true);
        assert!(is_headless_clipboard_loopback_enabled());

        let mut clipboard = SystemClipboard::new();
        assert_eq!(clipboard.read_text(), Ok(None));
        assert_eq!(clipboard.read_image_rgba(), Ok(None));
        assert_eq!(clipboard.read_files_with_effect(), Ok((Vec::new(), None)));

        let seq0 = SystemClipboard::sequence_number();
        clipboard.write_text("hello clipboard").unwrap();
        let seq1 = SystemClipboard::sequence_number();
        assert!(seq1 > seq0);
        assert_eq!(
            clipboard.read_text().unwrap().as_deref(),
            Some("hello clipboard")
        );

        let rgba = vec![255, 0, 0, 0, 0, 255, 0, 128];
        clipboard.write_image_rgba(2, 1, &rgba).unwrap();
        let seq2 = SystemClipboard::sequence_number();
        assert!(seq2 > seq1);
        assert_eq!(clipboard.read_image_rgba(), Ok(Some((2, 1, rgba))));

        let files = vec![
            PathBuf::from("/workspace/alpha.rs"),
            PathBuf::from("/workspace/beta file.txt"),
        ];
        clipboard
            .write_file_paths(&files, ClipboardFileDropEffect::Move)
            .unwrap();
        let seq3 = SystemClipboard::sequence_number();
        assert!(seq3 > seq2);
        assert_eq!(
            clipboard.read_files_with_effect(),
            Ok((files.clone(), Some(ClipboardFileDropEffect::Move)))
        );

        set_headless_clipboard_injected_error(Some(ClipboardError::Unavailable));
        assert_eq!(
            clipboard.read_files_with_effect(),
            Err(ClipboardError::Unavailable)
        );
        assert_eq!(clipboard.read_text(), Err(ClipboardError::Unavailable));
        assert_eq!(
            clipboard.read_image_rgba(),
            Err(ClipboardError::Unavailable)
        );
        assert_eq!(
            SystemClipboard::flush_clipboard(),
            Err(ClipboardError::Unavailable)
        );
        set_headless_clipboard_injected_error(None);

        assert_eq!(
            clipboard.read_files_with_effect(),
            Ok((files, Some(ClipboardFileDropEffect::Move)))
        );
        assert_eq!(SystemClipboard::flush_clipboard(), Ok(()));

        let received = Arc::new(Mutex::new(None));
        let received_clone = Arc::clone(&received);
        register_clipboard_paste_completed_callback(Some(Arc::new(move |ev| {
            *received_clone.lock().unwrap() = Some(ev);
        })));
        clipboard
            .write_performed_drop_effect(ClipboardFileDropEffect::Move, true)
            .unwrap();
        let ev = received.lock().unwrap().unwrap();
        assert_eq!(ev.effect, ClipboardFileDropEffect::Move);
        assert!(ev.is_paste_succeeded);
        register_clipboard_paste_completed_callback(None);

        assert_eq!(
            clipboard.write_file_paths(&[], ClipboardFileDropEffect::Copy),
            Err(ClipboardError::Os)
        );
        let tiny = SystemClipboard::with_limit(16);
        let oversized = tiny
            .write_file_paths(
                &[PathBuf::from("/very/long/path/example.bin")],
                ClipboardFileDropEffect::Copy,
            )
            .unwrap_err();
        assert!(matches!(
            oversized,
            ClipboardError::TooLarge { limit: 16, .. }
        ));

        assert!(SystemClipboard::clear());
        assert_eq!(clipboard.read_text(), Ok(None));
        assert_eq!(clipboard.read_image_rgba(), Ok(None));
        assert_eq!(clipboard.read_files_with_effect(), Ok((Vec::new(), None)));

        set_headless_clipboard_loopback(false);
        assert!(!is_headless_clipboard_loopback_enabled());
    }

    #[test]
    fn clipboard_provider_default_image_methods_return_unavailable() {
        struct TextOnlyClipboard;

        impl ClipboardProvider for TextOnlyClipboard {
            fn read_text(&mut self) -> Result<Option<String>, ClipboardError> {
                Ok(None)
            }

            fn write_text(&mut self, _text: &str) -> Result<(), ClipboardError> {
                Ok(())
            }

            fn clear(&mut self) -> Result<(), ClipboardError> {
                Ok(())
            }
        }

        let mut clipboard = TextOnlyClipboard;
        let provider: &mut dyn ClipboardProvider = &mut clipboard;
        assert_eq!(provider.read_image_rgba(), Err(ClipboardError::Unavailable));
        assert_eq!(
            provider.write_image_rgba(1, 1, &[255, 0, 0, 255]),
            Err(ClipboardError::Unavailable)
        );
    }

    #[test]
    fn memory_clipboard_trait_image_round_trip_and_validation() {
        let mut memory = MemoryClipboard::new();
        let provider: &mut dyn ClipboardProvider = &mut memory;
        assert_eq!(provider.read_image_rgba(), Ok(None));

        let rgba = vec![255, 0, 0, 0, 0, 255, 0, 128];
        provider.write_image_rgba(2, 1, &rgba).unwrap();
        assert_eq!(provider.read_image_rgba(), Ok(Some((2, 1, rgba.clone()))));

        assert_eq!(
            provider.write_image_rgba(0, 1, &[]),
            Err(ClipboardError::Os)
        );
        assert_eq!(
            provider.write_image_rgba(1, 0, &[]),
            Err(ClipboardError::Os)
        );
        assert_eq!(
            provider.write_image_rgba(MAX_CLIPBOARD_IMAGE_DIMENSION + 1, 1, &rgba),
            Err(ClipboardError::Os)
        );
        assert_eq!(
            provider.write_image_rgba(1, MAX_CLIPBOARD_IMAGE_DIMENSION + 1, &rgba),
            Err(ClipboardError::Os)
        );
        assert_eq!(
            provider.write_image_rgba(2, 1, &[255, 0, 0, 255]),
            Err(ClipboardError::Os)
        );
        assert_eq!(provider.read_image_rgba(), Ok(Some((2, 1, rgba))));

        let mut limited = MemoryClipboard::with_limit(4);
        let limited_provider: &mut dyn ClipboardProvider = &mut limited;
        let err = limited_provider
            .write_image_rgba(2, 1, &[1, 2, 3, 4, 5, 6, 7, 8])
            .unwrap_err();
        assert_eq!(err, ClipboardError::TooLarge { bytes: 8, limit: 4 });
        assert_eq!(limited_provider.read_image_rgba(), Ok(None));
    }

    #[test]
    fn system_clipboard_trait_loopback_image_round_trip_and_errors() {
        let _guard = LOOPBACK_TEST_GUARD.lock().unwrap();
        set_headless_clipboard_loopback(true);

        let mut system = SystemClipboard::new();
        let provider: &mut dyn ClipboardProvider = &mut system;
        assert_eq!(provider.read_image_rgba(), Ok(None));

        let rgba = vec![10, 20, 30, 0, 40, 50, 60, 255];
        provider.write_image_rgba(2, 1, &rgba).unwrap();
        assert_eq!(provider.read_image_rgba(), Ok(Some((2, 1, rgba.clone()))));

        assert_eq!(
            provider.write_image_rgba(MAX_CLIPBOARD_IMAGE_DIMENSION + 1, 1, &rgba),
            Err(ClipboardError::Os)
        );
        assert_eq!(
            provider.write_image_rgba(2, 1, &[0, 0, 0, 255]),
            Err(ClipboardError::Os)
        );

        let mut limited = SystemClipboard::with_limit(4);
        let limited_provider: &mut dyn ClipboardProvider = &mut limited;
        assert_eq!(
            limited_provider.write_image_rgba(2, 1, &rgba),
            Err(ClipboardError::TooLarge { bytes: 8, limit: 4 })
        );

        let provider: &mut dyn ClipboardProvider = &mut system;
        set_headless_clipboard_injected_error(Some(ClipboardError::Unavailable));
        assert_eq!(provider.read_image_rgba(), Err(ClipboardError::Unavailable));
        assert_eq!(
            provider.write_image_rgba(2, 1, &rgba),
            Err(ClipboardError::Unavailable)
        );
        set_headless_clipboard_injected_error(None);
        assert_eq!(provider.read_image_rgba(), Ok(Some((2, 1, rgba))));

        set_headless_clipboard_loopback(false);
    }

    #[test]
    fn normalize_win32_cf_hdrop_path_strips_extended_and_unc_prefixes() {
        assert_eq!(
            normalize_win32_cf_hdrop_path(r"\\?\C:\Users\alice/docs\file.txt"),
            r"C:\Users\alice\docs\file.txt"
        );
        assert_eq!(normalize_win32_cf_hdrop_path(r"\\?\C:\"), r"C:\");
        assert_eq!(
            normalize_win32_cf_hdrop_path(r"\\?\C:\folder\sub\"),
            r"C:\folder\sub"
        );
        assert_eq!(
            normalize_win32_cf_hdrop_path(r"\\?\UNC\server\share/dir/item.png"),
            r"\\server\share\dir\item.png"
        );
        assert_eq!(
            normalize_win32_cf_hdrop_path(r"\\?\unc\filesrv\public\"),
            r"\\filesrv\public"
        );
        assert!(has_win32_extended_path_prefix(Path::new(r"\\?\C:\a.txt")));
        assert!(!has_win32_extended_path_prefix(Path::new(r"C:\a.txt")));

        let payload = build_canonical_cf_hdrop_payload(&[
            PathBuf::from(r"\\?\C:\work/one.txt"),
            PathBuf::from(r"\\?\UNC\nas\share/two.bin"),
        ])
        .unwrap();
        let parsed = crate::ole_drag::parse_cf_hdrop_payload(&payload).unwrap();
        assert_eq!(
            parsed,
            vec![
                PathBuf::from(r"C:\work\one.txt"),
                PathBuf::from(r"\\nas\share\two.bin"),
            ]
        );
    }

    #[test]
    fn retry_open_clipboard_retries_on_unavailable_and_stops_on_success_or_hard_error() {
        let mut attempts = 0usize;
        let ok = retry_open_clipboard(5, Duration::ZERO, |i| {
            attempts += 1;
            if i < 3 {
                Err(ClipboardError::Unavailable)
            } else {
                Ok(42)
            }
        });
        assert_eq!(ok, Ok(42));
        assert_eq!(attempts, 4);

        let mut fail_attempts = 0usize;
        let err = retry_open_clipboard::<(), _>(5, Duration::ZERO, |_| {
            fail_attempts += 1;
            Err(ClipboardError::Unavailable)
        });
        assert_eq!(err, Err(ClipboardError::Unavailable));
        assert_eq!(fail_attempts, 5);

        let mut hard_attempts = 0usize;
        let hard_err = retry_open_clipboard::<(), _>(5, Duration::ZERO, |_| {
            hard_attempts += 1;
            Err(ClipboardError::Os)
        });
        assert_eq!(hard_err, Err(ClipboardError::Os));
        assert_eq!(hard_attempts, 1);
    }

    #[test]
    fn png_and_bottom_up_dib_codecs_preserve_true_alpha_and_handle_opaque_dibs() {
        let rgba = vec![255, 0, 0, 0, 0, 255, 0, 128, 0, 0, 255, 255, 255, 255, 0, 0];

        let png_bytes = encode_rgba_to_png(2, 2, &rgba).unwrap();
        assert_eq!(
            decode_png_to_rgba(&png_bytes).unwrap(),
            (2, 2, rgba.clone())
        );

        let dib_bytes = encode_rgba_to_bottom_up_dib(2, 2, &rgba).unwrap();
        let bi_height =
            i32::from_le_bytes([dib_bytes[8], dib_bytes[9], dib_bytes[10], dib_bytes[11]]);
        assert_eq!(bi_height, 2);
        assert_eq!(decode_dib_to_rgba(&dib_bytes).unwrap(), (2, 2, rgba));

        let all_zero_alpha = vec![10, 20, 30, 0, 40, 50, 60, 0];
        let opaque_dib = encode_rgba_to_bottom_up_dib(2, 1, &all_zero_alpha).unwrap();
        let (_, _, decoded_opaque) = decode_dib_to_rgba(&opaque_dib).unwrap();
        assert_eq!(decoded_opaque, vec![10, 20, 30, 255, 40, 50, 60, 255]);
    }

    #[test]
    fn decode_dib_handles_top_down_bitfields_and_bi_clr_used() {
        let mut buf = vec![0u8; 124 + 8 + 4];
        buf[0..4].copy_from_slice(&124u32.to_le_bytes());
        buf[4..8].copy_from_slice(&1i32.to_le_bytes());
        buf[8..12].copy_from_slice(&(-1i32).to_le_bytes());
        buf[12..14].copy_from_slice(&1u16.to_le_bytes());
        buf[14..16].copy_from_slice(&32u16.to_le_bytes());
        buf[16..20].copy_from_slice(&3u32.to_le_bytes());
        buf[32..36].copy_from_slice(&2u32.to_le_bytes());
        buf[40..44].copy_from_slice(&0x00FF_0000u32.to_le_bytes());
        buf[44..48].copy_from_slice(&0x0000_FF00u32.to_le_bytes());
        buf[48..52].copy_from_slice(&0x0000_00FFu32.to_le_bytes());
        buf[52..56].copy_from_slice(&0xFF00_0000u32.to_le_bytes());
        buf[132..136].copy_from_slice(&0x8011_2233u32.to_le_bytes());

        let (w, h, rgba) = decode_dib_to_rgba(&buf).unwrap();
        assert_eq!((w, h), (1, 1));
        assert_eq!(rgba, vec![0x11, 0x22, 0x33, 0x80]);
    }

    #[test]
    fn linux_clipboard_codecs_cover_gnome_uri_list_and_kde_cutselection() {
        let paths = vec![
            PathBuf::from("/home/user/notes.md"),
            PathBuf::from("/home/user/my file.txt"),
        ];
        let encoded_copy = encode_gnome_copied_files(&paths, ClipboardFileDropEffect::Copy);
        assert!(encoded_copy.starts_with("copy\nfile:///home/user/notes.md\n"));
        assert_eq!(
            decode_gnome_copied_files(&encoded_copy),
            Some((ClipboardFileDropEffect::Copy, paths.clone()))
        );

        let encoded_move = encode_gnome_copied_files(&paths, ClipboardFileDropEffect::Move);
        assert!(encoded_move.starts_with("cut\nfile:///home/user/notes.md\n"));
        assert_eq!(
            decode_gnome_copied_files(&encoded_move),
            Some((ClipboardFileDropEffect::Move, paths.clone()))
        );
        assert_eq!(decode_gnome_copied_files("invalid\nfile:///a"), None);

        assert_eq!(encode_kde_cut_selection(ClipboardFileDropEffect::Move), "1");
        assert_eq!(encode_kde_cut_selection(ClipboardFileDropEffect::Copy), "0");
        assert_eq!(
            decode_kde_cut_selection(b"1\n"),
            Some(ClipboardFileDropEffect::Move)
        );
        assert_eq!(
            decode_kde_cut_selection(b"0"),
            Some(ClipboardFileDropEffect::Copy)
        );
        assert_eq!(decode_kde_cut_selection(b"x"), None);

        let uri_list = crate::linux_dnd::encode_uri_list(&paths);
        assert_eq!(
            decode_linux_clipboard_files(None, Some(&uri_list), Some(b"1")),
            (paths.clone(), Some(ClipboardFileDropEffect::Move))
        );
        assert_eq!(
            decode_linux_clipboard_files(None, Some(&uri_list), None),
            (paths.clone(), Some(ClipboardFileDropEffect::Copy))
        );
        assert_eq!(
            decode_linux_clipboard_files(Some(&encoded_move), Some(&uri_list), Some(b"0")),
            (paths, Some(ClipboardFileDropEffect::Move))
        );
    }

    #[test]
    fn drop_effect_win32_mask_mapping_matches_shell_constants() {
        assert_eq!(ClipboardFileDropEffect::Copy.win32_drop_effect_mask(), 1);
        assert_eq!(ClipboardFileDropEffect::Move.win32_drop_effect_mask(), 2);
        assert_eq!(
            ClipboardFileDropEffect::from_win32_drop_effect_mask(1),
            Some(ClipboardFileDropEffect::Copy)
        );
        assert_eq!(
            ClipboardFileDropEffect::from_win32_drop_effect_mask(2),
            Some(ClipboardFileDropEffect::Move)
        );
        assert_eq!(
            ClipboardFileDropEffect::from_win32_drop_effect_mask(5),
            Some(ClipboardFileDropEffect::Copy)
        );
        assert_eq!(
            ClipboardFileDropEffect::from_win32_drop_effect_mask(0),
            None
        );
    }

    #[test]
    fn decode_utf16_ascii_accepts_exact_budget_and_rejects_one_byte_over() {
        assert_eq!(decode_utf16_with_utf8_limit(&[], 8), Ok(None));
        assert_eq!(decode_utf16_with_utf8_limit(&[0, b'a' as u16], 8), Ok(None));

        let exact: Vec<u16> = "abcdefgh"
            .encode_utf16()
            .chain([0, b'x' as u16, b'y' as u16])
            .collect();
        assert_eq!(
            decode_utf16_with_utf8_limit(&exact, 8),
            Ok(Some("abcdefgh".to_owned()))
        );

        let over: Vec<u16> = "abcdefghi".encode_utf16().collect();
        assert_eq!(
            decode_utf16_with_utf8_limit(&over, 8),
            Err(ClipboardError::TooLarge { bytes: 9, limit: 8 })
        );
    }

    #[test]
    fn decode_utf16_cjk_counts_three_bytes_per_char() {
        let units = [0x4E2Du16, 0x6587u16, 0];
        assert_eq!(
            decode_utf16_with_utf8_limit(&units, 6),
            Ok(Some("\u{4E2D}\u{6587}".to_owned()))
        );
        assert_eq!(
            decode_utf16_with_utf8_limit(&units, 5),
            Err(ClipboardError::TooLarge { bytes: 6, limit: 5 })
        );
    }

    #[test]
    fn decode_utf16_emoji_surrogate_pair_counts_four_bytes() {
        let units: Vec<u16> = "\u{1F600}".encode_utf16().collect();
        assert_eq!(units.len(), 2);
        assert_eq!(
            decode_utf16_with_utf8_limit(&units, 4),
            Ok(Some("\u{1F600}".to_owned()))
        );
        assert_eq!(
            decode_utf16_with_utf8_limit(&units, 3),
            Err(ClipboardError::TooLarge { bytes: 4, limit: 3 })
        );
    }

    #[test]
    fn decode_utf16_lone_surrogate_counts_three_bytes_replacement() {
        assert_eq!(
            decode_utf16_with_utf8_limit(&[0xD800], 3),
            Ok(Some("\u{FFFD}".to_owned()))
        );
        assert_eq!(
            decode_utf16_with_utf8_limit(&[0xDC00], 2),
            Err(ClipboardError::TooLarge { bytes: 3, limit: 2 })
        );
    }

    #[test]
    fn decode_gnome_copied_files_rejects_oversized_payload() {
        let mut huge = String::with_capacity(MAX_CLIPBOARD_BYTES + 32);
        huge.push_str("copy\nfile:///");
        for _ in 0..(MAX_CLIPBOARD_BYTES + 1) {
            huge.push('a');
        }
        assert_eq!(decode_gnome_copied_files(&huge), None);
    }

    #[test]
    fn decode_utf16_mixed_unicode_tracks_exact_utf8_budget() {
        let mut units: Vec<u16> = "A\u{00E9}\u{4E2D}\u{1F680}".encode_utf16().collect();
        units.push(0xD800);
        units.push(0);
        units.push(b'Z' as u16);

        assert_eq!(
            decode_utf16_with_utf8_limit(&units, 13),
            Ok(Some("A\u{00E9}\u{4E2D}\u{1F680}\u{FFFD}".to_owned()))
        );
        assert_eq!(
            decode_utf16_with_utf8_limit(&units, 12),
            Err(ClipboardError::TooLarge {
                bytes: 13,
                limit: 12,
            })
        );
    }
}
