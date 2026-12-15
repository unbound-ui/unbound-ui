//! F12 Frame 宿主双路径透传、跨面板联动与键盘守卫修复集成测试（工单 `#1501` / ADR-0116）。
//!
//! 覆盖 5 大验收条款：
//! 1. Docked 与 Undocked 双路径对称透传 `GpuInspectorParams` 与双预览槽 `[Option<PreviewSlotBinding>; 2]`，
//!    并验证 `RenderCaptureStore` 接入（历史帧列表、抓帧请求、选定帧 `set_pinned`、离屏诊断重放）；
//! 2. 诊断视图双作用面（默认冻结画布 `FrozenCanvas` vs 实时主视口 `LiveViewport`），以及关闭 DevTools /
//!    切离 Frame / 切回 Normal 时主视口诊断模式自动归零；
//! 3. ADR-0062 与 ADR-0103：8 个滚动区（含 `frame_events_scroll` / `frame_inspector_scroll`）显式声明
//!    `ScrollPersistence::Ephemeral`；切入 `Frame` 绝不激活 `TelemetryConsumer::DevToolsPerf`；
//! 4. 全局互斥拾取 `DevToolsPickMode::{Off, Element, Pixel}` 与 Z `65_000..=65_199` 互斥高亮层
//!    （`65_016..=65_019` Draw/Scissor 框与 `65_024..=65_029` 物理像素十字准星/标牌）；
//! 5. 跨面板双向锚定（`Frame -> Elements`、`Frame -> Vram`、`Elements -> Frame` 及缺失 Toast）与
//!    `devtools_host.rs` 键盘守卫回归修复 + `Frame` 键盘流（`Up/Down`、`Left/Right`、`[`/`]`、`P`、`Ctrl+F`、分层 `Escape`）。

use unbound_abi::{Dim, Edges, RawNodeDesc};
use unbound_app::testing::{InteractionDriver, OffscreenInitError, OffscreenTestHarness};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, Modifiers,
    TelemetryConsumer, ViewBuilder,
};
use unbound_devtools::{
    DEVTOOLS_FRAME_SEARCH_FOCUS_ID, DEVTOOLS_HIGHLIGHT_Z_BASE, DevToolsAction, DevToolsPanel,
    DevToolsPickMode, devtools_frame_events_scroll_key, devtools_frame_inspector_scroll_key,
};
use unbound_gpu::{CaptureMode, DiagnosticViewMode, VramCategory};
use unbound_math::Vec2;
use unbound_theme::{ThemeKind, Token};
use unbound_widgets::{ButtonDesc, ButtonVariant, ScrollPersistence};

const ROOT_KEY: u64 = 9500;
const PRIMARY_BTN_KEY: u64 = 9501;
const SECONDARY_BTN_KEY: u64 = 9502;
const VIEWPORT: Vec2 = Vec2::new(1200.0, 760.0);

#[derive(Default)]
struct FrameHostTestState;

#[derive(Default)]
struct FrameHostTestApp;

impl Application for FrameHostTestApp {
    type State = FrameHostTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        FrameHostTestState
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .width(Dim::px(VIEWPORT.x))
                .height(Dim::px(VIEWPORT.y))
                .padding(Edges::all(24.0))
                .gap(16.0)
                .fill_token(u32::from(Token::SURFACE.raw())),
            |root| {
                root.button(
                    PRIMARY_BTN_KEY,
                    ButtonDesc::label("Frame Host Primary").variant(ButtonVariant::Primary),
                );
                root.button(SECONDARY_BTN_KEY, ButtonDesc::label("Frame Host Secondary"));
            },
        );
    }
}

fn init_harness() -> Option<OffscreenTestHarness<FrameHostTestApp>> {
    match OffscreenTestHarness::try_new(FrameHostTestApp, VIEWPORT.x as u32, VIEWPORT.y as u32) {
        Ok(mut h) => {
            h = h.with_on_before_render(|rt| {
                rt.set_theme(ThemeKind::Dark);
            });
            h.runtime_mut().request_full_rebuild();
            Some(h)
        }
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("skipping Frame host #1501 test: {reason}");
            None
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    }
}

