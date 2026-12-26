pub const WIN32_DWM_CLOAKED_APP: u32 = 0x0000_0001;
pub const WIN32_DWM_CLOAKED_SHELL: u32 = 0x0000_0002;
pub const WIN32_DWM_CLOAKED_INHERITED: u32 = 0x0000_0004;

pub const WIN32_WM_DWMSENDICONICTHUMBNAIL: u32 = 0x0323;
pub const WIN32_WM_DWMSENDICONICLIVEPREVIEWBITMAP: u32 = 0x0326;

pub const MAX_ICONIC_BITMAP_DIMENSION: u32 = 1024;
pub const DEFAULT_ICONIC_LIVE_PREVIEW_SIZE: (u32, u32) = (320, 200);
pub const MAX_ICONIC_CACHE_ENTRIES: usize = 4;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DwmCloakState {
    pub app: bool,
    pub shell: bool,
    pub inherited: bool,
}

impl DwmCloakState {
    #[must_use]
    pub const fn from_raw_bits(bits: u32) -> Self {
        Self {
            app: (bits & WIN32_DWM_CLOAKED_APP) != 0,
            shell: (bits & WIN32_DWM_CLOAKED_SHELL) != 0,
            inherited: (bits & WIN32_DWM_CLOAKED_INHERITED) != 0,
        }
    }

    #[must_use]
    pub const fn raw_bits(self) -> u32 {
        let mut bits = 0;
        if self.app {
            bits |= WIN32_DWM_CLOAKED_APP;
        }
        if self.shell {
            bits |= WIN32_DWM_CLOAKED_SHELL;
        }
        if self.inherited {
            bits |= WIN32_DWM_CLOAKED_INHERITED;
        }
        bits
    }

    #[must_use]
    pub const fn is_any_cloaked(self) -> bool {
        self.app || self.shell || self.inherited
    }

    #[must_use]
    pub const fn is_external_cloaked(self) -> bool {
        self.shell || self.inherited
    }

    #[must_use]
    pub const fn is_app_only_cloaked(self) -> bool {
        self.app && !self.shell && !self.inherited
    }
}

