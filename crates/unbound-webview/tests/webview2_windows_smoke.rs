//! Windows 真机 WebView2 非阻塞异步内核、防假绿离屏捕获、虚拟主机相对资源、
//! `resize` 幂等、弹窗拦截、零重载热切、非阻塞截屏/休眠与崩溃熔断冒烟测试。
//!
//! 仅在 `windows` 平台且启用 `webview2` feature 时编译执行。

#![cfg(all(target_os = "windows", feature = "webview2"))]

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use unbound_webview::{
    CaptureReadbackPolicy, OffscreenCaptureTier, ProcessFailureKind, WebView2Host,
    WebView2HostConfig, WebViewCreateOptions, WebViewError, WebViewEvent, WebViewFrame,
    WebViewHost, WebViewHostResourceAccessKind, WebViewKeyEvent, WebViewLifecycleState,
    WebViewModifiers, WebViewMouseEvent, WebViewPreviewPng, WebViewRenderMode,
    WebViewRuntimeAvailability, WebViewViewport, detect_runtime_availability,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

const VIRTUAL_HOST_INDEX_HTML: &str = r#"<!doctype html>
<html>
<head>
<meta charset="utf-8" />
<title>Virtual Host Smoke</title>
<link rel="stylesheet" href="theme.css" />
</head>
<body>
  <div class="banner">Unbound UI WebView2 Async Kernel Smoke</div>
  <img id="badge" src="badge.svg" width="96" height="96" alt="badge" />
  <script>
    window.__sessionId = 'sess-' + Math.random().toString(36).slice(2, 10);
    window.__moveCount = 0;
    window.__keyDownCount = 0;
    window.addEventListener('mousemove', () => { window.__moveCount += 1; });
    window.addEventListener('keydown', () => { window.__keyDownCount += 1; });
  </script>
</body>
</html>"#;

const VIRTUAL_HOST_CSS: &str = r#"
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
"#;

const VIRTUAL_HOST_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96">
  <rect width="96" height="96" rx="16" fill="#dc2626" />
  <circle cx="48" cy="48" r="28" fill="#facc15" />
</svg>"##;

/// 计算帧中非黑、非白且具备明显色彩饱和度（`max(r,g,b) - min(r,g,b) >= 24`）像素占比，
/// 用于拦截冷导航首帧纯白或黑屏假绿。
fn colorful_pixel_ratio(frame: &WebViewFrame) -> (f64, bool, bool) {
    let total_pixels = (frame.width as usize).saturating_mul(frame.height as usize);
    if total_pixels == 0 || !frame.is_valid() {
        return (0.0, true, true);
    }
    let mut colorful = 0usize;
    let mut all_black = true;
    let mut all_white = true;
    for px in frame.pixels_rgba8.chunks_exact(4) {
        let (r, g, b) = (px[0], px[1], px[2]);
        if r > 8 || g > 8 || b > 8 {
            all_black = false;
        }
        if r < 247 || g < 247 || b < 247 {
            all_white = false;
        }
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        if max_c.saturating_sub(min_c) >= 24 {
            colorful += 1;
        }
    }
    (colorful as f64 / total_pixels as f64, all_black, all_white)
}

fn wait_for_host_ready(host: &mut WebView2Host, timeout: Duration) -> Vec<WebViewEvent> {
    let deadline = Instant::now() + timeout;
    let mut collected = Vec::new();
    while Instant::now() < deadline {
        host.pump_messages(Duration::from_millis(20));
        collected.extend(host.drain_events());
        if host.lifecycle_state() == WebViewLifecycleState::Active {
            return collected;
        }
    }
    panic!(
        "timed out waiting for WebView2Host Creating -> Active (state={:?}, events={collected:?})",
        host.lifecycle_state()
    );
}

fn wait_for_navigation_completed(
    host: &mut WebView2Host,
    baseline_count: u64,
    timeout: Duration,
) -> Vec<WebViewEvent> {
    let deadline = Instant::now() + timeout;
    let mut collected = Vec::new();
    while Instant::now() < deadline {
        host.pump_messages(Duration::from_millis(20));
        collected.extend(host.drain_events());
        if host.navigation_completed_count() > baseline_count {
            return collected;
        }
    }
    panic!(
        "timed out waiting for NavigationCompleted (baseline={baseline_count}, current={})",
        host.navigation_completed_count()
    );
}

fn wait_for_colorful_frame(
    host: &mut WebView2Host,
    min_colorful_ratio: f64,
    timeout: Duration,
) -> (WebViewFrame, f64) {
    let deadline = Instant::now() + timeout;
    let mut best_ratio = 0.0f64;
    while Instant::now() < deadline {
        host.pump_messages(Duration::from_millis(25));
        if let Some(frame) = host.take_latest_frame() {
            let (ratio, all_black, all_white) = colorful_pixel_ratio(&frame);
            if ratio > best_ratio {
                best_ratio = ratio;
            }
            if frame.is_valid() && !all_black && !all_white && ratio >= min_colorful_ratio {
                return (frame, ratio);
            }
        }
    }
    panic!(
        "timed out waiting for anti-false-green colorful frame (min_ratio={min_colorful_ratio:.2}, best_seen={best_ratio:.3})"
    );
}

fn eval_js(host: &mut WebView2Host, script: &str, timeout: Duration) -> String {
    let slot: Rc<RefCell<Option<Result<String, WebViewError>>>> = Rc::new(RefCell::new(None));
    let slot_clone = Rc::clone(&slot);
    host.execute_script_async(script, move |res| {
        *slot_clone.borrow_mut() = Some(res);
    })
    .expect("execute_script_async should dispatch");

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        host.pump_messages(Duration::from_millis(15));
        if let Some(res) = slot.borrow_mut().take() {
            return res.expect("ExecuteScript should succeed");
        }
    }
    panic!("timed out waiting for execute_script_async result: {script}");
}

