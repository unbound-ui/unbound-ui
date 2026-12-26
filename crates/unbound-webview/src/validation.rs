use std::path::{Component, Path};

use crate::error::{WebViewError, WebViewResult};
use crate::types::WebViewMouseEvent;

pub(crate) const MAX_URL_BYTES: usize = 64 * 1024;

pub(crate) const MAX_DATA_URL_BYTES: usize = 2 * 1024 * 1024;

pub(crate) const MAX_HTML_BYTES: usize = 2 * 1024 * 1024;

pub(crate) const MAX_RECOVERY_SNAPSHOT_JSON_BYTES: usize = 64 * 1024;

pub(crate) const MAX_VIRTUAL_HOST_LEN: usize = 253;

const MAX_VIRTUAL_HOST_LABEL_LEN: usize = 63;

pub(crate) const MAX_VIEWPORT_DIMENSION: u32 = 16_384;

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