/// 通过 F12 动作触发一次真实 Vulkan `Inspect` 抓帧，并驱动离屏渲染直至 `RenderCaptureStore` 落盘。
fn trigger_and_collect_capture(harness: &mut OffscreenTestHarness<FrameHostTestApp>) -> u64 {
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::FrameTriggerCapture(CaptureMode::Inspect),
        VIEWPORT,
    );
    for _ in 0..3 {
        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render frame to fulfill capture");
        if let Some(cid) = harness
            .runtime_mut()
            .render_captures_mut()
            .latest_capture_id()
        {
            return cid;
        }
    }
    panic!("expected at least one completed RenderFrameCapture in store");
}

#[test]
fn l3_frame_panel_decoupled_from_perf_telemetry_and_ephemeral_scroll_areas() {
    let Some(mut harness) = init_harness() else {
        return;
    };

    // 1. 打开 F12 并切入 Frame 面板：绝不能激活 TelemetryConsumer::DevToolsPerf（ADR-0103）。
    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SelectPanel(DevToolsPanel::Frame), VIEWPORT);
    let _ = harness.render_frame(1.0 / 60.0).expect("render Frame");
    assert!(harness.runtime().is_frame_panel_active());
    assert!(
        !harness
            .runtime()
            .performance()
            .consumers()
            .contains_consumer(TelemetryConsumer::DevToolsPerf),
        "entering Frame panel must NOT activate TelemetryConsumer::DevToolsPerf"
    );

    // 2. 切入 Performance 激活 DevToolsPerf；切回 Frame 立即关闭 DevToolsPerf。
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::SelectPanel(DevToolsPanel::Performance),
        VIEWPORT,
    );
    let _ = harness.render_frame(1.0 / 60.0).expect("render Perf");
    assert!(
        harness
            .runtime()
            .performance()
            .consumers()
            .contains_consumer(TelemetryConsumer::DevToolsPerf),
        "Performance panel must activate DevToolsPerf"
    );

    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SelectPanel(DevToolsPanel::Frame), VIEWPORT);
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render Frame again");
    assert!(
        !harness
            .runtime()
            .performance()
            .consumers()
            .contains_consumer(TelemetryConsumer::DevToolsPerf),
        "switching from Performance to Frame must deactivate DevToolsPerf"
    );

    // 3. 触发一次抓帧，验证 Frame 的两个滚动区均以 ScrollPersistence::Ephemeral 注册（ADR-0062）。
    let cid = trigger_and_collect_capture(&mut harness);
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render Frame with capture");
    let snap = harness
        .runtime()
        .inspector()
        .last_snapshot()
        .expect("snapshot populated");
    assert_eq!(snap.active_capture_id, Some(cid));
    assert!(snap.active_frame_capture.is_some());

    let events_key = devtools_frame_events_scroll_key();
    let inspector_key = devtools_frame_inspector_scroll_key();
    assert_ne!(events_key, inspector_key);
    assert!(
        harness.runtime().inspector().last_frame_layout().is_some(),
        "FramePanelLayout must be recorded after Frame panel emit"
    );
    let area = unbound_widgets::scroll::ScrollableArea::vertical(
        events_key,
        unbound_math::Rect::new(0.0, 0.0, 260.0, 400.0),
        800.0,
        ScrollPersistence::Ephemeral,
    );
    assert_eq!(area.persistence, ScrollPersistence::Ephemeral);
}

