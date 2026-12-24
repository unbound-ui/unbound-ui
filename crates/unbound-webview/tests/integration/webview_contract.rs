//! `unbound-webview` 跨平台宿主抽象、能力声明与 `MockWebViewHost` 契约无头测试。

use unbound_webview::{
    CaptureReadbackPolicy, DEFAULT_PROCESS_FAILURE_THRESHOLD, ProcessFailureBreaker,
    ProcessFailureDecision, ProcessFailureKind, WebViewCapabilities, WebViewRenderMode,
    WebViewRuntimeAvailability, detect_runtime_availability,
};

#[cfg(not(target_os = "windows"))]
#[test]
fn non_windows_runtime_probe_returns_unsupported_platform() {
    let availability = detect_runtime_availability();
    assert_eq!(
        availability,
        WebViewRuntimeAvailability::UnsupportedPlatform
    );
    assert!(!availability.is_ready());
    assert_eq!(availability.browser_version(), None);
}

#[test]
fn capabilities_declare_supported_modes_accurately() {
    let none = WebViewCapabilities::none();
    assert!(!none.supports_mode(WebViewRenderMode::EmbeddedTexture));
    assert!(!none.supports_mode(WebViewRenderMode::ChildWindow));
    assert!(!none.supports_live_hotswap);
    assert!(!none.supports_suspend);

    let full = WebViewCapabilities::full();
    assert!(full.supports_mode(WebViewRenderMode::EmbeddedTexture));
    assert!(full.supports_mode(WebViewRenderMode::ChildWindow));
    assert!(full.supports_live_hotswap);
    assert!(full.supports_suspend);

    let child_only = WebViewCapabilities {
        supports_embedded_texture: false,
        supports_child_window: true,
        supports_live_hotswap: false,
        supports_suspend: true,
    };
    assert!(!child_only.supports_mode(WebViewRenderMode::EmbeddedTexture));
    assert!(child_only.supports_mode(WebViewRenderMode::ChildWindow));
}

#[test]
fn capture_readback_policy_defaults_to_always_rgba8() {
    assert_eq!(
        CaptureReadbackPolicy::default(),
        CaptureReadbackPolicy::AlwaysRgba8
    );
    assert!(CaptureReadbackPolicy::AlwaysRgba8.should_readback_rgba8(true));
    assert!(CaptureReadbackPolicy::AlwaysRgba8.should_readback_rgba8(false));
    assert!(!CaptureReadbackPolicy::L1ZeroCopyPreferred.should_readback_rgba8(true));
    assert!(CaptureReadbackPolicy::L1ZeroCopyPreferred.should_readback_rgba8(false));
}

#[test]
fn process_failure_breaker_trips_at_threshold_and_stays_terminal() {
    let mut breaker = ProcessFailureBreaker::default();
    assert_eq!(breaker.threshold(), DEFAULT_PROCESS_FAILURE_THRESHOLD);
    assert!(!breaker.is_tripped());

    assert_eq!(
        breaker.record_failure(ProcessFailureKind::RenderProcessExited),
        ProcessFailureDecision::Recover {
            consecutive_failures: 1,
        }
    );
    assert_eq!(
        breaker.record_failure(ProcessFailureKind::GpuProcessExited),
        ProcessFailureDecision::Recover {
            consecutive_failures: 2,
        }
    );

    // 未熔断前的健康活动应清零连续失败计数。
    breaker.record_healthy_activity();
    assert_eq!(breaker.consecutive_failures(), 0);
    assert!(!breaker.is_tripped());

    // 连续 3 次崩溃触发熔断终态。
    assert_eq!(
        breaker.record_failure(ProcessFailureKind::RenderProcessExited),
        ProcessFailureDecision::Recover {
            consecutive_failures: 1,
        }
    );
    assert_eq!(
        breaker.record_failure(ProcessFailureKind::RenderProcessUnresponsive),
        ProcessFailureDecision::Recover {
            consecutive_failures: 2,
        }
    );
    assert_eq!(
        breaker.record_failure(ProcessFailureKind::BrowserProcessExited),
        ProcessFailureDecision::TripCircuitBreaker {
            consecutive_failures: 3,
        }
    );
    assert!(breaker.is_tripped());

    // 进入终态后健康活动不得隐式解除熔断。
    breaker.record_healthy_activity();
    assert!(breaker.is_tripped());
    assert_eq!(breaker.consecutive_failures(), 3);
}

