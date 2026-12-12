//! Windows 真机 WebView2 双模式离屏捕获、零重载热切、截屏、休眠与崩溃熔断冒烟测试。
//!
//! 仅在 `windows` 平台且启用 `webview2` feature 时编译执行。

#![cfg(all(target_os = "windows", feature = "webview2"))]

use std::fs;
use std::time::{Duration, Instant};

use unbound_webview::{
    OffscreenCaptureTier, ProcessFailureKind, WebView2Host, WebView2HostConfig,
    WebViewCreateOptions, WebViewError, WebViewEvent, WebViewHost, WebViewLifecycleState,
    WebViewModifiers, WebViewMouseEvent, WebViewPreviewPng, WebViewRenderMode,
    WebViewRuntimeAvailability, WebViewViewport, detect_runtime_availability,
};

const TEST_HTML: &str = r#"<!doctype html>
<html>
<head>
<meta charset="utf-8" />
<style>
  html, body {
    margin: 0;
    padding: 0;
    background: linear-gradient(135deg, #0b3d91 0%, #16a34a 50%, #f59e0b 100%);
    color: #ffffff;
    font-family: Segoe UI, sans-serif;
    min-height: 2400px;
  }
  .banner {
    padding: 24px;
    font-size: 28px;
    font-weight: 700;
  }
</style>
</head>
<body>
  <div class="banner">Unbound UI WebView2 Dual-Mode Smoke</div>
  <script>
    window.__sessionId = 'sess-' + Math.random().toString(36).slice(2, 10);
    window.__moveCount = 0;
    window.addEventListener('mousemove', () => { window.__moveCount += 1; });
  </script>
</body>
</html>"#;

fn wait_for_non_black_frame(
    host: &mut WebView2Host,
    timeout: Duration,
) -> unbound_webview::WebViewFrame {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        host.pump_messages(Duration::from_millis(25));
        if let Some(frame) = host.take_latest_frame() {
            if frame.is_valid()
                && frame
                    .pixels_rgba8
                    .chunks_exact(4)
                    .any(|px| px[0] > 8 || px[1] > 8 || px[2] > 8)
            {
                return frame;
            }
        }
    }
    panic!("timed out waiting for non-black offscreen WGC frame");
}