#[must_use]
pub const fn is_dwm_cloak_occluding_target(cloak_bits: u32) -> bool {
    DwmCloakState::from_raw_bits(cloak_bits).is_external_cloaked()
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ContentShieldTrigger {
    Minimized,
    SessionLocked,
    PowerSuspending,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowContentShieldPolicy {
    pub cloak_on_minimize: bool,
    pub cloak_on_session_lock: bool,
    pub cloak_on_power_suspend: bool,
    pub intercept_nc_minimize_button: bool,
    pub enable_iconic_placeholder_on_trigger: bool,
}

impl WindowContentShieldPolicy {
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            cloak_on_minimize: false,
            cloak_on_session_lock: false,
            cloak_on_power_suspend: false,
            intercept_nc_minimize_button: false,
            enable_iconic_placeholder_on_trigger: false,
        }
    }

    #[must_use]
    pub const fn is_any_enabled(self) -> bool {
        self.cloak_on_minimize
            || self.cloak_on_session_lock
            || self.cloak_on_power_suspend
            || self.intercept_nc_minimize_button
            || self.enable_iconic_placeholder_on_trigger
    }

    #[must_use]
    pub const fn should_trigger(self, trigger: ContentShieldTrigger) -> bool {
        match trigger {
            ContentShieldTrigger::Minimized => self.cloak_on_minimize,
            ContentShieldTrigger::SessionLocked => self.cloak_on_session_lock,
            ContentShieldTrigger::PowerSuspending => self.cloak_on_power_suspend,
        }
    }

    #[must_use]
    pub const fn should_intercept_nc_minimize(self) -> bool {
        self.intercept_nc_minimize_button || self.cloak_on_minimize
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ContentShieldSyncDecision {
    pub apply_cloak: bool,
    pub mark_needs_clean_present: bool,
    pub activate_iconic_placeholder: bool,
}

impl ContentShieldSyncDecision {
    #[must_use]
    pub const fn none() -> Self {
        Self {
            apply_cloak: false,
            mark_needs_clean_present: false,
            activate_iconic_placeholder: false,
        }
    }

    #[must_use]
    pub const fn is_active(self) -> bool {
        self.apply_cloak || self.mark_needs_clean_present || self.activate_iconic_placeholder
    }
}

#[must_use]
pub const fn evaluate_content_shield_trigger(
    policy: WindowContentShieldPolicy,
    trigger: ContentShieldTrigger,
) -> ContentShieldSyncDecision {
    if !policy.should_trigger(trigger) {
        return ContentShieldSyncDecision::none();
    }
    ContentShieldSyncDecision {
        apply_cloak: true,
        mark_needs_clean_present: true,
        activate_iconic_placeholder: policy.enable_iconic_placeholder_on_trigger,
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IconicPlaceholderEmblem {
    None,
    #[default]
    ShieldOutline,
    PadlockOutline,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct IconicPlaceholderSpec {
    pub background_rgba: [u8; 4],
    pub foreground_rgba: [u8; 4],
    pub emblem: IconicPlaceholderEmblem,
}

impl Default for IconicPlaceholderSpec {
    fn default() -> Self {
        Self {
            background_rgba: [28, 28, 32, 255],
            foreground_rgba: [184, 188, 196, 255],
            emblem: IconicPlaceholderEmblem::ShieldOutline,
        }
    }
}

impl IconicPlaceholderSpec {
    #[must_use]
    pub const fn new(
        background_rgba: [u8; 4],
        foreground_rgba: [u8; 4],
        emblem: IconicPlaceholderEmblem,
    ) -> Self {
        Self {
            background_rgba,
            foreground_rgba,
            emblem,
        }
    }

    #[must_use]
    pub const fn solid(background_rgba: [u8; 4]) -> Self {
        Self {
            background_rgba,
            foreground_rgba: background_rgba,
            emblem: IconicPlaceholderEmblem::None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconicPlaceholderBitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[must_use]
pub const fn decode_dwm_iconic_thumbnail_max_size(lparam: isize) -> (u32, u32) {
    let raw = lparam as usize;
    let max_height = (raw & 0xFFFF) as u32;
    let max_width = ((raw >> 16) & 0xFFFF) as u32;
    (max_width, max_height)
}

#[must_use]
pub const fn clamp_iconic_bitmap_size(width: u32, height: u32) -> (u32, u32) {
    let w = if width == 0 {
        1
    } else if width > MAX_ICONIC_BITMAP_DIMENSION {
        MAX_ICONIC_BITMAP_DIMENSION
    } else {
        width
    };
    let h = if height == 0 {
        1
    } else if height > MAX_ICONIC_BITMAP_DIMENSION {
        MAX_ICONIC_BITMAP_DIMENSION
    } else {
        height
    };
    (w, h)
}

#[inline]
fn distance_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let len_sq = abx * abx + aby * aby;
    if len_sq <= 1e-6 {
        return (px - ax).hypot(py - ay);
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / len_sq).clamp(0.0, 1.0);
    let cx = ax + abx * t;
    let cy = ay + aby * t;
    (px - cx).hypot(py - cy)
}

#[inline]
fn rounded_rect_outline_dist(
    x: f32,
    y: f32,
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    radius: f32,
) -> f32 {
    let qx = (x - cx).abs() - (half_w - radius);
    let qy = (y - cy).abs() - (half_h - radius);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    (outside + inside - radius).abs()
}

#[inline]
fn shield_emblem_distance(nx: f32, ny: f32) -> f32 {
    let x = nx.abs();
    let p0 = (0.0_f32, -0.82_f32);
    let p1 = (0.64_f32, -0.58_f32);
    let p2 = (0.60_f32, 0.08_f32);
    let p3 = (0.36_f32, 0.56_f32);
    let p4 = (0.0_f32, 0.84_f32);

    let d0 = distance_to_segment(x, ny, p0.0, p0.1, p1.0, p1.1);
    let d1 = distance_to_segment(x, ny, p1.0, p1.1, p2.0, p2.1);
    let d2 = distance_to_segment(x, ny, p2.0, p2.1, p3.0, p3.1);
    let d3 = distance_to_segment(x, ny, p3.0, p3.1, p4.0, p4.1);
    d0.min(d1).min(d2).min(d3)
}

#[inline]
fn padlock_emblem_distance(nx: f32, ny: f32) -> f32 {
    let body = rounded_rect_outline_dist(nx, ny, 0.0, 0.24, 0.56, 0.44, 0.14);
    let shackle_cy = -0.38_f32;
    let shackle_r = 0.30_f32;
    let shackle = if ny <= shackle_cy {
        (nx.hypot(ny - shackle_cy) - shackle_r).abs()
    } else {
        let x = nx.abs();
        distance_to_segment(x, ny, shackle_r, shackle_cy, shackle_r, -0.20)
    };
    body.min(shackle)
}

#[must_use]
pub fn render_iconic_placeholder_bgra(
    spec: IconicPlaceholderSpec,
    width: u32,
    height: u32,
) -> IconicPlaceholderBitmap {
    let (w, h) = clamp_iconic_bitmap_size(width, height);
    let pixel_count = (w as usize).saturating_mul(h as usize);
    let mut bgra = vec![0u8; pixel_count.saturating_mul(4)];

    let bg_r = spec.background_rgba[0];
    let bg_g = spec.background_rgba[1];
    let bg_b = spec.background_rgba[2];
    let bg_a = spec.background_rgba[3];
    let bg_a_u16 = u16::from(bg_a);
    let bg_px = [
        ((u16::from(bg_b) * bg_a_u16 + 127) / 255) as u8,
        ((u16::from(bg_g) * bg_a_u16 + 127) / 255) as u8,
        ((u16::from(bg_r) * bg_a_u16 + 127) / 255) as u8,
        bg_a,
    ];
    for chunk in bgra.chunks_exact_mut(4) {
        chunk.copy_from_slice(&bg_px);
    }

    let min_side = w.min(h);
    if spec.emblem == IconicPlaceholderEmblem::None || min_side < 12 {
        return IconicPlaceholderBitmap {
            width: w,
            height: h,
            bgra,
        };
    }

    let fg_r = f32::from(spec.foreground_rgba[0]);
    let fg_g = f32::from(spec.foreground_rgba[1]);
    let fg_b = f32::from(spec.foreground_rgba[2]);
    let fg_a = f32::from(spec.foreground_rgba[3]) / 255.0;
    if fg_a <= 0.0 {
        return IconicPlaceholderBitmap {
            width: w,
            height: h,
            bgra,
        };
    }

    let bg_rf = f32::from(bg_r);
    let bg_gf = f32::from(bg_g);
    let bg_bf = f32::from(bg_b);
    let bg_af = f32::from(bg_a) / 255.0;

    let half_extent = (f32::from(min_side as u16) * 0.22).max(6.0);
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let stroke_half_px = (half_extent * 0.085).clamp(1.0, 4.0);
    let aa_px = 1.0_f32;
    let pad = (stroke_half_px + aa_px + 2.0).ceil();

    let x0 = ((cx - half_extent - pad).floor().max(0.0)) as u32;
    let x1 = ((cx + half_extent + pad).ceil().min(w as f32)) as u32;
    let y0 = ((cy - half_extent - pad).floor().max(0.0)) as u32;
    let y1 = ((cy + half_extent + pad).ceil().min(h as f32)) as u32;

    let inv_extent = 1.0 / half_extent;
    for py in y0..y1 {
        let ny = (py as f32 + 0.5 - cy) * inv_extent;
        let row_offset = (py as usize) * (w as usize) * 4;
        for px in x0..x1 {
            let nx = (px as f32 + 0.5 - cx) * inv_extent;
            let dist_norm = match spec.emblem {
                IconicPlaceholderEmblem::None => f32::INFINITY,
                IconicPlaceholderEmblem::ShieldOutline => shield_emblem_distance(nx, ny),
                IconicPlaceholderEmblem::PadlockOutline => padlock_emblem_distance(nx, ny),
            };
            let dist_px = dist_norm * half_extent;
            let coverage = ((stroke_half_px + aa_px - dist_px) / aa_px).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                continue;
            }
            let src_a = coverage * fg_a;
            let out_a = (src_a + bg_af * (1.0 - src_a)).clamp(0.0, 1.0);
            let inv_out_a = if out_a > 1e-5 { 1.0 / out_a } else { 0.0 };
            let out_r = (fg_r * src_a + bg_rf * bg_af * (1.0 - src_a)) * inv_out_a;
            let out_g = (fg_g * src_a + bg_gf * bg_af * (1.0 - src_a)) * inv_out_a;
            let out_b = (fg_b * src_a + bg_bf * bg_af * (1.0 - src_a)) * inv_out_a;

            let idx = row_offset + (px as usize) * 4;
            bgra[idx] = (out_b * out_a).round().clamp(0.0, 255.0) as u8;
            bgra[idx + 1] = (out_g * out_a).round().clamp(0.0, 255.0) as u8;
            bgra[idx + 2] = (out_r * out_a).round().clamp(0.0, 255.0) as u8;
            bgra[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    IconicPlaceholderBitmap {
        width: w,
        height: h,
        bgra,
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct IconicCacheKey {
    spec: IconicPlaceholderSpec,
    width: u32,
    height: u32,
}

#[derive(Clone, Debug)]
struct IconicCacheEntry {
    key: IconicCacheKey,
    bitmap: IconicPlaceholderBitmap,
}

#[derive(Clone, Debug, Default)]
pub struct IconicPlaceholderCache {
    entries: Vec<IconicCacheEntry>,
    hit_count: u64,
    render_count: u64,
}

impl IconicPlaceholderCache {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            hit_count: 0,
            render_count: 0,
        }
    }

    pub fn get_or_render(
        &mut self,
        spec: IconicPlaceholderSpec,
        width: u32,
        height: u32,
    ) -> &IconicPlaceholderBitmap {
        let (w, h) = clamp_iconic_bitmap_size(width, height);
        let key = IconicCacheKey {
            spec,
            width: w,
            height: h,
        };
        if let Some(pos) = self.entries.iter().position(|entry| entry.key == key) {
            self.hit_count = self.hit_count.saturating_add(1);
            let last = self.entries.len().saturating_sub(1);
            if pos != last {
                let entry = self.entries.remove(pos);
                self.entries.push(entry);
            }
            return &self.entries[last].bitmap;
        }

        let bitmap = render_iconic_placeholder_bgra(spec, w, h);
        self.render_count = self.render_count.saturating_add(1);
        if self.entries.len() >= MAX_ICONIC_CACHE_ENTRIES {
            self.entries.remove(0);
        }
        self.entries.push(IconicCacheEntry { key, bitmap });
        let last = self.entries.len() - 1;
        &self.entries[last].bitmap
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub const fn hit_count(&self) -> u64 {
        self.hit_count
    }

    #[must_use]
    pub const fn render_count(&self) -> u64 {
        self.render_count
    }
}

#[derive(Clone, Debug, Default)]
pub struct WindowContentShieldControl {
    pub policy: WindowContentShieldPolicy,
    pub cloaked: bool,
    pub needs_clean_present_before_uncloak: bool,
    pub iconic_representation_enabled: bool,
    pub iconic_spec: IconicPlaceholderSpec,
    pub iconic_cache: IconicPlaceholderCache,
}

impl WindowContentShieldControl {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply_sync_trigger(
        &mut self,
        trigger: ContentShieldTrigger,
    ) -> ContentShieldSyncDecision {
        let decision = evaluate_content_shield_trigger(self.policy, trigger);
        if decision.apply_cloak {
            self.cloaked = true;
        }
        if decision.mark_needs_clean_present {
            self.needs_clean_present_before_uncloak = true;
        }
        if decision.activate_iconic_placeholder {
            self.iconic_representation_enabled = true;
        }
        decision
    }
}

pub fn set_window_dwm_cloaked(hwnd: isize, cloaked: bool) -> bool {
    #[cfg(windows)]
    {
        win32::set_window_dwm_cloaked(hwnd, cloaked)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, cloaked);
        false
    }
}

#[must_use]
pub fn query_window_dwm_cloak_state(hwnd: isize) -> DwmCloakState {
    #[cfg(windows)]
    {
        win32::query_window_dwm_cloak_state(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        DwmCloakState::default()
    }
}

pub fn set_window_iconic_representation(hwnd: isize, enabled: bool) -> bool {
    #[cfg(windows)]
    {
        win32::set_window_iconic_representation(hwnd, enabled)
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, enabled);
        false
    }
}

pub fn invalidate_window_iconic_bitmaps(hwnd: isize) -> bool {
    #[cfg(windows)]
    {
        win32::invalidate_window_iconic_bitmaps(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

#[cfg(windows)]
pub(crate) mod win32 {
    use core::ffi::c_void;
    use core::mem::size_of;

    use ::windows::Win32::Foundation::HWND;
    use ::windows::Win32::Graphics::Dwm::{
        DWMWA_CLOAK, DWMWA_CLOAKED, DWMWA_FORCE_ICONIC_REPRESENTATION, DWMWA_HAS_ICONIC_BITMAP,
        DwmGetWindowAttribute, DwmInvalidateIconicBitmaps, DwmSetIconicLivePreviewBitmap,
        DwmSetIconicThumbnail, DwmSetWindowAttribute,
    };
    use ::windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
        HBITMAP, HGDIOBJ,
    };
    use ::windows::core::BOOL;

    use super::{DwmCloakState, IconicPlaceholderBitmap};

    pub(crate) fn set_window_dwm_cloaked(hwnd_raw: isize, cloaked: bool) -> bool {
        if hwnd_raw == 0 {
            return false;
        }
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let value = BOOL(i32::from(cloaked));
        // SAFETY: `hwnd` 非零，`value` 为栈上有效的 4 字节 `BOOL`。
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_CLOAK,
                (&raw const value).cast::<c_void>(),
                size_of::<BOOL>() as u32,
            )
            .is_ok()
        }
    }

    pub(crate) fn query_window_dwm_cloak_state(hwnd_raw: isize) -> DwmCloakState {
        if hwnd_raw == 0 {
            return DwmCloakState::default();
        }
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let mut raw_bits: u32 = 0;
        // SAFETY: `hwnd` 非零，`raw_bits` 为栈上有效的 4 字节 `u32`。
        let ok = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&raw mut raw_bits).cast::<c_void>(),
                size_of::<u32>() as u32,
            )
            .is_ok()
        };
        if ok {
            DwmCloakState::from_raw_bits(raw_bits)
        } else {
            DwmCloakState::default()
        }
    }

    pub(crate) fn set_window_iconic_representation(hwnd_raw: isize, enabled: bool) -> bool {
        if hwnd_raw == 0 {
            return false;
        }
        let hwnd = HWND(hwnd_raw as *mut c_void);
        let value = BOOL(i32::from(enabled));
        // SAFETY: `hwnd` 非零，`value` 为栈上有效的 4 字节 `BOOL`。
        let force_ok = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_FORCE_ICONIC_REPRESENTATION,
                (&raw const value).cast::<c_void>(),
                size_of::<BOOL>() as u32,
            )
            .is_ok()
        };
        // SAFETY: 同上。
        let has_ok = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_HAS_ICONIC_BITMAP,
                (&raw const value).cast::<c_void>(),
                size_of::<BOOL>() as u32,
            )
            .is_ok()
        };
        // SAFETY: `hwnd` 非零，触发 DWM 丢弃旧缩略图缓存。
        let _ = unsafe { DwmInvalidateIconicBitmaps(hwnd) };
        force_ok && has_ok
    }

    pub(crate) fn invalidate_window_iconic_bitmaps(hwnd_raw: isize) -> bool {
        if hwnd_raw == 0 {
            return false;
        }
        let hwnd = HWND(hwnd_raw as *mut c_void);
        // SAFETY: `hwnd` 非零。
        unsafe { DwmInvalidateIconicBitmaps(hwnd).is_ok() }
    }

    fn create_bgra_dib_bitmap(bitmap: &IconicPlaceholderBitmap) -> Option<HBITMAP> {
        let expected_len = (bitmap.width as usize)
            .checked_mul(bitmap.height as usize)?
            .checked_mul(4)?;
        if bitmap.width == 0 || bitmap.height == 0 || bitmap.bgra.len() != expected_len {
            return None;
        }
        let width_i32 = i32::try_from(bitmap.width).ok()?;
        let height_i32 = i32::try_from(bitmap.height).ok()?;

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width_i32,
                biHeight: -height_i32,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut c_void = core::ptr::null_mut();
        // SAFETY: `info` 已初始化为顶向下 32-bit BGRA `BITMAPINFO`，`bits_ptr` 接收 GDI 像素缓冲指针。
        let hbm = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }
            .ok()?;
        if hbm.is_invalid() || bits_ptr.is_null() {
            if !hbm.is_invalid() {
                // SAFETY: 释放无效指针对应的临时 GDI 位图防止句柄泄漏。
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(hbm.0));
                }
            }
            return None;
        }

        // SAFETY: `CreateDIBSection` 已按 `expected_len` 字节分配连续可写像素缓冲。
        let dst = unsafe { core::slice::from_raw_parts_mut(bits_ptr.cast::<u8>(), expected_len) };
        dst.copy_from_slice(&bitmap.bgra);
        Some(hbm)
    }

    pub(crate) fn submit_iconic_thumbnail(hwnd: HWND, bitmap: &IconicPlaceholderBitmap) -> bool {
        let Some(hbm) = create_bgra_dib_bitmap(bitmap) else {
            return false;
        };
        // SAFETY: `hwnd` 与 `hbm` 均有效；DWM 会复制位图内容，调用返回后须立即释放 `hbm`。
        let ok = unsafe { DwmSetIconicThumbnail(hwnd, hbm, 0).is_ok() };
        // SAFETY: 释放临时 DIB 句柄，防止 GDI 对象泄漏。
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hbm.0));
        }
        ok
    }

    pub(crate) fn submit_iconic_live_preview(hwnd: HWND, bitmap: &IconicPlaceholderBitmap) -> bool {
        let Some(hbm) = create_bgra_dib_bitmap(bitmap) else {
            return false;
        };
        // SAFETY: `hwnd` 与 `hbm` 均有效；传 `None` 按客户区原点 `(0, 0)` 显示，返回后立即释放 `hbm`。
        let ok = unsafe { DwmSetIconicLivePreviewBitmap(hwnd, hbm, None, 0).is_ok() };
        // SAFETY: 释放临时 DIB 句柄，防止 GDI 对象泄漏。
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hbm.0));
        }
        ok
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PendingShieldLiveSync {
    pub policy: Option<WindowContentShieldPolicy>,
    pub active: Option<bool>,
    pub iconic_spec: Option<IconicPlaceholderSpec>,
    pub cloak_and_mark_needs_clean_present: bool,
    pub immediate_cloak_hide: bool,
    pub arm_cloaked_reveal: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dwm_cloak_state_distinguishes_app_from_shell_and_inherited() {
        assert!(!is_dwm_cloak_occluding_target(0));
        assert!(!is_dwm_cloak_occluding_target(WIN32_DWM_CLOAKED_APP));
        assert!(is_dwm_cloak_occluding_target(WIN32_DWM_CLOAKED_SHELL));
        assert!(is_dwm_cloak_occluding_target(WIN32_DWM_CLOAKED_INHERITED));
        assert!(is_dwm_cloak_occluding_target(
            WIN32_DWM_CLOAKED_APP | WIN32_DWM_CLOAKED_SHELL
        ));
        assert!(is_dwm_cloak_occluding_target(
            WIN32_DWM_CLOAKED_APP | WIN32_DWM_CLOAKED_INHERITED
        ));

        let app_only = DwmCloakState::from_raw_bits(WIN32_DWM_CLOAKED_APP);
        assert!(app_only.is_any_cloaked());
        assert!(app_only.is_app_only_cloaked());
        assert!(!app_only.is_external_cloaked());
        assert_eq!(app_only.raw_bits(), WIN32_DWM_CLOAKED_APP);

        let mixed = DwmCloakState::from_raw_bits(WIN32_DWM_CLOAKED_APP | WIN32_DWM_CLOAKED_SHELL);
        assert!(mixed.is_any_cloaked());
        assert!(!mixed.is_app_only_cloaked());
        assert!(mixed.is_external_cloaked());
        assert_eq!(
            mixed.raw_bits(),
            WIN32_DWM_CLOAKED_APP | WIN32_DWM_CLOAKED_SHELL
        );
    }

    #[test]
    fn default_policy_is_zero_intrusion_and_selective_triggers_work() {
        let disabled = WindowContentShieldPolicy::disabled();
        assert!(!disabled.is_any_enabled());
        assert!(!disabled.should_intercept_nc_minimize());
        for trigger in [
            ContentShieldTrigger::Minimized,
            ContentShieldTrigger::SessionLocked,
            ContentShieldTrigger::PowerSuspending,
        ] {
            assert_eq!(
                evaluate_content_shield_trigger(disabled, trigger),
                ContentShieldSyncDecision::none()
            );
        }

        let policy = WindowContentShieldPolicy {
            cloak_on_minimize: true,
            cloak_on_session_lock: true,
            cloak_on_power_suspend: false,
            intercept_nc_minimize_button: false,
            enable_iconic_placeholder_on_trigger: true,
        };
        assert!(policy.is_any_enabled());
        assert!(policy.should_intercept_nc_minimize());

        let min_decision = evaluate_content_shield_trigger(policy, ContentShieldTrigger::Minimized);
        assert_eq!(
            min_decision,
            ContentShieldSyncDecision {
                apply_cloak: true,
                mark_needs_clean_present: true,
                activate_iconic_placeholder: true,
            }
        );
        let lock_decision =
            evaluate_content_shield_trigger(policy, ContentShieldTrigger::SessionLocked);
        assert!(lock_decision.is_active());
        let suspend_decision =
            evaluate_content_shield_trigger(policy, ContentShieldTrigger::PowerSuspending);
        assert_eq!(suspend_decision, ContentShieldSyncDecision::none());
    }

    #[test]
    fn decode_thumbnail_lparam_uses_hiword_width_and_loword_height() {
        let lparam: isize = ((240usize << 16) | 135usize) as isize;
        assert_eq!(decode_dwm_iconic_thumbnail_max_size(lparam), (240, 135));
        assert_eq!(clamp_iconic_bitmap_size(0, 0), (1, 1));
        assert_eq!(
            clamp_iconic_bitmap_size(4096, 2048),
            (MAX_ICONIC_BITMAP_DIMENSION, MAX_ICONIC_BITMAP_DIMENSION)
        );
    }

    #[test]
    fn iconic_placeholder_renders_bgra_emblem_and_caches_by_spec_and_size() {
        let spec = IconicPlaceholderSpec::new(
            [20, 30, 40, 255],
            [220, 230, 240, 255],
            IconicPlaceholderEmblem::ShieldOutline,
        );
        let mut cache = IconicPlaceholderCache::new();
        let first = cache.get_or_render(spec, 160, 100).clone();
        assert_eq!(first.width, 160);
        assert_eq!(first.height, 100);
        assert_eq!(first.bgra.len(), 160 * 100 * 4);
        assert_eq!(cache.render_count(), 1);
        assert_eq!(cache.hit_count(), 0);

        assert_eq!(&first.bgra[0..4], &[40, 30, 20, 255]);
        let has_emblem_pixel = first.bgra.chunks_exact(4).any(|px| px != [40, 30, 20, 255]);
        assert!(has_emblem_pixel);

        let second = cache.get_or_render(spec, 160, 100);
        assert_eq!(second, &first);
        assert_eq!(cache.render_count(), 1);
        assert_eq!(cache.hit_count(), 1);

        let solid = IconicPlaceholderSpec::solid([12, 34, 56, 255]);
        let solid_bmp = cache.get_or_render(solid, 64, 48);
        assert!(
            solid_bmp
                .bgra
                .chunks_exact(4)
                .all(|px| px == [56, 34, 12, 255])
        );
        assert_eq!(cache.render_count(), 2);

        let padlock = IconicPlaceholderSpec::new(
            [18, 22, 28, 255],
            [210, 215, 225, 255],
            IconicPlaceholderEmblem::PadlockOutline,
        );
        let padlock_bmp = cache.get_or_render(padlock, 128, 96);
        assert!(
            padlock_bmp
                .bgra
                .chunks_exact(4)
                .any(|px| px != [28, 22, 18, 255])
        );
    }

    #[test]
    fn non_windows_or_null_hwnd_wrappers_degrade_safely() {
        assert!(!set_window_dwm_cloaked(0, true));
        assert_eq!(query_window_dwm_cloak_state(0), DwmCloakState::default());
        assert!(!set_window_iconic_representation(0, true));
        assert!(!invalidate_window_iconic_bitmaps(0));
    }
}