#[cfg(feature = "mock")]
mod mock_contract_tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use unbound_webview::{
        CaptureReadbackPolicy, MockWebViewHost, ProcessFailureKind, ScriptedNavigationOutcome,
        WebViewCapabilities, WebViewCreateOptions, WebViewError, WebViewEvent, WebViewHost,
        WebViewHostResourceAccessKind, WebViewKeyEvent, WebViewLifecycleState, WebViewModifiers,
        WebViewMouseButton, WebViewMouseEvent, WebViewPreviewPng, WebViewRenderMode,
        WebViewViewport,
    };

    /// 独立验算 PNG chunk 的 IEEE CRC-32，避免同义反复依赖被测内部实现。
    fn reference_crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                if crc & 1 != 0 {
                    crc = (crc >> 1) ^ 0xEDB8_8320;
                } else {
                    crc >>= 1;
                }
            }
        }
        !crc
    }

    fn take_preview_png_from_events(
        events: Vec<WebViewEvent>,
    ) -> Result<WebViewPreviewPng, WebViewError> {
        events
            .into_iter()
            .find_map(|ev| match ev {
                WebViewEvent::PreviewPngCaptured { result } => Some(result),
                _ => None,
            })
            .expect("expected PreviewPngCaptured event")
    }

    #[test]
    fn privacy_mode_ignores_profile_dir_and_defaults_muted() {
        let options = WebViewCreateOptions::default()
            .with_private(true)
            .with_profile_dir("/tmp/should-not-be-used")
            .with_viewport(WebViewViewport::new(320, 180, 1.5))
            .with_capture_readback_policy(CaptureReadbackPolicy::L1ZeroCopyPreferred);

        let host = MockWebViewHost::new(options).expect("mock host creation should succeed");
        assert!(host.is_private());
        assert_eq!(host.profile_dir(), None);
        assert!(host.is_muted());
        assert_eq!(
            host.capture_readback_policy(),
            CaptureReadbackPolicy::L1ZeroCopyPreferred
        );
        assert_eq!(host.render_mode(), WebViewRenderMode::EmbeddedTexture);
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Active);

        let regular = MockWebViewHost::new(
            WebViewCreateOptions::default()
                .with_private(false)
                .with_profile_dir("/tmp/webview2-profile"),
        )
        .expect("regular mock host creation should succeed");
        assert!(!regular.is_private());
        assert_eq!(
            regular.profile_dir(),
            Some(Path::new("/tmp/webview2-profile"))
        );
        assert_eq!(
            regular.capture_readback_policy(),
            CaptureReadbackPolicy::AlwaysRgba8
        );
    }

    #[test]
    fn creating_state_queues_commands_flushes_on_ready_and_fires_on_wake() {
        let wake_count = Arc::new(AtomicUsize::new(0));
        let wake_clone = Arc::clone(&wake_count);

        let options = WebViewCreateOptions::default()
            .with_viewport(WebViewViewport::new(320, 200, 1.0))
            .with_on_wake(move || {
                wake_clone.fetch_add(1, Ordering::Relaxed);
            });

        let mut host =
            MockWebViewHost::new_creating(options).expect("creating mock host should succeed");
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Creating);
        assert!(!host.is_frame_capture_active());
        assert_eq!(host.take_latest_frame(), None);

        // Creating 态拒绝输入事件转发，但允许控制命令入队暂存。
        assert!(matches!(
            host.send_mouse_input(WebViewMouseEvent::Leave),
            Err(WebViewError::InputRejected { .. })
        ));
        assert!(matches!(
            host.send_key_input(WebViewKeyEvent::Char {
                character: 'a',
                modifiers: WebViewModifiers::default(),
            }),
            Err(WebViewError::InputRejected { .. })
        ));

        host.set_virtual_host_mapping(
            "assets.local",
            Path::new("/tmp/local-site"),
            WebViewHostResourceAccessKind::Allow,
        )
        .expect("queue virtual host mapping");
        host.resize(WebViewViewport::new(640, 360, 1.25))
            .expect("queue resize");
        host.set_muted(false).expect("queue unmute");
        host.navigate("https://assets.local/index.html")
            .expect("queue navigate");
        host.capture_preview_png().expect("queue preview capture");

        assert_eq!(host.pending_command_count(), 5);
        assert_eq!(host.current_url(), None);
        assert_eq!(wake_count.load(Ordering::Relaxed), 0);

        // 推进就绪：应先发射 HostReady，再按序冲刷所有暂存命令并唤醒主循环。
        host.complete_creation();
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Active);
        assert_eq!(host.pending_command_count(), 0);
        assert_eq!(host.viewport(), WebViewViewport::new(640, 360, 1.25));
        assert!(!host.is_muted());
        assert_eq!(host.current_url(), Some("https://assets.local/index.html"));
        assert!(host.virtual_host_mappings().contains_key("assets.local"));
        assert!(wake_count.load(Ordering::Relaxed) >= 4);

        let events = host.drain_events();
        assert_eq!(events.first(), Some(&WebViewEvent::HostReady));
        assert!(events.iter().any(|ev| matches!(
            ev,
            WebViewEvent::NavigationCompleted {
                is_success: true,
                http_status: Some(200),
                web_error_status: None,
                ..
            }
        )));
        let preview = take_preview_png_from_events(events).expect("queued preview should succeed");
        assert!(preview.has_png_signature());
        assert_eq!(preview.width, 640);
        assert_eq!(preview.height, 360);
    }

    #[test]
    fn creating_failure_transitions_to_closed_and_emits_creation_failed() {
        let wake_count = Arc::new(AtomicUsize::new(0));
        let wake_clone = Arc::clone(&wake_count);
        let mut host = MockWebViewHost::new_creating(WebViewCreateOptions::default().with_on_wake(
            move || {
                wake_clone.fetch_add(1, Ordering::Relaxed);
            },
        ))
        .expect("creating mock host should succeed");
        host.navigate("https://example.com")
            .expect("queue navigate during creating");

        host.fail_creation("environment creation returned E_ACCESSDENIED");
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Closed);
        assert_eq!(host.pending_command_count(), 0);
        assert_eq!(wake_count.load(Ordering::Relaxed), 1);
        assert_eq!(
            host.drain_events(),
            vec![WebViewEvent::HostCreationFailed {
                reason: String::from("environment creation returned E_ACCESSDENIED"),
            }]
        );
    }

    #[test]
    fn navigation_and_scripted_outcomes_emit_expected_events_with_error_status() {
        let mut host = MockWebViewHost::new(
            WebViewCreateOptions::default().with_viewport(WebViewViewport::new(64, 32, 1.0)),
        )
        .expect("mock host creation should succeed");

        host.enqueue_navigation_outcome(ScriptedNavigationOutcome::success(200, "Example Docs"));
        host.navigate("https://example.com/docs")
            .expect("navigation should succeed");

        assert_eq!(host.current_url(), Some("https://example.com/docs"));
        assert_eq!(host.current_title(), Some("Example Docs"));

        let events = host.drain_events();
        assert_eq!(
            events,
            vec![
                WebViewEvent::NavigationStarted {
                    url: String::from("https://example.com/docs"),
                },
                WebViewEvent::NavigationCompleted {
                    url: String::from("https://example.com/docs"),
                    is_success: true,
                    http_status: Some(200),
                    web_error_status: None,
                },
                WebViewEvent::TitleChanged {
                    title: String::from("Example Docs"),
                },
            ]
        );

        // 透传失败导航的真实 http_status 与 web_error_status。
        host.enqueue_navigation_outcome(ScriptedNavigationOutcome::failure_with_error(
            Some(502),
            Some(14),
        ));
        host.navigate("https://example.com/bad-gateway")
            .expect("failed navigation still dispatches event");
        let fail_events = host.drain_events();
        assert!(fail_events.contains(&WebViewEvent::NavigationCompleted {
            url: String::from("https://example.com/bad-gateway"),
            is_success: false,
            http_status: Some(502),
            web_error_status: Some(14),
        }));

        // 非法 URL 应被拒绝。
        let err = host
            .navigate("ftp://unsupported.example")
            .expect_err("unsupported scheme should fail");
        assert!(matches!(err, WebViewError::InvalidUrl { .. }));
    }

    #[test]
    fn history_navigation_html_virtual_hosts_keyboard_and_popup_events_work() {
        let mut host = MockWebViewHost::new(
            WebViewCreateOptions::default().with_viewport(WebViewViewport::new(128, 96, 1.0)),
        )
        .expect("mock host creation should succeed");

        // 虚拟主机映射与校验
        assert!(matches!(
            host.set_virtual_host_mapping(
                "https://bad.host/path",
                Path::new("/tmp"),
                WebViewHostResourceAccessKind::Allow,
            ),
            Err(WebViewError::InvalidVirtualHost { .. })
        ));
        host.set_virtual_host_mapping(
            "Local.Assets",
            Path::new("/tmp/site-assets"),
            WebViewHostResourceAccessKind::DenyCors,
        )
        .expect("virtual host mapping should succeed");
        assert_eq!(
            host.virtual_host_mappings().get("local.assets"),
            Some(&(
                Path::new("/tmp/site-assets").to_path_buf(),
                WebViewHostResourceAccessKind::DenyCors,
            ))
        );
        host.clear_virtual_host_mapping("local.assets")
            .expect("clear virtual host mapping should succeed");
        assert!(host.virtual_host_mappings().is_empty());

        // 内存 HTML 加载与历史前进/后退/停止
        host.navigate_to_html("<html><body>Hello</body></html>")
            .expect("navigate_to_html should succeed");
        assert_eq!(
            host.last_loaded_html(),
            Some("<html><body>Hello</body></html>")
        );
        host.navigate("https://example.com/page-1")
            .expect("navigate page 1");
        host.navigate("https://example.com/page-2")
            .expect("navigate page 2");
        assert_eq!(host.current_url(), Some("https://example.com/page-2"));

        host.go_back().expect("go back");
        assert_eq!(host.current_url(), Some("https://example.com/page-1"));
        host.go_forward().expect("go forward");
        assert_eq!(host.current_url(), Some("https://example.com/page-2"));
        host.stop().expect("stop navigation");
        assert_eq!(host.stop_count(), 1);

        // 键盘输入转发
        let key_down = WebViewKeyEvent::KeyDown {
            virtual_key: 0x41,
            scan_code: 0x1E,
            is_repeat: false,
            modifiers: WebViewModifiers {
                ctrl: true,
                ..WebViewModifiers::default()
            },
        };
        let char_ev = WebViewKeyEvent::Char {
            character: 'A',
            modifiers: WebViewModifiers::default(),
        };
        let key_up = WebViewKeyEvent::KeyUp {
            virtual_key: 0x41,
            scan_code: 0x1E,
            modifiers: WebViewModifiers::default(),
        };
        host.send_key_input(key_down).expect("key down");
        host.send_key_input(char_ev).expect("char input");
        host.send_key_input(key_up).expect("key up");
        assert_eq!(host.recorded_key_inputs(), &[key_down, char_ev, key_up]);

        // 弹窗拦截与捕获降级事件
        let _ = host.drain_events();
        host.inject_new_window_request("https://external.example/popup");
        host.inject_capture_degraded("wgc_unsupported");
        assert_eq!(
            host.drain_events(),
            vec![
                WebViewEvent::NewWindowRequested {
                    url: String::from("https://external.example/popup"),
                },
                WebViewEvent::CaptureDegraded {
                    reason: String::from("wgc_unsupported"),
                },
            ]
        );
    }

    #[test]
    fn resize_short_circuits_idempotently_when_viewport_unchanged() {
        let mut host = MockWebViewHost::new(
            WebViewCreateOptions::default().with_viewport(WebViewViewport::new(320, 240, 1.0)),
        )
        .expect("mock host creation should succeed");
        let _ = host.take_latest_frame();

        // 重复相同视口与缩放因子不应触发重绘或递增应用次数。
        host.resize(WebViewViewport::new(320, 240, 1.0))
            .expect("idempotent resize");
        assert_eq!(host.resize_apply_count(), 0);
        assert_eq!(host.take_latest_frame(), None);

        // 仅 scale_factor 变化应触发更新。
        host.resize(WebViewViewport::new(320, 240, 1.5))
            .expect("scale factor resize");
        assert_eq!(host.resize_apply_count(), 1);
        assert!(host.take_latest_frame().is_some());

        // 再次以相同 1.5 缩放因子调用仍短路。
        host.resize(WebViewViewport::new(320, 240, 1.5))
            .expect("second idempotent resize");
        assert_eq!(host.resize_apply_count(), 1);
    }

    #[test]
    fn render_mode_hotswap_preserves_dom_state_and_updates_frame_capture() {
        let mut host = MockWebViewHost::new(
            WebViewCreateOptions::default()
                .with_viewport(WebViewViewport::new(64, 48, 1.0))
                .with_initial_url("https://example.com/video"),
        )
        .expect("mock host creation should succeed");
        let _ = host.drain_events();

        let token_before = host.dom_state_token();
        assert!(host.is_frame_capture_active());
        assert!(host.take_latest_frame().is_some());

        // 从 EmbeddedTexture 热切到 ChildWindow：保留 DOM 状态，停止离屏抓帧。
        host.set_render_mode(WebViewRenderMode::ChildWindow)
            .expect("hotswap to child window should succeed");
        assert_eq!(host.render_mode(), WebViewRenderMode::ChildWindow);
        assert_eq!(host.dom_state_token(), token_before);
        assert!(!host.is_frame_capture_active());
        assert_eq!(host.take_latest_frame(), None);

        // 从 ChildWindow 热切回 EmbeddedTexture：仍保留 DOM 状态，恢复离屏抓帧。
        host.set_render_mode(WebViewRenderMode::EmbeddedTexture)
            .expect("hotswap back to embedded texture should succeed");
        assert_eq!(host.render_mode(), WebViewRenderMode::EmbeddedTexture);
        assert_eq!(host.dom_state_token(), token_before);
        assert!(host.is_frame_capture_active());
        assert!(host.take_latest_frame().is_some());

        let events = host.drain_events();
        assert_eq!(
            events,
            vec![
                WebViewEvent::RenderModeChanged {
                    from: WebViewRenderMode::EmbeddedTexture,
                    to: WebViewRenderMode::ChildWindow,
                    preserved_state: true,
                },
                WebViewEvent::RenderModeChanged {
                    from: WebViewRenderMode::ChildWindow,
                    to: WebViewRenderMode::EmbeddedTexture,
                    preserved_state: true,
                },
            ]
        );
    }

    #[test]
    fn render_mode_hotswap_failure_rolls_back_to_previous_mode() {
        let mut host = MockWebViewHost::new(
            WebViewCreateOptions::default()
                .with_viewport(WebViewViewport::new(64, 48, 1.0))
                .with_initial_url("https://example.com/player"),
        )
        .expect("mock host creation should succeed");
        let _ = host.drain_events();

        let token_before = host.dom_state_token();
        host.enqueue_mode_switch_failure("put_RootVisualTarget returned E_FAIL");

        let err = host
            .set_render_mode(WebViewRenderMode::ChildWindow)
            .expect_err("scripted hotswap failure should return error");
        assert_eq!(
            err,
            WebViewError::RenderModeSwitchFailed {
                current: WebViewRenderMode::EmbeddedTexture,
                target: WebViewRenderMode::ChildWindow,
                rolled_back: true,
                reason: String::from("put_RootVisualTarget returned E_FAIL"),
            }
        );
        assert_eq!(host.render_mode(), WebViewRenderMode::EmbeddedTexture);
        assert_eq!(host.dom_state_token(), token_before);
        assert!(host.is_frame_capture_active());

        let events = host.drain_events();
        assert_eq!(
            events,
            vec![WebViewEvent::RenderModeSwitchRolledBack {
                from: WebViewRenderMode::EmbeddedTexture,
                attempted: WebViewRenderMode::ChildWindow,
                reason: String::from("put_RootVisualTarget returned E_FAIL"),
            }]
        );
    }

    #[test]
    fn capability_flags_guard_hotswap_and_suspend() {
        let caps = WebViewCapabilities {
            supports_embedded_texture: true,
            supports_child_window: true,
            supports_live_hotswap: false,
            supports_suspend: false,
        };
        let mut host = MockWebViewHost::with_capabilities(WebViewCreateOptions::default(), caps)
            .expect("host creation should succeed");

        assert_eq!(
            host.set_render_mode(WebViewRenderMode::ChildWindow),
            Err(WebViewError::UnsupportedCapability {
                capability: "live_hotswap",
            })
        );
        assert_eq!(
            host.try_suspend(),
            Err(WebViewError::UnsupportedCapability {
                capability: "suspend",
            })
        );
    }

    #[test]
    fn three_consecutive_process_failures_trip_circuit_breaker() {
        let mut host = MockWebViewHost::new(
            WebViewCreateOptions::default()
                .with_viewport(WebViewViewport::new(64, 32, 1.0))
                .with_initial_url("https://example.com/app"),
        )
        .expect("mock host creation should succeed");
        let _ = host.drain_events();

        // 第 1、2 次崩溃自动恢复，仍保持 Active。
        assert_eq!(
            host.inject_process_failure(ProcessFailureKind::RenderProcessExited),
            WebViewLifecycleState::Active
        );
        assert_eq!(host.consecutive_process_failures(), 1);
        assert_eq!(
            host.inject_process_failure(ProcessFailureKind::GpuProcessExited),
            WebViewLifecycleState::Active
        );
        assert_eq!(host.consecutive_process_failures(), 2);

        // 健康导航成功应清零连续崩溃计数，防止历史偶发崩溃误触发熔断。
        host.navigate("https://example.com/recovered")
            .expect("navigation after recovery should succeed");
        assert_eq!(host.consecutive_process_failures(), 0);
        let _ = host.drain_events();

        // 连续 3 次未恢复的崩溃触发熔断终态。
        assert_eq!(
            host.inject_process_failure(ProcessFailureKind::RenderProcessExited),
            WebViewLifecycleState::Active
        );
        assert_eq!(
            host.inject_process_failure(ProcessFailureKind::RenderProcessUnresponsive),
            WebViewLifecycleState::Active
        );
        assert_eq!(
            host.inject_process_failure(ProcessFailureKind::BrowserProcessExited),
            WebViewLifecycleState::CircuitBroken
        );
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::CircuitBroken);
        assert!(!host.is_frame_capture_active());
        assert_eq!(host.take_latest_frame(), None);

        // 熔断后所有后续操作均被拒绝并返回 CircuitBroken。
        assert_eq!(
            host.navigate("https://example.com/after-trip"),
            Err(WebViewError::CircuitBroken {
                consecutive_failures: 3,
            })
        );
        assert_eq!(
            host.set_render_mode(WebViewRenderMode::ChildWindow),
            Err(WebViewError::CircuitBroken {
                consecutive_failures: 3,
            })
        );
        assert_eq!(
            host.capture_preview_png(),
            Err(WebViewError::CircuitBroken {
                consecutive_failures: 3,
            })
        );

        let events = host.drain_events();
        assert_eq!(
            events.last(),
            Some(&WebViewEvent::CircuitBreakerTripped {
                kind: ProcessFailureKind::BrowserProcessExited,
                consecutive_failures: 3,
            })
        );
    }

    #[test]
    fn try_suspend_and_resume_emit_non_blocking_lifecycle_events() {
        let mut host = MockWebViewHost::new(
            WebViewCreateOptions::default()
                .with_viewport(WebViewViewport::new(64, 32, 1.0))
                .with_initial_url("https://example.com/tab"),
        )
        .expect("mock host creation should succeed");
        let _ = host.drain_events();

        // 脚本化拒绝挂起时保持 Active，并通过事件回传 Ok(false)。
        host.enqueue_suspend_outcome(Ok(false));
        host.try_suspend()
            .expect("try_suspend request should dispatch");
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Active);
        assert!(host.is_frame_capture_active());
        assert_eq!(
            host.drain_events(),
            vec![WebViewEvent::SuspendCompleted { result: Ok(false) }]
        );

        // 正常挂起后进入 Suspended 并同步停止离屏抓帧，拒绝鼠标与键盘输入转发。
        host.try_suspend()
            .expect("try_suspend request should dispatch");
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Suspended);
        assert!(!host.is_frame_capture_active());
        assert_eq!(host.take_latest_frame(), None);
        assert!(matches!(
            host.send_mouse_input(WebViewMouseEvent::Leave),
            Err(WebViewError::InputRejected { .. })
        ));
        assert!(matches!(
            host.send_key_input(WebViewKeyEvent::Char {
                character: 'x',
                modifiers: WebViewModifiers::default(),
            }),
            Err(WebViewError::InputRejected { .. })
        ));

        // 恢复后回到 Active 并重新产生离屏帧。
        host.resume().expect("resume should succeed");
        assert_eq!(host.lifecycle_state(), WebViewLifecycleState::Active);
        assert!(host.is_frame_capture_active());
        assert!(host.take_latest_frame().is_some());

        let events = host.drain_events();
        assert_eq!(
            events,
            vec![
                WebViewEvent::SuspendStateChanged { suspended: true },
                WebViewEvent::SuspendCompleted { result: Ok(true) },
                WebViewEvent::SuspendStateChanged { suspended: false },
            ]
        );
    }

    #[test]
    fn mouse_input_forwarding_and_mute_controls_work() {
        let mut host = MockWebViewHost::new(WebViewCreateOptions::default())
            .expect("mock host creation should succeed");
        let _ = host.drain_events();

        let click = WebViewMouseEvent::ButtonDown {
            button: WebViewMouseButton::Left,
            x: 120.0,
            y: 80.0,
            modifiers: WebViewModifiers {
                shift: false,
                ctrl: true,
                alt: false,
                meta: false,
            },
        };
        let wheel = WebViewMouseEvent::Wheel {
            delta_x: 0.0,
            delta_y: -120.0,
            x: 120.0,
            y: 80.0,
            modifiers: WebViewModifiers::default(),
        };
        host.send_mouse_input(click)
            .expect("mouse click should forward");
        host.send_mouse_input(wheel)
            .expect("mouse wheel should forward");
        assert_eq!(host.recorded_mouse_inputs(), &[click, wheel]);

        assert!(host.is_muted());
        host.set_muted(false).expect("unmute should succeed");
        assert!(!host.is_muted());
        assert_eq!(
            host.drain_events(),
            vec![WebViewEvent::AudioMuteChanged { muted: false }]
        );
    }

    #[test]
    fn deterministic_rgba8_frame_and_valid_async_png_preview_bytes() {
        let options = WebViewCreateOptions::default()
            .with_viewport(WebViewViewport::new(32, 24, 1.0))
            .with_initial_url("https://example.com/deterministic");

        let mut host_a = MockWebViewHost::new(options.clone()).expect("host_a should succeed");
        let mut host_b = MockWebViewHost::new(options).expect("host_b should succeed");

        let frame_a = host_a
            .take_latest_frame()
            .expect("host_a should produce initial frame");
        let frame_b = host_b
            .take_latest_frame()
            .expect("host_b should produce initial frame");

        assert!(frame_a.is_valid());
        assert_eq!(frame_a.width, 32);
        assert_eq!(frame_a.height, 24);
        assert_eq!(frame_a.pixels_rgba8.len(), 32 * 24 * 4);
        // 确保帧非全黑且跨实例完全确定。
        assert!(frame_a.pixels_rgba8.iter().any(|&channel| channel != 0));
        assert_eq!(frame_a, frame_b);

        let _ = host_a.drain_events();
        let _ = host_b.drain_events();
        host_a
            .capture_preview_png()
            .expect("preview capture request a should dispatch");
        host_b
            .capture_preview_png()
            .expect("preview capture request b should dispatch");
        let png_a = take_preview_png_from_events(host_a.drain_events())
            .expect("preview capture a should succeed");
        let png_b = take_preview_png_from_events(host_b.drain_events())
            .expect("preview capture b should succeed");
        assert_eq!(png_a, png_b);
        assert!(png_a.has_png_signature());
        assert_eq!(png_a.width, 32);
        assert_eq!(png_a.height, 24);

        // 逐块解析 PNG 容器结构（IHDR -> IDAT -> IEND）并独立校验每个 chunk 的 CRC-32。
        let bytes = &png_a.bytes;
        assert_eq!(&bytes[0..8], &WebViewPreviewPng::PNG_SIGNATURE);

        let mut offset = 8usize;
        let mut chunk_types = Vec::new();
        while offset < bytes.len() {
            let length = u32::from_be_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ]) as usize;
            let chunk_type = [
                bytes[offset + 4],
                bytes[offset + 5],
                bytes[offset + 6],
                bytes[offset + 7],
            ];
            let data_start = offset + 8;
            let data_end = data_start + length;
            let stored_crc = u32::from_be_bytes([
                bytes[data_end],
                bytes[data_end + 1],
                bytes[data_end + 2],
                bytes[data_end + 3],
            ]);
            let computed_crc = reference_crc32(&bytes[offset + 4..data_end]);
            assert_eq!(stored_crc, computed_crc, "chunk CRC mismatch");

            if &chunk_type == b"IHDR" {
                assert_eq!(length, 13);
                let ihdr_w = u32::from_be_bytes([
                    bytes[data_start],
                    bytes[data_start + 1],
                    bytes[data_start + 2],
                    bytes[data_start + 3],
                ]);
                let ihdr_h = u32::from_be_bytes([
                    bytes[data_start + 4],
                    bytes[data_start + 5],
                    bytes[data_start + 6],
                    bytes[data_start + 7],
                ]);
                assert_eq!(ihdr_w, 32);
                assert_eq!(ihdr_h, 24);
                assert_eq!(bytes[data_start + 8], 8);
                assert_eq!(bytes[data_start + 9], 6);
            }

            chunk_types.push(chunk_type);
            offset = data_end + 4;
        }
        assert_eq!(chunk_types, vec![*b"IHDR", *b"IDAT", *b"IEND"]);
    }
}