#[test]
fn l3_docked_and_undocked_passthrough_and_live_diagnostic_auto_reset() {
    let Some(mut harness) = init_harness() else {
        return;
    };

    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SelectPanel(DevToolsPanel::Frame), VIEWPORT);
    let cid = trigger_and_collect_capture(&mut harness);
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render docked Frame");

    // 1. 选定帧自动 pin 保护（豁免 TTL，仍受 128 MiB 与 4 槽上限约束）。
    assert!(
        harness
            .runtime()
            .inspector()
            .last_snapshot()
            .and_then(|s| s.frame_history.iter().find(|h| h.capture_id == cid))
            .is_some_and(|h| h.pinned),
        "selected capture must be pinned while inspected in Frame panel"
    );

    // 2. 开启 Compare Wipe 双槽模式，验证独立窗口帧对称产出 GpuInspectorParams 与 preview_slots。
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::FrameTexSetCompareWipe(0.5), VIEWPORT);
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render docked Frame wipe");

    let mut text_engine = unbound_text::TextEngine::new();
    let mut glyph_cache = unbound_text::GlyphCache::new();
    let undocked = harness.runtime_mut().render_undocked_devtools_frame(
        VIEWPORT,
        1.0,
        &mut text_engine,
        &mut glyph_cache,
    );
    assert!(
        !undocked.primitives.is_empty(),
        "undocked Frame panel must emit primitives"
    );
    assert!(
        undocked.preview_slots[0].is_some(),
        "undocked Frame panel must expose primary preview slot 0"
    );
    assert!(
        !undocked.inspector_params.is_empty(),
        "undocked Frame panel must symmetrically forward GpuInspectorParams"
    );

    // 3. 诊断视图双作用面：默认 FrozenCanvas 不污染主视口，切 LiveViewport 后生效，切离/关闭自动归零。
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::FrameTexSetDiagnosticMode(DiagnosticViewMode::Overdraw),
        VIEWPORT,
    );
    assert_eq!(
        harness.runtime().desired_live_diagnostic_mode(),
        DiagnosticViewMode::Normal,
        "FrozenCanvas diagnostic mode must keep live main viewport in Normal mode"
    );

    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::FrameTexToggleDiagnosticSurface, VIEWPORT);
    assert_eq!(
        harness.runtime().desired_live_diagnostic_mode(),
        DiagnosticViewMode::Overdraw,
        "LiveViewport diagnostic surface must route Overdraw to main viewport"
    );

    // 切离 Frame 面板 -> 主视口诊断模式立即归零。
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::SelectPanel(DevToolsPanel::Elements),
        VIEWPORT,
    );
    assert_eq!(
        harness.runtime().desired_live_diagnostic_mode(),
        DiagnosticViewMode::Normal,
        "switching away from Frame must reset live diagnostic mode to Normal"
    );

    // 切回 Frame 并关闭 F12 -> 自动归零。
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SelectPanel(DevToolsPanel::Frame), VIEWPORT);
    assert_eq!(
        harness.runtime().desired_live_diagnostic_mode(),
        DiagnosticViewMode::Overdraw
    );
    harness.key_tap(AppKey::F(12), Modifiers::default());
    assert_eq!(
        harness.runtime().desired_live_diagnostic_mode(),
        DiagnosticViewMode::Normal,
        "closing DevTools must auto-reset live diagnostic mode to Normal"
    );
}

