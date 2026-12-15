//! 外部拖入自动托管毛玻璃 HUD、宿主覆写钩子、5 语言标签与异步类型探测集成回归测试（#1791）。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use unbound_app::prelude::*;
use unbound_math::Vec2;
use unbound_platform::{DropEffect, InboundDragEvent, InboundDragPhase, PlatformDragPayload};
use unbound_widgets::{
    DragHudTone, ExternalDropHint, build_drag_hud_layout, overlay::AcrylicPreset,
};

struct TestTempDir(PathBuf);

impl TestTempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "unbound_managed_dnd_{tag}_{}_{}",
            std::process::id(),
            seq
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TestTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct ManagedHudHostState {
    override_target: Option<String>,
    override_reject: Option<String>,
    suppress_hud: bool,
}

#[derive(Default)]
struct ManagedHudTestApp;

impl Application for ManagedHudTestApp {
    type State = ManagedHudHostState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ManagedHudHostState::default()
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, _view: &mut ViewBuilder<'_>) {}

    fn override_external_drag_hud(
        &mut self,
        state: &Self::State,
        _hud_ctx: &ExternalDragHudContext<'_>,
    ) -> ExternalDragHudOverride {
        ExternalDragHudOverride {
            target_label: state.override_target.clone(),
            reject_reason: state.override_reject.clone(),
            effect: None,
            suppress_default_hud: state.suppress_hud,
        }
    }
}

#[test]
fn managed_external_drag_hud_renders_acrylic_backdrop_and_upgrades_after_async_probe() {
    let tmp = TestTempDir::new("managed_async");
    let folder = tmp.path().join("ProjectAssets");
    std::fs::create_dir(&folder).expect("create folder");

    let mut rt = AppRuntime::new(ManagedHudTestApp, Vec2::new(800.0, 600.0));
    let wake_hits = Arc::new(AtomicUsize::new(0));
    let wake_hits_cloned = Arc::clone(&wake_hits);
    let wake = WakeHandle::new();
    wake.set(Arc::new(move || {
        wake_hits_cloned.fetch_add(1, Ordering::AcqRel);
    }));
    rt.set_external_drag_wake_handle(wake);

    // 初始无外部拖拽：无托管 HUD、无毛玻璃背板请求。
    let _ = rt.step_logic_frame(0.016);
    assert!(rt.scene().backdrops.is_empty());

    // 外部拖入悬停：默认自动托管 HUD 立即渲染亚克力背板请求。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((160.0, 120.0)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder]),
        ..InboundDragEvent::default()
    });
    let _ = rt.step_logic_frame(0.016);
    assert_eq!(
        rt.scene().backdrops.len(),
        1,
        "managed external drag HUD must emit 1 acrylic backdrop request via SurfaceChrome::overlay"
    );
    assert_eq!(rt.scene().backdrops[0].preset, AcrylicPreset::Transient);

    // 等待后台异步探测完成并通过 WakeHandle 唤醒。
    let probe = rt.external_drag_probe_handle();
    let start = Instant::now();
    loop {
        if probe.try_snapshot().is_some_and(|s| s.completed) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(wake_hits.load(Ordering::Acquire) >= 1);

    // 探测完成后 HUD 升级为精确的文件夹语义文案。
    let (spec, _) = rt
        .active_managed_external_drag_hud_spec()
        .expect("managed HUD spec must be active");
    let layout = build_drag_hud_layout(&spec);
    assert_eq!(layout.primary_label, "Folder: ProjectAssets");
    assert_eq!(layout.tone, DragHudTone::Copy);

    // 切换语言后自动复用 5 语言工厂。
    let _ = rt.set_locale("zh-CN");
    let (zh_spec, _) = rt
        .active_managed_external_drag_hud_spec()
        .expect("managed HUD spec in zh-CN");
    let zh_layout = build_drag_hud_layout(&zh_spec);
    assert!(zh_layout.primary_label.contains("ProjectAssets"));
    assert_ne!(zh_layout.primary_label, "Folder: ProjectAssets");

    // 离开后自动清除托管 HUD 与毛玻璃背板请求。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent::leave());
    let _ = rt.step_logic_frame(0.016);
    assert!(rt.scene().backdrops.is_empty());
    assert!(rt.active_managed_external_drag_hud_spec().is_none());
}

