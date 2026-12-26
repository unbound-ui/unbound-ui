use std::fmt::Write as _;

use crate::validation::{MAX_RECOVERY_SNAPSHOT_JSON_BYTES, validate_navigation_url};

const MAX_RESTORE_NUMERIC_VALUE: f64 = 1.0e7;

pub const DXGI_ERROR_DEVICE_REMOVED_HR: i32 = -2_005_270_523;
pub const DXGI_ERROR_DEVICE_RESET_HR: i32 = -2_005_270_521;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OffscreenCaptureTier {
    SharedTextureL1,
    StagingReadbackL2,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CaptureReadbackPolicy {
    #[default]
    AlwaysRgba8,
    L1ZeroCopyPreferred,
}

impl CaptureReadbackPolicy {
    #[must_use]
    pub const fn should_readback_rgba8(self, l1_lease_active: bool) -> bool {
        match self {
            Self::AlwaysRgba8 => true,
            Self::L1ZeroCopyPreferred => !l1_lease_active,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct L1InteropEligibility {
    pub d3d11_adapter_luid: Option<[u8; 8]>,
    pub vulkan_device_luid: Option<[u8; 8]>,
    pub vulkan_supports_external_memory_win32: bool,
    pub vulkan_supports_win32_sync: bool,
    pub d3d11_shared_handle_ready: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureTierDecision {
    pub tier: OffscreenCaptureTier,
    pub fallback_reason: Option<&'static str>,
}

#[must_use]
pub fn select_offscreen_capture_tier(eligibility: L1InteropEligibility) -> CaptureTierDecision {
    let Some(d3d_luid) = eligibility.d3d11_adapter_luid else {
        return CaptureTierDecision {
            tier: OffscreenCaptureTier::StagingReadbackL2,
            fallback_reason: Some("d3d11_adapter_luid_unavailable"),
        };
    };
    let Some(vk_luid) = eligibility.vulkan_device_luid else {
        return CaptureTierDecision {
            tier: OffscreenCaptureTier::StagingReadbackL2,
            fallback_reason: Some("vulkan_device_luid_unavailable"),
        };
    };
    if u64::from_le_bytes(d3d_luid) == 0 || d3d_luid != vk_luid {
        return CaptureTierDecision {
            tier: OffscreenCaptureTier::StagingReadbackL2,
            fallback_reason: Some("adapter_luid_mismatch"),
        };
    }
    if !eligibility.vulkan_supports_external_memory_win32 {
        return CaptureTierDecision {
            tier: OffscreenCaptureTier::StagingReadbackL2,
            fallback_reason: Some("missing_vk_khr_external_memory_win32"),
        };
    }
    if !eligibility.vulkan_supports_win32_sync {
        return CaptureTierDecision {
            tier: OffscreenCaptureTier::StagingReadbackL2,
            fallback_reason: Some("missing_vk_win32_sync_extension"),
        };
    }
    if !eligibility.d3d11_shared_handle_ready {
        return CaptureTierDecision {
            tier: OffscreenCaptureTier::StagingReadbackL2,
            fallback_reason: Some("d3d11_shared_handle_creation_failed"),
        };
    }
    CaptureTierDecision {
        tier: OffscreenCaptureTier::SharedTextureL1,
        fallback_reason: None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedTextureExportInfo {
    pub width: u32,
    pub height: u32,
    pub nt_handle: isize,
    pub adapter_luid: [u8; 8],
    pub keyed_mutex_key: u64,
    pub generation: u64,
}

#[must_use]
pub const fn is_device_removed_hresult(hresult: i32) -> bool {
    hresult == DXGI_ERROR_DEVICE_REMOVED_HR || hresult == DXGI_ERROR_DEVICE_RESET_HR
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageRecoverySnapshot {
    pub url: String,
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub video_time_sec: Option<f64>,
    pub video_paused: Option<bool>,
}

pub const CAPTURE_RECOVERY_SNAPSHOT_JS: &str = r#"(() => {
  const v = document.querySelector('video');
  const sx = Number.isFinite(window.scrollX) ? window.scrollX : 0;
  const sy = Number.isFinite(window.scrollY) ? window.scrollY : 0;
  const vt = v && Number.isFinite(v.currentTime) ? v.currentTime : -1;
  const vp = v ? (v.paused ? 1 : 0) : -1;
  return [location.href, sx, sy, vt, vp].join('\n');
})()"#;

impl PageRecoverySnapshot {
    #[must_use]
    pub fn parse_execute_script_result(raw_json_literal: &str) -> Option<Self> {
        if raw_json_literal.len() > MAX_RECOVERY_SNAPSHOT_JSON_BYTES {
            return None;
        }
        let decoded = unescape_json_string_literal(raw_json_literal)?;
        let mut lines = decoded.split('\n');
        let url = lines.next()?.trim().to_owned();
        if url.is_empty() || validate_navigation_url(&url).is_err() {
            return None;
        }
        let scroll_x = lines.next()?.trim().parse::<f64>().ok()?;
        let scroll_y = lines.next()?.trim().parse::<f64>().ok()?;
        let raw_vt = lines.next()?.trim().parse::<f64>().ok()?;
        let raw_vp = lines.next()?.trim().parse::<i32>().ok()?;
        let video_time_sec = if raw_vt >= 0.0 && raw_vt.is_finite() {
            Some(raw_vt.min(MAX_RESTORE_NUMERIC_VALUE))
        } else {
            None
        };
        let video_paused = match raw_vp {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        };
        Some(Self {
            url,
            scroll_x: if scroll_x.is_finite() {
                scroll_x.clamp(0.0, MAX_RESTORE_NUMERIC_VALUE)
            } else {
                0.0
            },
            scroll_y: if scroll_y.is_finite() {
                scroll_y.clamp(0.0, MAX_RESTORE_NUMERIC_VALUE)
            } else {
                0.0
            },
            video_time_sec,
            video_paused,
        })
    }

    #[must_use]
    pub fn build_restore_script(&self) -> String {
        let sx = if self.scroll_x.is_finite() {
            self.scroll_x.clamp(0.0, MAX_RESTORE_NUMERIC_VALUE)
        } else {
            0.0
        };
        let sy = if self.scroll_y.is_finite() {
            self.scroll_y.clamp(0.0, MAX_RESTORE_NUMERIC_VALUE)
        } else {
            0.0
        };
        let mut script = String::with_capacity(192);
        let _ = write!(script, "(() => {{ window.scrollTo({sx:.2}, {sy:.2});");
        if let Some(vt) = self.video_time_sec.filter(|t| t.is_finite() && *t >= 0.0) {
            let clamped_vt = vt.min(MAX_RESTORE_NUMERIC_VALUE);
            let _ = write!(
                script,
                " const v = document.querySelector('video'); if (v) {{ try {{ v.currentTime = {clamped_vt:.3}; }} catch (_) {{}}"
            );
            if self.video_paused == Some(false) {
                script.push_str(" v.play().catch(() => {});");
            }
            script.push_str(" }");
        }
        script.push_str(" })();");
        script
    }
}

fn parse_hex_u16(chars: &mut std::str::Chars<'_>) -> Option<u16> {
    let mut value: u16 = 0;
    for _ in 0..4 {
        let digit = chars.next()?.to_digit(16)?;
        value = (value << 4) | u16::try_from(digit).ok()?;
    }
    Some(value)
}

fn unescape_json_string_literal(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let inner = trimmed.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let esc = chars.next()?;
        match esc {
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            '/' => out.push('/'),
            'b' => out.push('\u{0008}'),
            'f' => out.push('\u{000C}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'u' => {
                let code = parse_hex_u16(&mut chars)?;
                if (0xD800..=0xDBFF).contains(&code) {
                    if chars.next()? != '\\' || chars.next()? != 'u' {
                        return None;
                    }
                    let low = parse_hex_u16(&mut chars)?;
                    if !(0xDC00..=0xDFFF).contains(&low) {
                        return None;
                    }
                    let combined =
                        0x10000 + ((u32::from(code - 0xD800) << 10) | u32::from(low - 0xDC00));
                    out.push(char::from_u32(combined)?);
                } else if (0xDC00..=0xDFFF).contains(&code) {
                    return None;
                } else {
                    out.push(char::from_u32(u32::from(code))?);
                }
            }
            _ => return None,
        }
    }
    Some(out)
}