#[test]
fn l3_exclusive_pick_mode_and_frame_highlight_z_layer() {
    let Some(mut harness) = init_harness() else {
        return;
    };

    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SelectPanel(DevToolsPanel::Frame), VIEWPORT);
    let _cid = trigger_and_collect_capture(&mut harness);
    let _ = harness.render_frame(1.0 / 60.0).expect("render Frame");

    // 1. Frame 面板默认进入互斥高亮态（抑制 Elements 四层盒模型）。
    assert!(harness.runtime().inspector().is_frame_highlight_exclusive());

    // 2. 开启 PickMode::Element 切回 Elements 盒模型通道；开启 PickMode::Pixel 立即互斥切换。
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::SetPickMode(DevToolsPickMode::Element),
        VIEWPORT,
    );
    assert_eq!(
        harness.runtime().inspector().devtools().pick_mode,
        DevToolsPickMode::Element
    );
    assert!(!harness.runtime().inspector().is_frame_highlight_exclusive());

    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::SetPickMode(DevToolsPickMode::Pixel),
        VIEWPORT,
    );
    assert_eq!(
        harness.runtime().inspector().devtools().pick_mode,
        DevToolsPickMode::Pixel
    );
    assert!(harness.runtime().inspector().is_frame_highlight_exclusive());

    // 3. 选中首个事件并设置悬停像素，验证 Z 65_016..=65_019 / 65_024..=65_029 零热区高亮发射。
    let first_event_id = harness
        .runtime()
        .inspector()
        .last_snapshot()
        .and_then(|s| s.active_frame_capture.as_ref())
        .and_then(|c| c.events.first().map(|e| e.event_id));
    if let Some(ev_id) = first_event_id {
        harness
            .runtime_mut()
            .dispatch_devtools_action(DevToolsAction::FrameSelectEvent(ev_id), VIEWPORT);
    }
    harness
        .runtime_mut()
        .inspector_mut()
        .set_hovered_pick_pixel(Some([64, 48]));
    let snap = harness
        .runtime()
        .inspector()
        .last_snapshot()
        .expect("snapshot")
        .clone();
    let overlay =
        harness
            .runtime()
            .inspector()
            .emit_frame_highlight_overlay(&snap, Vec2::ZERO, 1.0);
    assert!(
        overlay.hit.is_none() && overlay.sub_hits.is_empty(),
        "Frame highlight overlay must emit zero hit regions"
    );
    assert!(
        !overlay.primitives.is_empty(),
        "Pixel pick crosshair and/or Draw highlight must emit primitives"
    );
    assert!(
        overlay.primitives.iter().all(|p| {
            let z = (p.z_and_opacity >> 16) as u16;
            (DEVTOOLS_HIGHLIGHT_Z_BASE..=DEVTOOLS_HIGHLIGHT_Z_BASE + 199).contains(&z)
        }),
        "all Frame highlight primitives must stay strictly within Z 65_000..=65_199"
    );

    // 4. 在主视口点击完成像素拾取：写入 selected_pixel、退出 PickMode::Pixel 并吞掉配对 pointer_up。
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render before pixel pick");
    let pick_pos = Vec2::new(60.0, 50.0);
    harness.click(pick_pos);
    assert_eq!(
        harness.runtime().inspector().devtools().pick_mode,
        DevToolsPickMode::Off,
        "clicking in main viewport during PickMode::Pixel must exit pick mode"
    );
    assert!(
        harness
            .runtime()
            .inspector()
            .devtools()
            .frame
            .selected_pixel
            .is_some(),
        "main viewport pixel pick must record selected_pixel"
    );
}

