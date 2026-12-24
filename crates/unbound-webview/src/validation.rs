//! WebView 导航 URL、HTML 载荷、虚拟主机映射与输入事件的统一安全边界校验。
//!
//! 本模块供 [`crate::MockWebViewHost`]、[`crate::PageRecoverySnapshot`] 及 Windows
//! `WebView2Host` 共享，确保所有后端执行一致的白名单与长度/路径安全护栏。

use std::path::{Component, Path};

use crate::error::{WebViewError, WebViewResult};
use crate::types::WebViewMouseEvent;

/// 常规导航 URL（`http://`、`https://`、`about:`）允许的最大字节长度（64 KiB）。
pub(crate) const MAX_URL_BYTES: usize = 64 * 1024;

/// `data:` URL 允许的最大字节长度（2 MiB，兼容内联 HTML/图片预览并防 OOM）。
pub(crate) const MAX_DATA_URL_BYTES: usize = 2 * 1024 * 1024;

/// `navigate_to_html` 允许的最大 HTML 载荷字节长度（2 MiB，对齐 WebView2 `NavigateToString` 上限）。
pub(crate) const MAX_HTML_BYTES: usize = 2 * 1024 * 1024;

/// `ExecuteScript` 恢复快照 JSON 载荷允许的最大字节长度（64 KiB，防恶意页面超大返回导致 OOM）。
pub(crate) const MAX_RECOVERY_SNAPSHOT_JSON_BYTES: usize = 64 * 1024;

/// 虚拟主机域名允许的最大字节长度（遵循 RFC 1035 DNS 域名上限）。
pub(crate) const MAX_VIRTUAL_HOST_LEN: usize = 253;

/// 虚拟主机单个 DNS 标签允许的最大字节长度（遵循 RFC 1035 标签上限）。
const MAX_VIRTUAL_HOST_LABEL_LEN: usize = 63;

/// 单边物理像素视口上限（16K，防止异常大尺寸导致离屏 RGBA8 帧分配 OOM）。
pub(crate) const MAX_VIEWPORT_DIMENSION: u32 = 16_384;

/// 判断 URL 是否以 ASCII 大小写不敏感的白名单协议开头，并返回是否为 `data:` 协议。
fn match_allowed_url_scheme(trimmed: &str) -> Option<bool> {
    let bytes = trimmed.as_bytes();
    let is_standard = (bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://"))
        || (bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://"))
        || (bytes.len() >= 6 && bytes[..6].eq_ignore_ascii_case(b"about:"));
    if is_standard {
        Some(false)
    } else if bytes.len() >= 5 && bytes[..5].eq_ignore_ascii_case(b"data:") {
        Some(true)
    } else {
        None
    }
}

/// 校验导航 URL 语法、协议白名单、控制字符与字节长度上限。
///
/// 仅允许 `https://`、`http://`、`about:` 与 `data:`（ASCII 大小写不敏感），
/// 显式阻断 `javascript:`、`file://`、`vbscript:`、`blob:` 等高危协议与控制字符。
pub(crate) fn validate_navigation_url(url: &str) -> WebViewResult<()> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(WebViewError::InvalidUrl {
            url: url.to_owned(),
            reason: String::from("url must not be empty"),
        });
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Err(WebViewError::InvalidUrl {
            url: String::from("<redacted-control-chars>"),
            reason: String::from("url must not contain ASCII control characters"),
        });
    }
    let Some(is_data_url) = match_allowed_url_scheme(trimmed) else {
        return Err(WebViewError::InvalidUrl {
            url: url.to_owned(),
            reason: String::from("unsupported or missing url scheme"),
        });
    };
    let max_bytes = if is_data_url {
        MAX_DATA_URL_BYTES
    } else {
        MAX_URL_BYTES
    };
    if trimmed.len() > max_bytes {
        return Err(WebViewError::InvalidUrl {
            url: String::from("<url-exceeds-limit>"),
            reason: format!(
                "url length {} exceeds maximum allowed {} bytes",
                trimmed.len(),
                max_bytes
            ),
        });
    }
    Ok(())
}