#[cfg(target_os = "windows")]
#[test]
fn windows_runtime_probe_never_panics_and_reports_valid_variant() {
    let availability = detect_runtime_availability();
    match &availability {
        WebViewRuntimeAvailability::Ready { browser_version } => {
            assert!(!browser_version.trim().is_empty());
            assert!(availability.is_ready());
            assert_eq!(
                availability.browser_version(),
                Some(browser_version.as_str())
            );
        }
        WebViewRuntimeAvailability::MissingRuntime => {
            assert!(!availability.is_ready());
            assert_eq!(availability.browser_version(), None);
        }
        WebViewRuntimeAvailability::UnsupportedPlatform => {
            panic!("windows platform must not report UnsupportedPlatform");
        }
    }
}

mod capture_policy_tests {
    use unbound_webview::{
        DXGI_ERROR_DEVICE_REMOVED_HR, DXGI_ERROR_DEVICE_RESET_HR, L1InteropEligibility,
        OffscreenCaptureTier, PageRecoverySnapshot, is_device_removed_hresult,
        select_offscreen_capture_tier,
    };

    #[test]
    fn select_capture_tier_prefers_l1_when_all_conditions_match() {
        let luid = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x00, 0x00];
        let decision = select_offscreen_capture_tier(L1InteropEligibility {
            d3d11_adapter_luid: Some(luid),
            vulkan_device_luid: Some(luid),
            vulkan_supports_external_memory_win32: true,
            vulkan_supports_win32_sync: true,
            d3d11_shared_handle_ready: true,
        });
        assert_eq!(decision.tier, OffscreenCaptureTier::SharedTextureL1);
        assert_eq!(decision.fallback_reason, None);
    }

    #[test]
    fn select_capture_tier_degrades_smoothly_to_l2_on_luid_mismatch_or_missing_ext() {
        let luid_a = [1, 0, 0, 0, 0, 0, 0, 0];
        let luid_b = [2, 0, 0, 0, 0, 0, 0, 0];

        let mismatch = select_offscreen_capture_tier(L1InteropEligibility {
            d3d11_adapter_luid: Some(luid_a),
            vulkan_device_luid: Some(luid_b),
            vulkan_supports_external_memory_win32: true,
            vulkan_supports_win32_sync: true,
            d3d11_shared_handle_ready: true,
        });
        assert_eq!(mismatch.tier, OffscreenCaptureTier::StagingReadbackL2);
        assert_eq!(mismatch.fallback_reason, Some("adapter_luid_mismatch"));

        let no_vk_luid = select_offscreen_capture_tier(L1InteropEligibility {
            d3d11_adapter_luid: Some(luid_a),
            vulkan_device_luid: None,
            vulkan_supports_external_memory_win32: true,
            vulkan_supports_win32_sync: true,
            d3d11_shared_handle_ready: true,
        });
        assert_eq!(no_vk_luid.tier, OffscreenCaptureTier::StagingReadbackL2);
        assert_eq!(
            no_vk_luid.fallback_reason,
            Some("vulkan_device_luid_unavailable")
        );

        let missing_ext = select_offscreen_capture_tier(L1InteropEligibility {
            d3d11_adapter_luid: Some(luid_a),
            vulkan_device_luid: Some(luid_a),
            vulkan_supports_external_memory_win32: false,
            vulkan_supports_win32_sync: true,
            d3d11_shared_handle_ready: true,
        });
        assert_eq!(missing_ext.tier, OffscreenCaptureTier::StagingReadbackL2);
        assert_eq!(
            missing_ext.fallback_reason,
            Some("missing_vk_khr_external_memory_win32")
        );

        let shared_failed = select_offscreen_capture_tier(L1InteropEligibility {
            d3d11_adapter_luid: Some(luid_a),
            vulkan_device_luid: Some(luid_a),
            vulkan_supports_external_memory_win32: true,
            vulkan_supports_win32_sync: true,
            d3d11_shared_handle_ready: false,
        });
        assert_eq!(shared_failed.tier, OffscreenCaptureTier::StagingReadbackL2);
        assert_eq!(
            shared_failed.fallback_reason,
            Some("d3d11_shared_handle_creation_failed")
        );
    }

    #[test]
    fn device_removed_hresult_detection_matches_dxgi_codes() {
        assert!(is_device_removed_hresult(DXGI_ERROR_DEVICE_REMOVED_HR));
        assert!(is_device_removed_hresult(DXGI_ERROR_DEVICE_RESET_HR));
        assert!(!is_device_removed_hresult(0));
        assert!(!is_device_removed_hresult(-2_147_467_259)); // E_FAIL
    }

    #[test]
    fn page_recovery_snapshot_parses_json_and_builds_restore_script() {
        let raw = r#""https://example.com/watch?v=1\n12.5\n777\n42.25\n0""#;
        let snap = PageRecoverySnapshot::parse_execute_script_result(raw)
            .expect("valid recovery snapshot should parse");
        assert_eq!(snap.url, "https://example.com/watch?v=1");
        assert!((snap.scroll_x - 12.5).abs() < 1e-6);
        assert!((snap.scroll_y - 777.0).abs() < 1e-6);
        assert_eq!(snap.video_time_sec, Some(42.25));
        assert_eq!(snap.video_paused, Some(false));

        let restore_js = snap.build_restore_script();
        assert!(restore_js.contains("window.scrollTo(12.50, 777.00)"));
        assert!(restore_js.contains("v.currentTime = 42.250"));
        assert!(restore_js.contains("v.play()"));

        let no_video_raw = r#""https://example.com/article\n0\n300\n-1\n-1""#;
        let no_video = PageRecoverySnapshot::parse_execute_script_result(no_video_raw)
            .expect("snapshot without video should parse");
        assert_eq!(no_video.video_time_sec, None);
        assert_eq!(no_video.video_paused, None);
        assert!(!no_video.build_restore_script().contains("currentTime"));
    }

    #[test]
    fn page_recovery_snapshot_rejects_disallowed_schemes_oversized_payload_and_bad_escapes() {
        // 阻断恶意页面返回的 javascript: / file:// 协议。
        let js_scheme = r#""javascript:alert(1)\n0\n0\n-1\n-1""#;
        assert_eq!(
            PageRecoverySnapshot::parse_execute_script_result(js_scheme),
            None
        );
        let file_scheme = r#""file:///etc/passwd\n0\n0\n-1\n-1""#;
        assert_eq!(
            PageRecoverySnapshot::parse_execute_script_result(file_scheme),
            None
        );

        // 拒绝超大恢复载荷以防 OOM。
        let huge = format!(
            "\"https://example.com/{}\\n0\\n0\\n-1\\n-1\"",
            "a".repeat(70_000)
        );
        assert_eq!(
            PageRecoverySnapshot::parse_execute_script_result(&huge),
            None
        );

        // 支持合法 UTF-16 代理对，拒绝孤立代理项与非法转义。
        let surrogate_ok = r#""https://example.com/?q=\uD83D\uDE00\n10\n20\n-1\n-1""#;
        let parsed = PageRecoverySnapshot::parse_execute_script_result(surrogate_ok)
            .expect("valid surrogate pair should decode");
        assert!(parsed.url.contains('\u{1F600}'));

        let lone_surrogate = r#""https://example.com/?q=\uD83D\n10\n20\n-1\n-1""#;
        assert_eq!(
            PageRecoverySnapshot::parse_execute_script_result(lone_surrogate),
            None
        );
        let bad_escape = r#""https://example.com/?q=\x41\n10\n20\n-1\n-1""#;
        assert_eq!(
            PageRecoverySnapshot::parse_execute_script_result(bad_escape),
            None
        );

        // 恢复脚本应对极端有限浮点做范围钳制，避免生成冗长数字字面量。
        let extreme = PageRecoverySnapshot {
            url: String::from("https://example.com/"),
            scroll_x: 1e300,
            scroll_y: -50.0,
            video_time_sec: Some(1e300),
            video_paused: Some(true),
        };
        let js = extreme.build_restore_script();
        assert!(js.contains("window.scrollTo(10000000.00, 0.00)"));
        assert!(js.contains("v.currentTime = 10000000.000"));
    }
}