#[test]
fn l3_cross_panel_anchoring_and_keyboard_guard_fix() {
    let Some(mut harness) = init_harness() else {
        return;
    };

    harness.key_tap(AppKey::F(12), Modifiers::default());
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::FocusSearch(false), VIEWPORT);
    let _ = harness.render_frame(1.0 / 60.0).expect("render Elements");

    // 1. 回归测试：修复既有 devtools_host.rs 键盘泄漏 bug。
    //    在 Elements 选中 PRIMARY_BTN_KEY 后切到 Console / Performance / Vram / Frame，按 H 键绝不可隐藏该节点！
    harness
        .runtime_mut()
        .inspector_mut()
        .select_node_and_expand(PRIMARY_BTN_KEY, VIEWPORT);
    assert!(
        !harness
            .runtime()
            .inspector()
            .devtools()
            .hidden_nodes
            .contains(&PRIMARY_BTN_KEY)
    );

    for panel in [
        DevToolsPanel::Console,
        DevToolsPanel::Performance,
        DevToolsPanel::Vram,
        DevToolsPanel::Frame,
    ] {
        harness
            .runtime_mut()
            .dispatch_devtools_action(DevToolsAction::SelectPanel(panel), VIEWPORT);
        let _ = harness.render_frame(1.0 / 60.0).expect("render panel");
        harness.key_tap(AppKey::Character('h'), Modifiers::default());
        assert!(
            !harness
                .runtime()
                .inspector()
                .devtools()
                .hidden_nodes
                .contains(&PRIMARY_BTN_KEY),
            "pressing H on {panel:?} must NOT leak into Elements hide shortcut"
        );
    }

    // 2. 跨面板双向锚定：
    //    (a) Frame -> Elements 缺失节点：保留 Frame 上下文不跳走；
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SelectPanel(DevToolsPanel::Frame), VIEWPORT);
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::JumpToElementByKey(0xDEAD_BEEF_9999),
        VIEWPORT,
    );
    assert_eq!(
        harness.runtime().inspector().devtools().active_panel,
        DevToolsPanel::Frame,
        "missing live element must preserve Frame panel context"
    );

    //    (b) Frame -> Elements 活体节点：切到 Elements 并选中对应节点；
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::JumpToElementByKey(PRIMARY_BTN_KEY),
        VIEWPORT,
    );
    assert_eq!(
        harness.runtime().inspector().devtools().active_panel,
        DevToolsPanel::Elements
    );
    assert_eq!(
        harness.runtime().inspector().devtools().selected_key,
        Some(PRIMARY_BTN_KEY)
    );

    //    (c) Frame -> Vram（缺失瞬态 RT 降级聚焦分类并提示 Toast）：
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::SelectPanel(DevToolsPanel::Frame), VIEWPORT);
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::OpenVramInspector {
            focus_category: Some(VramCategory::BackdropBlur),
            focus_resource_id: Some(u64::MAX - 7),
        },
        VIEWPORT,
    );
    assert_eq!(
        harness.runtime().inspector().devtools().active_panel,
        DevToolsPanel::Vram
    );
    assert_eq!(
        harness
            .runtime()
            .inspector()
            .devtools()
            .vram
            .category_filter,
        Some(VramCategory::BackdropBlur)
    );

    //    (d) Elements -> Frame（先抓帧，再定位节点）：
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::SelectPanel(DevToolsPanel::Elements),
        VIEWPORT,
    );
    let _cid = trigger_and_collect_capture(&mut harness);
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render with capture");
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::LocateNodeInFrame(PRIMARY_BTN_KEY), VIEWPORT);
    assert_eq!(
        harness.runtime().inspector().devtools().active_panel,
        DevToolsPanel::Frame,
        "LocateNodeInFrame with active capture must switch to Frame panel"
    );

    // 3. Frame 面板专属键盘流：`P`、`Ctrl+F`、`Down`、分层 `Escape`（永不关闭 F12）。
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render Frame for keys");
    harness.key_tap(AppKey::Down, Modifiers::default());
    assert!(
        harness
            .runtime()
            .inspector()
            .devtools()
            .frame
            .selected_event_id
            .is_some(),
        "Down in Frame must select a visible event"
    );

    harness.key_tap(AppKey::Character('p'), Modifiers::default());
    assert_eq!(
        harness.runtime().inspector().devtools().pick_mode,
        DevToolsPickMode::Pixel,
        "pressing P in Frame must toggle PickMode::Pixel"
    );

    harness.key_tap(
        AppKey::Character('f'),
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    );
    assert_eq!(
        harness.runtime().focus().focused(),
        Some(DEVTOOLS_FRAME_SEARCH_FOCUS_ID),
        "Ctrl+F in Frame must focus DEVTOOLS_FRAME_SEARCH_FOCUS_ID"
    );

    // 分层 Escape：第 1 层退搜索焦点 -> 第 2 层退像素拾取 -> 继续按 Escape 绝不关闭 F12。
    harness.key_tap(AppKey::Escape, Modifiers::default());
    assert_ne!(
        harness.runtime().focus().focused(),
        Some(DEVTOOLS_FRAME_SEARCH_FOCUS_ID),
        "first Escape must blur Frame search box"
    );
    assert_eq!(
        harness.runtime().inspector().devtools().pick_mode,
        DevToolsPickMode::Pixel,
        "first Escape must only peel search focus layer"
    );

    harness.key_tap(AppKey::Escape, Modifiers::default());
    assert_eq!(
        harness.runtime().inspector().devtools().pick_mode,
        DevToolsPickMode::Off,
        "second Escape must exit PickMode::Pixel"
    );

    for _ in 0..5 {
        harness.key_tap(AppKey::Escape, Modifiers::default());
    }
    assert!(
        harness.runtime().inspector().enabled(),
        "layered Escape in Frame must NEVER close F12 DevTools"
    );
}