/// 校验 `navigate_to_html` 内存 HTML 载荷（禁止内嵌 NUL 字节并限制最大体积）。
pub(crate) fn validate_html_payload(html: &str) -> WebViewResult<()> {
    if html.len() > MAX_HTML_BYTES {
        return Err(WebViewError::BackendFailure {
            reason: format!(
                "html payload length {} exceeds maximum allowed {} bytes",
                html.len(),
                MAX_HTML_BYTES
            ),
        });
    }
    if html.as_bytes().contains(&0) {
        return Err(WebViewError::BackendFailure {
            reason: String::from("html payload must not contain embedded NUL bytes"),
        });
    }
    Ok(())
}

/// 校验虚拟主机名语法（裸 DNS 主机名，禁止协议头、端口、路径、控制字符与非法标签）。
pub(crate) fn validate_virtual_host_name(host_name: &str) -> WebViewResult<()> {
    let trimmed = host_name.trim();
    if trimmed.is_empty() {
        return Err(WebViewError::InvalidVirtualHost {
            host_name: host_name.to_owned(),
            reason: String::from("virtual host name must not be empty"),
        });
    }
    if trimmed.len() > MAX_VIRTUAL_HOST_LEN {
        return Err(WebViewError::InvalidVirtualHost {
            host_name: host_name.to_owned(),
            reason: format!(
                "virtual host name length {} exceeds maximum {MAX_VIRTUAL_HOST_LEN}",
                trimmed.len()
            ),
        });
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Err(WebViewError::InvalidVirtualHost {
            host_name: String::from("<redacted-control-chars>"),
            reason: String::from("virtual host name must not contain control characters"),
        });
    }
    if trimmed.contains("://")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('@')
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(WebViewError::InvalidVirtualHost {
            host_name: host_name.to_owned(),
            reason: String::from(
                "virtual host name must be a bare host without scheme, port, or path",
            ),
        });
    }
    if trimmed.starts_with('.') || trimmed.ends_with('.') {
        return Err(WebViewError::InvalidVirtualHost {
            host_name: host_name.to_owned(),
            reason: String::from("virtual host name must not start or end with a dot"),
        });
    }
    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > MAX_VIRTUAL_HOST_LABEL_LEN {
            return Err(WebViewError::InvalidVirtualHost {
                host_name: host_name.to_owned(),
                reason: String::from("virtual host name contains an empty or overlong DNS label"),
            });
        }
        if label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(WebViewError::InvalidVirtualHost {
                host_name: host_name.to_owned(),
                reason: String::from("virtual host name contains invalid hostname characters"),
            });
        }
    }
    Ok(())
}

/// 校验虚拟主机映射的本地目录路径（非空、无内嵌 NUL 且禁止 `..` 路径穿越段）。
pub(crate) fn validate_virtual_host_folder(
    host_name: &str,
    folder_path: &Path,
) -> WebViewResult<()> {
    if folder_path.as_os_str().is_empty() {
        return Err(WebViewError::InvalidVirtualHost {
            host_name: host_name.to_owned(),
            reason: String::from("folder path must not be empty"),
        });
    }
    if folder_path.to_string_lossy().as_bytes().contains(&0) {
        return Err(WebViewError::InvalidVirtualHost {
            host_name: host_name.to_owned(),
            reason: String::from("folder path must not contain NUL bytes"),
        });
    }
    if folder_path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(WebViewError::InvalidVirtualHost {
            host_name: host_name.to_owned(),
            reason: String::from("folder path must not contain parent directory traversal ('..')"),
        });
    }
    Ok(())
}

/// 校验鼠标与滚轮输入事件中的浮点坐标与增量均为有限值，防止 `NaN`/`Inf` 污染宿主坐标转换。
pub(crate) fn validate_mouse_event(event: WebViewMouseEvent) -> WebViewResult<()> {
    let valid = match event {
        WebViewMouseEvent::Move { x, y, .. }
        | WebViewMouseEvent::ButtonDown { x, y, .. }
        | WebViewMouseEvent::ButtonUp { x, y, .. } => x.is_finite() && y.is_finite(),
        WebViewMouseEvent::Wheel {
            delta_x,
            delta_y,
            x,
            y,
            ..
        } => delta_x.is_finite() && delta_y.is_finite() && x.is_finite() && y.is_finite(),
        WebViewMouseEvent::Leave => true,
    };
    if !valid {
        return Err(WebViewError::InputRejected {
            reason: String::from("mouse input coordinates and deltas must be finite"),
        });
    }
    Ok(())
}