#[test]
fn windows_webview2_rejects_mta_thread_explicitly() {
    let availability = detect_runtime_availability();
    if !availability.is_ready() {
        return;
    }

    let handle = std::thread::spawn(|| {
        // SAFETY: 在专用测试线程显式以 MTA 初始化 COM，验证宿主绝不静默吞错。
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        assert!(hr.is_ok(), "MTA CoInitializeEx should succeed: {hr:?}");
        let res = WebView2Host::new(WebView2HostConfig::default());
        unsafe {
            CoUninitialize();
        }
        res.err()
    });

    let err = handle.join().expect("MTA probe thread should not panic");
    assert!(
        matches!(err, Some(WebViewError::ThreadApartmentMismatch { .. })),
        "expected ThreadApartmentMismatch on MTA thread, got: {err:?}"
    );
}

#[test]
fn windows_webview2_e2e_async_kernel_anti_false_green_virtual_host_and_controls() {
    let availability = detect_runtime_availability();
    let WebViewRuntimeAvailability::Ready { browser_version } = availability else {
        eprintln!(
            "skipping WebView2 live smoke test because runtime is not installed: {availability:?}"
        );
        return;
    };
    assert!(!browser_version.trim().is_empty());

    let pid = std::process::id();
    let forbidden_profile_dir =
        std::env::temp_dir().join(format!("unbound-webview2-forbidden-profile-{pid}"));
    let _ = fs::remove_dir_all(&forbidden_profile_dir);
    fs::create_dir_all(&forbidden_profile_dir).expect("create temp forbidden profile dir");

    let site_dir = std::env::temp_dir().join(format!("unbound-webview2-vhost-site-{pid}"));
    let _ = fs::remove_dir_all(&site_dir);
    fs::create_dir_all(&site_dir).expect("create temp virtual host dir");
    fs::write(site_dir.join("index.html"), VIRTUAL_HOST_INDEX_HTML).expect("write index.html");
    fs::write(site_dir.join("theme.css"), VIRTUAL_HOST_CSS).expect("write theme.css");
    fs::write(site_dir.join("badge.svg"), VIRTUAL_HOST_SVG).expect("write badge.svg");

    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_clone = Arc::clone(&wake_count);

    // 1. 非阻塞创建：立即返回 Creating 态，绝不阻塞主线程，隐私模式不落盘常规目录。
    let t0 = Instant::now();
    let config = WebView2HostConfig::new(
        WebViewCreateOptions::default()
            .with_viewport(WebViewViewport::new(640, 360, 1.0))
            .with_private(true)
            .with_profile_dir(&forbidden_profile_dir)
            .with_default_muted(true)
            .with_capture_readback_policy(CaptureReadbackPolicy::AlwaysRgba8)
            .with_on_wake(move || {
                wake_clone.fetch_add(1, Ordering::Relaxed);
            }),
    );
    let mut host = WebView2Host::new(config).expect("WebView2Host async creation should start");
    let create_elapsed = t0.elapsed();
    assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Creating);
    assert!(host.is_private());
    assert!(host.is_muted());
    assert_eq!(host.render_mode(), WebViewRenderMode::EmbeddedTexture);

    // 2. 在 Creating 态直接入队虚拟主机映射与导航，等待就绪后自动冲刷并加载相对 CSS/SVG。
    host.set_virtual_host_mapping(
        "smoke.local",
        &site_dir,
        WebViewHostResourceAccessKind::Allow,
    )
    .expect("queue virtual host mapping during Creating");
    host.navigate("https://smoke.local/index.html")
        .expect("queue navigate during Creating");

    let ready_events = wait_for_host_ready(&mut host, Duration::from_secs(20));
    assert!(
        ready_events.contains(&WebViewEvent::HostReady),
        "expected HostReady event"
    );
    assert!(
        wake_count.load(Ordering::Relaxed) > 0,
        "on_wake should fire during async lifecycle"
    );

    let nav_events = if host.navigation_completed_count() == 0 {
        wait_for_navigation_completed(&mut host, 0, Duration::from_secs(15))
    } else {
        ready_events
    };
    assert!(
        nav_events.iter().any(|ev| matches!(
            ev,
            WebViewEvent::NavigationCompleted {
                is_success: true,
                ..
            }
        )),
        "expected successful NavigationCompleted event"
    );

    let forbidden_entries = fs::read_dir(&forbidden_profile_dir)
        .expect("read forbidden profile dir")
        .count();
    assert_eq!(
        forbidden_entries, 0,
        "InPrivate mode must not persist any files into regular profile_dir"
    );
    let _ = fs::remove_dir_all(&forbidden_profile_dir);

    // 验证虚拟主机加载了相对 CSS 与相对 SVG 图片资源。
    let css_bg = eval_js(
        &mut host,
        "getComputedStyle(document.body).backgroundImage",
        Duration::from_secs(5),
    );
    assert!(
        css_bg.contains("linear-gradient"),
        "expected relative theme.css gradient to apply, got: {css_bg}"
    );
    let img_loaded = eval_js(
        &mut host,
        "String(document.getElementById('badge').complete && document.getElementById('badge').naturalWidth === 96)",
        Duration::from_secs(5),
    );
    assert_eq!(
        img_loaded, "\"true\"",
        "expected relative badge.svg image to load cleanly"
    );

    // 3. 防假绿离屏帧断言：非纯黑、非纯白、且彩色像素占比 >= 40%。
    let (frame_before, ratio_before) =
        wait_for_colorful_frame(&mut host, 0.40, Duration::from_secs(10));
    assert!(frame_before.width > 0 && frame_before.height > 0);
    assert!(matches!(
        host.active_capture_tier(),
        Some(OffscreenCaptureTier::SharedTextureL1 | OffscreenCaptureTier::StagingReadbackL2)
    ));
    eprintln!(
        "[smoke] create_nonblocking={:?}, tier={:?}, hw_adapter={}, colorful_ratio={:.1}%",
        create_elapsed,
        host.active_capture_tier(),
        host.is_hardware_capture_adapter(),
        ratio_before * 100.0
    );

    // 4. 验证 resize() 幂等短路与 scale_factor 变更同步。
    let count_before = host.resize_apply_count();
    host.resize(WebViewViewport::new(640, 360, 1.0))
        .expect("idempotent resize should succeed");
    assert_eq!(
        host.resize_apply_count(),
        count_before,
        "identical viewport resize must short-circuit idempotently"
    );
    host.resize(WebViewViewport::new(640, 360, 1.25))
        .expect("scale_factor resize should succeed");
    assert_eq!(host.resize_apply_count(), count_before + 1);
    host.resize(WebViewViewport::new(640, 360, 1.25))
        .expect("repeated 1.25 resize should short-circuit");
    assert_eq!(host.resize_apply_count(), count_before + 1);

    // 5. 验证鼠标与键盘输入端到端真实送达 DOM，以及 NewWindowRequested 弹窗拦截。
    host.send_mouse_input(WebViewMouseEvent::Move {
        x: 120.0,
        y: 80.0,
        modifiers: WebViewModifiers::default(),
    })
    .expect("SendMouseInput Move should succeed");
    host.send_mouse_input(WebViewMouseEvent::ButtonDown {
        x: 120.0,
        y: 80.0,
        button: unbound_webview::WebViewMouseButton::Left,
        modifiers: WebViewModifiers::default(),
    })
    .expect("SendMouseInput ButtonDown should succeed");
    host.send_mouse_input(WebViewMouseEvent::ButtonUp {
        x: 120.0,
        y: 80.0,
        button: unbound_webview::WebViewMouseButton::Left,
        modifiers: WebViewModifiers::default(),
    })
    .expect("SendMouseInput ButtonUp should succeed");
    host.pump_messages(Duration::from_millis(60));
    host.send_key_input(WebViewKeyEvent::KeyDown {
        virtual_key: 0x41,
        scan_code: 0x1E,
        is_repeat: false,
        modifiers: WebViewModifiers::default(),
    })
    .expect("send_key_input KeyDown should succeed");
    host.send_key_input(WebViewKeyEvent::Char {
        character: 'a',
        modifiers: WebViewModifiers::default(),
    })
    .expect("send_key_input Char should succeed");
    host.send_key_input(WebViewKeyEvent::KeyUp {
        virtual_key: 0x41,
        scan_code: 0x1E,
        modifiers: WebViewModifiers::default(),
    })
    .expect("send_key_input KeyUp should succeed");

    let input_deadline = Instant::now() + Duration::from_secs(5);
    let mut move_count = 0u64;
    let mut keydown_count = 0u64;
    while Instant::now() < input_deadline {
        host.pump_messages(Duration::from_millis(30));
        move_count = eval_js(&mut host, "window.__moveCount", Duration::from_secs(3))
            .trim()
            .parse::<u64>()
            .unwrap_or(0);
        keydown_count = eval_js(&mut host, "window.__keyDownCount", Duration::from_secs(3))
            .trim()
            .parse::<u64>()
            .unwrap_or(0);
        if move_count > 0 && keydown_count > 0 {
            break;
        }
    }
    assert!(
        move_count > 0,
        "expected DOM mousemove to receive forwarded mouse input, got __moveCount={move_count}"
    );
    assert!(
        keydown_count > 0,
        "expected DOM keydown to receive forwarded key input, got __keyDownCount={keydown_count}"
    );

    let _ = host.drain_events();
    let _ = eval_js(
        &mut host,
        "window.open('https://example.com/blocked-popup', '_blank'); 'opened'",
        Duration::from_secs(5),
    );
    let popup_deadline = Instant::now() + Duration::from_secs(5);
    let mut popup_url: Option<String> = None;
    while Instant::now() < popup_deadline {
        host.pump_messages(Duration::from_millis(20));
        for ev in host.drain_events() {
            if let WebViewEvent::NewWindowRequested { url } = ev {
                popup_url = Some(url);
                break;
            }
        }
        if popup_url.is_some() {
            break;
        }
    }
    assert_eq!(
        popup_url.as_deref(),
        Some("https://example.com/blocked-popup"),
        "NewWindowRequested should be intercepted and reported"
    );

    // 6. 记录 JS 会话 ID 与滚动位置，验证双向零重载热切保持 DOM 与滚动不丢失。
    let session_before = eval_js(&mut host, "window.__sessionId", Duration::from_secs(5));
    let _ = eval_js(
        &mut host,
        "window.scrollTo(0, 420); window.scrollY",
        Duration::from_secs(5),
    );
    host.pump_messages(Duration::from_millis(80));
    let scroll_before = eval_js(
        &mut host,
        "String(Math.round(window.scrollY))",
        Duration::from_secs(5),
    );
    assert_eq!(scroll_before, "\"420\"");

    host.set_render_mode(WebViewRenderMode::ChildWindow)
        .expect("hotswap to ChildWindow should succeed");
    assert_eq!(host.render_mode(), WebViewRenderMode::ChildWindow);
    host.pump_messages(Duration::from_millis(120));

    let session_in_child = eval_js(&mut host, "window.__sessionId", Duration::from_secs(5));
    let scroll_in_child = eval_js(
        &mut host,
        "String(Math.round(window.scrollY))",
        Duration::from_secs(5),
    );
    assert_eq!(
        session_in_child, session_before,
        "DOM session must survive EmbeddedTexture -> ChildWindow hotswap"
    );
    assert_eq!(
        scroll_in_child, scroll_before,
        "scroll position must survive EmbeddedTexture -> ChildWindow hotswap"
    );

    host.set_render_mode(WebViewRenderMode::EmbeddedTexture)
        .expect("hotswap back to EmbeddedTexture should succeed");
    assert_eq!(host.render_mode(), WebViewRenderMode::EmbeddedTexture);

    let session_after = eval_js(&mut host, "window.__sessionId", Duration::from_secs(5));
    let scroll_after = eval_js(
        &mut host,
        "String(Math.round(window.scrollY))",
        Duration::from_secs(5),
    );
    assert_eq!(session_after, session_before);
    assert_eq!(scroll_after, scroll_before);

    let (frame_after, ratio_after) =
        wait_for_colorful_frame(&mut host, 0.40, Duration::from_secs(10));
    assert!(frame_after.width > 0 && frame_after.height > 0);
    assert!(ratio_after >= 0.40);

    // 7. 验证非阻塞 CapturePreview(PNG) 通过事件回传合法 PNG 字节流。
    let _ = host.drain_events();
    host.capture_preview_png()
        .expect("non-blocking capture_preview_png should dispatch");
    let png_deadline = Instant::now() + Duration::from_secs(10);
    let mut captured_png: Option<WebViewPreviewPng> = None;
    while Instant::now() < png_deadline {
        host.pump_messages(Duration::from_millis(20));
        for ev in host.drain_events() {
            if let WebViewEvent::PreviewPngCaptured { result } = ev {
                captured_png = Some(result.expect("CapturePreview(PNG) should succeed"));
                break;
            }
        }
        if captured_png.is_some() {
            break;
        }
    }
    let preview = captured_png.expect("timed out waiting for PreviewPngCaptured event");
    assert!(preview.has_png_signature());
    assert_eq!(&preview.bytes[0..8], &WebViewPreviewPng::PNG_SIGNATURE);
    assert!(preview.bytes.len() > 64);

    // 8. 验证非阻塞 TrySuspend 事件化完成与 Resume 恢复。
    let _ = host.drain_events();
    host.try_suspend()
        .expect("non-blocking try_suspend should dispatch");
    let suspend_deadline = Instant::now() + Duration::from_secs(10);
    let mut suspend_result: Option<bool> = None;
    while Instant::now() < suspend_deadline {
        host.pump_messages(Duration::from_millis(20));
        for ev in host.drain_events() {
            if let WebViewEvent::SuspendCompleted { result } = ev {
                suspend_result = Some(result.expect("TrySuspend should not fail"));
                break;
            }
        }
        if suspend_result.is_some() {
            break;
        }
    }
    let suspended = suspend_result.expect("timed out waiting for SuspendCompleted event");
    if suspended {
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Suspended);
        assert_eq!(host.take_latest_frame(), None);
        host.resume().expect("resume should succeed");
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Active);
    }

    // 9. 验证清除虚拟主机映射与连续 3 次 ProcessFailed 触发熔断终态。
    host.clear_virtual_host_mapping("smoke.local")
        .expect("clear_virtual_host_mapping should succeed");
    let _ = fs::remove_dir_all(&site_dir);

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