#[cfg(feature = "mock")]
mod security_boundary_tests {
    use std::path::Path;

    use unbound_webview::{
        MockWebViewHost, WebViewCreateOptions, WebViewError, WebViewFrame, WebViewHost,
        WebViewHostResourceAccessKind, WebViewModifiers, WebViewMouseEvent, WebViewViewport,
    };

    #[test]
    fn navigation_enforces_case_insensitive_scheme_whitelist_control_chars_and_length() {
        let mut host = MockWebViewHost::new(WebViewCreateOptions::default())
            .expect("mock host creation should succeed");

        // ASCII 大小写不敏感白名单协议应放行。
        host.navigate("HTTPS://example.com/path")
            .expect("uppercase https scheme should be accepted");
        host.navigate("About:blank")
            .expect("mixed-case about scheme should be accepted");
        host.navigate("data:text/html,<h1>ok</h1>")
            .expect("data scheme should be accepted");

        // 危险协议、控制字符与超长 URL 必须拒绝。
        for bad in [
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "file:///C:/Windows/System32/cmd.exe",
            "vbscript:msgbox(1)",
            "blob:https://example.com/1234",
            "https://example.com/\0evil",
            "https://example.com/\r\nInjected: 1",
        ] {
            assert!(
                matches!(host.navigate(bad), Err(WebViewError::InvalidUrl { .. })),
                "expected InvalidUrl for {bad:?}"
            );
        }

        let oversized_url = format!("https://example.com/{}", "a".repeat(70_000));
        assert!(matches!(
            host.navigate(&oversized_url),
            Err(WebViewError::InvalidUrl { .. })
        ));
    }

