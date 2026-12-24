//! 离屏捕获分级策略（L1 共享显存零拷贝 / L2 Staging CPU 回读）与异常快照重建契约。
//!
//! 本模块不依赖任何平台 API，可在全平台无头单元测试中直接验证分级与恢复逻辑。

use std::fmt::Write as _;

use crate::validation::{MAX_RECOVERY_SNAPSHOT_JSON_BYTES, validate_navigation_url};

/// 页面恢复脚本允许注入的最大滚动像素与媒体时间戳上限，防止异常极大浮点输出冗长字面量。
const MAX_RESTORE_NUMERIC_VALUE: f64 = 1.0e7;

/// `DXGI_ERROR_DEVICE_REMOVED` HRESULT（`0x887A_0005`）。
pub const DXGI_ERROR_DEVICE_REMOVED_HR: i32 = -2_005_270_523;
/// `DXGI_ERROR_DEVICE_RESET` HRESULT（`0x887A_0007`）。
pub const DXGI_ERROR_DEVICE_RESET_HR: i32 = -2_005_270_521;

/// 内置纹理模式的离屏帧捕获层级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OffscreenCaptureTier {
    /// L1：D3D11 共享纹理 NT Handle + `VK_KHR_external_memory_win32` 零拷贝导入 `unbound-gpu`。
    SharedTextureL1,
    /// L2：D3D11 Staging 纹理 `CopyResource` + `Map(READ)` CPU 回读（无物理 GPU 或 LUID 不匹配时的平滑降级）。
    StagingReadbackL2,
}

/// 离屏捕获 RGBA8 CPU 回读策略。
///
/// 用于控制当 L1 共享显存路径激活时，是否仍然同步产出 CPU 可消费的 RGBA8 帧供
/// `WebViewHost::take_latest_frame()` 使用，避免上层未接入 L1 导入时出现静默白屏。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CaptureReadbackPolicy {
    /// 默认策略：始终保障 `take_latest_frame()` 稳定产出有效 RGBA8 帧（即便 L1 共享纹理已激活）。
    #[default]
    AlwaysRgba8,
    /// L1 零拷贝优先：仅在 L1 不可用或降级至 L2 时执行 Staging CPU 回读。
    L1ZeroCopyPreferred,
}

impl CaptureReadbackPolicy {
    /// 判断在给定 L1 共享租约是否激活的情况下，当前帧是否需要执行 L2 Staging RGBA8 回读。
    #[must_use]
    pub const fn should_readback_rgba8(self, l1_lease_active: bool) -> bool {
        match self {
            Self::AlwaysRgba8 => true,
            Self::L1ZeroCopyPreferred => !l1_lease_active,
        }
    }
}

/// 判定是否启用 L1 共享显存零拷贝路径的输入条件快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct L1InteropEligibility {
    /// D3D11 设备绑定的 DXGI 适配器 LUID（8 字节小端序）。
    pub d3d11_adapter_luid: Option<[u8; 8]>,
    /// `unbound-gpu` 物理设备导出的 Vulkan `deviceLUID`（8 字节小端序）。
    pub vulkan_device_luid: Option<[u8; 8]>,
    /// Vulkan 逻辑设备是否已启用 `VK_KHR_external_memory_win32`。
    pub vulkan_supports_external_memory_win32: bool,
    /// Vulkan 逻辑设备是否已启用 `VK_KHR_win32_keyed_mutex` 或 `VK_KHR_external_semaphore_win32`。
    pub vulkan_supports_win32_sync: bool,
    /// D3D11 共享纹理 NT Handle 是否成功创建。
    pub d3d11_shared_handle_ready: bool,
}

/// 分级决策结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureTierDecision {
    /// 最终生效的离屏捕获层级。
    pub tier: OffscreenCaptureTier,
    /// 若发生降级至 L2，给出简洁的英文诊断原因。
    pub fallback_reason: Option<&'static str>,
}

/// 根据 D3D11 与 Vulkan 能力快照决定采用 L1 共享显存零拷贝还是 L2 CPU 回读。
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

/// 导出给 `unbound-gpu` 的 L1 D3D11 共享纹理描述（`Bgra8Unorm` + NT Handle + KeyedMutex）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedTextureExportInfo {
    /// 共享纹理宽度（像素）。
    pub width: u32,
    /// 共享纹理高度（像素）。
    pub height: u32,
    /// Win32 NT Handle 原始值（`HANDLE` 强转为 `isize`）。
    pub nt_handle: isize,
    /// 对应的 DXGI 适配器 LUID（8 字节小端序）。
    pub adapter_luid: [u8; 8],
    /// KeyedMutex 采集端释放/消费端获取使用的键值。
    pub keyed_mutex_key: u64,
    /// 帧代次编号。
    pub generation: u64,
}

/// 判断 COM / DXGI HRESULT 是否表示 GPU 设备丢失或重置。
#[must_use]
pub const fn is_device_removed_hresult(hresult: i32) -> bool {
    hresult == DXGI_ERROR_DEVICE_REMOVED_HR || hresult == DXGI_ERROR_DEVICE_RESET_HR
}

/// COM 异常或设备丢失时，经 `ExecuteScript` 提取的轻量页面恢复快照。
#[derive(Debug, Clone, PartialEq)]
pub struct PageRecoverySnapshot {
    /// 当前页面 URL。
    pub url: String,
    /// 页面水平滚动位置。
    pub scroll_x: f64,
    /// 页面垂直滚动位置。
    pub scroll_y: f64,
    /// 首个活跃 `<video>` 元素的播放时间戳（秒）。
    pub video_time_sec: Option<f64>,
    /// 首个活跃 `<video>` 元素是否处于暂停态。
    pub video_paused: Option<bool>,
}

/// 用于经 `ICoreWebView2::ExecuteScript` 采集轻量页面状态的只读脚本。
pub const CAPTURE_RECOVERY_SNAPSHOT_JS: &str = r#"(() => {
  const v = document.querySelector('video');
  const sx = Number.isFinite(window.scrollX) ? window.scrollX : 0;
  const sy = Number.isFinite(window.scrollY) ? window.scrollY : 0;
  const vt = v && Number.isFinite(v.currentTime) ? v.currentTime : -1;
  const vp = v ? (v.paused ? 1 : 0) : -1;
  return [location.href, sx, sy, vt, vp].join('\n');
})()"#;

impl PageRecoverySnapshot {
    /// 解析 `ExecuteScript` 返回的 JSON 字符串字面量并还原为 [`PageRecoverySnapshot`]。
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

    /// 生成重建 Controller 后恢复滚动位置与媒体播放进度的注入脚本。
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

/// 读取 4 位十六进制 `\uXXXX` 码元。
fn parse_hex_u16(chars: &mut std::str::Chars<'_>) -> Option<u16> {
    let mut value: u16 = 0;
    for _ in 0..4 {
        let digit = chars.next()?.to_digit(16)?;
        value = (value << 4) | u16::try_from(digit).ok()?;
    }
    Some(value)
}

/// 零依赖解码 `ExecuteScript` 返回的 JSON 字符串字面量（如 `"https://...\n0\n777\n..."`）。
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
                    // 高代理项后必须紧跟 `\uXXXX` 低代理项。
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
                    // 拒绝孤立低代理项。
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