#[test]
fn host_override_hook_customizes_target_reject_reason_and_suppression() {
    let mut rt = AppRuntime::new(ManagedHudTestApp, Vec2::new(800.0, 600.0));
    rt.state_mut().override_target = Some("Assets Folder".to_owned());

    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((200.0, 150.0)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_url("https://example.com/guide"),
        ..InboundDragEvent::default()
    });

    // 1. 宿主覆写目标区域文案。
    let (spec, _) = rt
        .active_managed_external_drag_hud_spec()
        .expect("active managed HUD");
    let layout = build_drag_hud_layout(&spec);
    assert_eq!(layout.primary_label, "Link: example.com/guide");
    assert_eq!(layout.secondary_label.as_deref(), Some("Assets Folder"));

    // 2. 宿主覆写拒绝原因：自动切换为 Blocked 色调并展示拒绝原因。
    rt.state_mut().override_reject = Some("Unsupported payload for this target".to_owned());
    let (blocked_spec, _) = rt
        .active_managed_external_drag_hud_spec()
        .expect("blocked managed HUD");
    let blocked_layout = build_drag_hud_layout(&blocked_spec);
    assert_eq!(blocked_layout.primary_label, "Import Blocked");
    assert_eq!(
        blocked_layout.secondary_label.as_deref(),
        Some("Unsupported payload for this target")
    );
    assert_eq!(blocked_layout.tone, DragHudTone::Blocked);

    // 3. 宿主抑制默认托管 HUD。
    rt.state_mut().suppress_hud = true;
    assert!(rt.active_managed_external_drag_hud_spec().is_none());
    let _ = rt.step_logic_frame(0.016);
    assert!(rt.scene().backdrops.is_empty());

    // 4. 提权悬停模式自动展示 ElevatedGenericImport。
    rt.state_mut().suppress_hud = false;
    rt.state_mut().override_reject = None;
    let _ = rt.notify_elevated_drag_hover(true, Some(Vec2::new(120.0, 90.0)), (120, 90));
    let (elevated_spec, _) = rt
        .active_managed_external_drag_hud_spec()
        .expect("elevated HUD");
    assert!(matches!(
        elevated_spec.inner_spec(),
        unbound_widgets::DragFeedbackHudSpec::InboundExternalDrag {
            hint: ExternalDropHint::ElevatedGenericImport,
            ..
        }
    ));
}

#[test]
fn set_waker_wires_external_drag_probe_and_poll_async_dirties_stationary_hover() {
    struct CountingWaker(Arc<AtomicUsize>);
    impl unbound_app::AppWaker for CountingWaker {
        fn wake(&self) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    let tmp = TestTempDir::new("set_waker_wiring");
    let folder = tmp.path().join("WiredFolder");
    std::fs::create_dir(&folder).expect("create folder");

    let mut rt = AppRuntime::new(ManagedHudTestApp, Vec2::new(800.0, 600.0));
    let wake_hits = Arc::new(AtomicUsize::new(0));
    // 仅调用生产入口 `set_waker`，绝不手动调用 `set_external_drag_wake_handle`。
    rt.set_waker(Arc::new(CountingWaker(Arc::clone(&wake_hits))));
    let _ = rt.step_logic_frame(0.016);

    // 静止悬停：不再发送后续鼠标移动事件。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((160.0, 120.0)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder]),
        ..InboundDragEvent::default()
    });
    let _ = rt.step_logic_frame(0.016);

    let probe = rt.external_drag_probe_handle();
    let start = Instant::now();
    loop {
        if probe.try_snapshot().is_some_and(|s| s.completed)
            && wake_hits.load(Ordering::Acquire) >= 1
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "AppRuntime::set_waker must wake event loop when background probe finishes"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    let dirty = rt.poll_async();
    assert!(
        dirty.contains(DirtyFlags::LAYOUT) && dirty.contains(DirtyFlags::PAINT),
        "poll_async must mark LAYOUT|PAINT dirty when stationary hover probe completes, got {dirty:?}"
    );
    let (spec, _) = rt
        .active_managed_external_drag_hud_spec()
        .expect("managed HUD spec must be active");
    let layout = build_drag_hud_layout(&spec);
    assert_eq!(layout.primary_label, "Folder: WiredFolder");
}