    #[test]
    fn html_payload_rejects_nul_bytes_and_oversized_documents() {
        let mut host = MockWebViewHost::new(WebViewCreateOptions::default())
            .expect("mock host creation should succeed");

        assert!(matches!(
            host.navigate_to_html("<p>hello\0world</p>"),
            Err(WebViewError::BackendFailure { .. })
        ));

        let oversized_html = "x".repeat(2 * 1024 * 1024 + 1);
        assert!(matches!(
            host.navigate_to_html(&oversized_html),
            Err(WebViewError::BackendFailure { .. })
        ));
    }

    #[test]
    fn virtual_host_rejects_malformed_hosts_and_parent_dir_traversal() {
        let mut host = MockWebViewHost::new(WebViewCreateOptions::default())
            .expect("mock host creation should succeed");

        for bad_host in [
            "",
            "https://app.local",
            "app.local:8080",
            "app.local/path",
            "user@app.local",
            "app.local?a=1",
            "app.local#frag",
            ".app.local",
            "app.local.",
            "app..local",
            "-app.local",
            "app-.local",
            "bad\0host.local",
        ] {
            assert!(
                matches!(
                    host.set_virtual_host_mapping(
                        bad_host,
                        Path::new("/tmp/assets"),
                        WebViewHostResourceAccessKind::Allow,
                    ),
                    Err(WebViewError::InvalidVirtualHost { .. })
                ),
                "expected InvalidVirtualHost for host {bad_host:?}"
            );
        }

        // 拒绝包含 `..` 路径穿越段或空路径的映射目录。
        assert!(matches!(
            host.set_virtual_host_mapping(
                "app.local",
                Path::new("/tmp/assets/../../etc"),
                WebViewHostResourceAccessKind::Allow,
            ),
            Err(WebViewError::InvalidVirtualHost { .. })
        ));
        assert!(matches!(
            host.set_virtual_host_mapping(
                "app.local",
                Path::new(""),
                WebViewHostResourceAccessKind::Allow,
            ),
            Err(WebViewError::InvalidVirtualHost { .. })
        ));
    }