#[test]
fn windows_webview2_e2e_offscreen_capture_hotswap_preview_suspend_and_breaker() {
    let availability = detect_runtime_availability();
    let WebViewRuntimeAvailability::Ready { browser_version } = availability else {
        eprintln!(
            "skipping WebView2 live smoke test because runtime is not installed: {availability:?}"
        );
        return;
    };
    assert!(!browser_version.trim().is_empty());

    // 1. 隐私模式不得向常规 Profile 目录写入任何文件。
    let forbidden_profile_dir = std::env::temp_dir().join(format!(
        "unbound-webview2-forbidden-profile-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&forbidden_profile_dir);
    fs::create_dir_all(&forbidden_profile_dir).expect("create temp forbidden profile dir");

    let config = WebView2HostConfig::new(
        WebViewCreateOptions::default()
            .with_viewport(WebViewViewport::new(640, 360, 1.0))
            .with_private(true)
            .with_profile_dir(&forbidden_profile_dir)
            .with_default_muted(true),
    );
    let mut host = WebView2Host::new(config).expect("WebView2Host creation should succeed");
    assert!(host.is_private());
    assert!(host.is_muted());
    assert_eq!(host.render_mode(), WebViewRenderMode::EmbeddedTexture);
    assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Active);

    let forbidden_entries = fs::read_dir(&forbidden_profile_dir)
        .expect("read forbidden profile dir")
        .count();
    assert_eq!(
        forbidden_entries, 0,
        "InPrivate mode must not persist any files into regular profile_dir"
    );
    let _ = fs::remove_dir_all(&forbidden_profile_dir);

    // 2. 加载测试 HTML 并验证离屏捕获（无物理 GPU 时平滑降级至 L2 Staging CPU 回读）。
    host.navigate_to_html(TEST_HTML)
        .expect("navigate_to_html should succeed");
    assert!(
        host.wait_for_navigation_completed(Duration::from_secs(10)),
        "navigation should complete within 10s"
    );

    let frame_before = wait_for_non_black_frame(&mut host, Duration::from_secs(10));
    assert!(frame_before.width > 0 && frame_before.height > 0);
    assert!(matches!(
        host.active_capture_tier(),
        Some(OffscreenCaptureTier::SharedTextureL1 | OffscreenCaptureTier::StagingReadbackL2)
    ));

    // 3. 记录 JS 会话 ID 与滚动位置，验证双向零重载热切保持 DOM 与滚动不丢失。
    let session_before = host
        .execute_script("window.__sessionId")
        .expect("read __sessionId before hotswap");
    let _ = host
        .execute_script("window.scrollTo(0, 420); window.scrollY")
        .expect("scroll page before hotswap");
    host.pump_messages(Duration::from_millis(80));
    let scroll_before = host
        .execute_script("String(Math.round(window.scrollY))")
        .expect("read scrollY before hotswap");
    assert_eq!(scroll_before, "\"420\"");

    // 转发鼠标移动输入，确认 SendMouseInput COM 调用成功。
    host.send_mouse_input(WebViewMouseEvent::Move {
        x: 120.0,
        y: 80.0,
        modifiers: WebViewModifiers::default(),
    })
    .expect("SendMouseInput Move should succeed");

    // EmbeddedTexture -> ChildWindow 热切
    host.set_render_mode(WebViewRenderMode::ChildWindow)
        .expect("hotswap to ChildWindow should succeed");
    assert_eq!(host.render_mode(), WebViewRenderMode::ChildWindow);
    host.pump_messages(Duration::from_millis(120));

    let session_in_child = host
        .execute_script("window.__sessionId")
        .expect("read __sessionId in ChildWindow");
    let scroll_in_child = host
        .execute_script("String(Math.round(window.scrollY))")
        .expect("read scrollY in ChildWindow");
    assert_eq!(
        session_in_child, session_before,
        "DOM session must survive EmbeddedTexture -> ChildWindow hotswap"
    );
    assert_eq!(
        scroll_in_child, scroll_before,
        "scroll position must survive EmbeddedTexture -> ChildWindow hotswap"
    );

    // ChildWindow -> EmbeddedTexture 热切
    host.set_render_mode(WebViewRenderMode::EmbeddedTexture)
        .expect("hotswap back to EmbeddedTexture should succeed");
    assert_eq!(host.render_mode(), WebViewRenderMode::EmbeddedTexture);

    let session_after = host
        .execute_script("window.__sessionId")
        .expect("read __sessionId after return hotswap");
    let scroll_after = host
        .execute_script("String(Math.round(window.scrollY))")
        .expect("read scrollY after return hotswap");
    assert_eq!(
        session_after, session_before,
        "DOM session must survive ChildWindow -> EmbeddedTexture hotswap"
    );
    assert_eq!(
        scroll_after, scroll_before,
        "scroll position must survive ChildWindow -> EmbeddedTexture hotswap"
    );

    let frame_after = wait_for_non_black_frame(&mut host, Duration::from_secs(10));
    assert!(frame_after.width > 0 && frame_after.height > 0);

    // 4. 验证 CapturePreview(PNG) 产出合法 PNG 字节流。
    let preview = host
        .capture_preview_png()
        .expect("CapturePreview(PNG) should succeed");
    assert!(preview.has_png_signature());
    assert_eq!(&preview.bytes[0..8], &WebViewPreviewPng::PNG_SIGNATURE);
    assert!(preview.bytes.len() > 64);

    // 5. 验证 TrySuspend 同步停止 WGC 抓帧，Resume 后恢复。
    let suspended = host.try_suspend().expect("try_suspend should succeed");
    if suspended {
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Suspended);
        assert_eq!(host.take_latest_frame(), None);
        host.resume().expect("resume should succeed");
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Active);
    }

    // 6. 验证连续 3 次 ProcessFailed 触发熔断终态。
    let _ = host.drain_events();
    assert_eq!(
        host.handle_process_failure(ProcessFailureKind::RenderProcessExited),
        WebViewLifecycleState::Active
    );
    assert_eq!(
        host.handle_process_failure(ProcessFailureKind::GpuProcessExited),
        WebViewLifecycleState::Active
    );
    assert_eq!(
        host.handle_process_failure(ProcessFailureKind::BrowserProcessExited),
        WebViewLifecycleState::CircuitBroken
    );
    assert_eq!(host.lifecycle_state(), WebViewLifecycleState::CircuitBroken);
    assert_eq!(
        host.set_render_mode(WebViewRenderMode::ChildWindow),
        Err(WebViewError::CircuitBroken {
            consecutive_failures: 3,
        })
    );
    let events = host.drain_events();
    assert!(events.iter().any(|ev| matches!(
        ev,
        WebViewEvent::CircuitBreakerTripped {
            consecutive_failures: 3,
            ..
        }
    )));
}