    #[test]
    fn mouse_input_rejects_non_finite_coordinates_and_deltas() {
        let mut host = MockWebViewHost::new(WebViewCreateOptions::default())
            .expect("mock host creation should succeed");

        assert!(matches!(
            host.send_mouse_input(WebViewMouseEvent::Move {
                x: f32::NAN,
                y: 10.0,
                modifiers: WebViewModifiers::default(),
            }),
            Err(WebViewError::InputRejected { .. })
        ));
        assert!(matches!(
            host.send_mouse_input(WebViewMouseEvent::Wheel {
                delta_x: 0.0,
                delta_y: f32::INFINITY,
                x: 10.0,
                y: 10.0,
                modifiers: WebViewModifiers::default(),
            }),
            Err(WebViewError::InputRejected { .. })
        ));
    }

    #[test]
    fn viewport_and_frame_reject_oversized_dimensions_and_overflow() {
        assert!(!WebViewViewport::new(32_768, 32_768, 1.0).is_valid());
        assert!(!WebViewViewport::new(u32::MAX, u32::MAX, 1.0).is_valid());
        assert!(WebViewViewport::new(16_384, 16_384, 1.0).is_valid());

        let overflow_frame = WebViewFrame {
            width: u32::MAX,
            height: u32::MAX,
            generation: 1,
            pixels_rgba8: Vec::new(),
        };
        assert!(!overflow_frame.is_valid());
    }

    #[test]
    fn creating_command_queue_stays_bounded_and_preserves_virtual_host_mappings() {
        let mut host = MockWebViewHost::new_creating(WebViewCreateOptions::default())
            .expect("creating mock host should succeed");
        host.set_virtual_host_mapping(
            "app.local",
            Path::new("/tmp/assets"),
            WebViewHostResourceAccessKind::Allow,
        )
        .expect("virtual host mapping should enqueue");
        for i in 0..100 {
            host.navigate(&format!("https://example.com/{i}"))
                .expect("navigate should enqueue");
        }
        assert!(host.pending_command_count() <= 64);
        host.complete_creation();
        assert!(host.virtual_host_mappings().contains_key("app.local"));
    }
}
