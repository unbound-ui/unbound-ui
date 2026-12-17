//! `unbound-app` 拖拽悬停态修饰键标脏与 `DragProxy` 离屏快照通道回归测试（工单 #1303，父 Spec #1299）。
//!
//! 覆盖：
//! 1. 静止按放 `Alt` / `Ctrl` / `Shift`（及组合键）在拖拽态、外部文件悬停态、通用外部载荷悬停态、
//!    管理员提权悬停态与 `DragProxy` 活跃态下实时触发 `AppEvent::ModifiersChanged` 与 `DirtyFlags::PAINT`；
//! 2. 非拖拽且非悬停态（含普通鼠标悬停、释放指针后、取消/完成投放后）静默不标脏、不派发多余事件；
//! 3. `DragProxyContent` 构造契约与 `MultiWindowCoordinator` 代理窗生命周期（创建、跨帧复用、关闭清理）。

use std::path::PathBuf;
use std::sync::Arc;

use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, DragProxyContent, EventOutcome,
    Modifiers, MultiWindowCoordinator, ViewBuilder, WindowAcquireStrategy,
};
use unbound_gpu::{GpuTransform, PrimType, SnapshotFeather};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_platform::backend::PlatformApp;
use unbound_platform::{
    FloatingWindowCapabilities, PlatformDragPayload, ScreenRect, WindowConfig, WindowId,
};
use unbound_widgets::{ButtonDesc, DragFeedbackHudSpec, DragSnapshotComposite};
use unbound_workspace::DropEffect;

#[derive(Default)]
struct ModProbeApp {
    seen_modifiers: Vec<Modifiers>,
}

impl Application for ModProbeApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::ModifiersChanged { modifiers } = event {
            self.seen_modifiers.push(modifiers);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.button(
            9101,
            ButtonDesc::new(Rect::new(0.0, 0.0, 240.0, 120.0), "DropZone"),
        );
    }
}

fn mod_alt() -> Modifiers {
    Modifiers {
        alt: true,
        ..Modifiers::default()
    }
}

fn mod_ctrl() -> Modifiers {
    Modifiers {
        ctrl: true,
        ..Modifiers::default()
    }
}

fn mod_shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

fn mod_ctrl_shift() -> Modifiers {
    Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::default()
    }
}

#[test]
fn modifiers_changed_is_silent_when_idle_or_plain_hovering() {
    let mut rt = AppRuntime::new(ModProbeApp::default(), Vec2::new(320.0, 240.0));
    let _ = rt.frame(0.0);
    assert_eq!(rt.dirty(), DirtyFlags::NONE);
    assert!(!rt.is_drag_or_hover_active());

    // 1. 纯空闲态下按放 Alt / Ctrl / Shift / Ctrl+Shift 全部静默，仅更新上下文快照。
    for mods in [
        mod_alt(),
        mod_ctrl(),
        mod_shift(),
        mod_ctrl_shift(),
        Modifiers::default(),
    ] {
        assert_eq!(rt.notify_modifiers_changed(mods), DirtyFlags::NONE);
        assert_eq!(rt.context().modifiers(), mods);
        assert_eq!(rt.dirty(), DirtyFlags::NONE);
    }
    assert!(rt.app().seen_modifiers.is_empty());

    // 2. 普通无按键鼠标移动悬停在控件上也不属于拖拽/外部拖放悬停态，仍保持静默不标脏。
    let _ = rt.pointer_move(Vec2::new(50.0, 50.0));
    let _ = rt.frame(0.0);
    assert!(!rt.is_drag_or_hover_active());
    assert_eq!(rt.notify_modifiers_changed(mod_alt()), DirtyFlags::NONE);
    assert_eq!(rt.notify_modifiers_changed(mod_ctrl()), DirtyFlags::NONE);
    assert_eq!(
        rt.notify_modifiers_changed(Modifiers::default()),
        DirtyFlags::NONE
    );
    assert_eq!(rt.dirty(), DirtyFlags::NONE);
    assert!(rt.app().seen_modifiers.is_empty());
}

#[test]
fn modifiers_changed_dispatches_and_marks_paint_across_all_drag_and_hover_modes() {
    let mut rt = AppRuntime::new(ModProbeApp::default(), Vec2::new(320.0, 240.0));
    let _ = rt.frame(0.0);

    // A. 进程内左键按下拖拽态：静止按放 Alt / Ctrl / Shift / Ctrl+Shift 逐次标脏，重复值去重。
    let _ = rt.pointer_down(Vec2::new(40.0, 40.0), PointerButton::Left);
    let _ = rt.frame(0.0);
    assert!(rt.is_drag_or_hover_active());

    let sequence = [
        mod_alt(),
        mod_ctrl(),
        mod_shift(),
        mod_ctrl_shift(),
        Modifiers::default(),
    ];
    for mods in sequence {
        let dirty = rt.notify_modifiers_changed(mods);
        assert!(dirty.contains(DirtyFlags::PAINT));
        assert!(rt.dirty().contains(DirtyFlags::PAINT));
        let _ = rt.frame(0.0);
        // 相同修饰键重复上报不得再次派发或标脏。
        assert_eq!(rt.notify_modifiers_changed(mods), DirtyFlags::NONE);
        assert_eq!(rt.dirty(), DirtyFlags::NONE);
    }
    assert_eq!(rt.app().seen_modifiers, sequence);

    // 释放指针后退出拖拽态，再次按放修饰键恢复静默。
    let _ = rt.pointer_up(Vec2::new(40.0, 40.0), PointerButton::Left);
    let _ = rt.frame(0.0);
    assert!(!rt.is_drag_or_hover_active());
    assert_eq!(rt.notify_modifiers_changed(mod_ctrl()), DirtyFlags::NONE);
    assert_eq!(
        rt.notify_modifiers_changed(Modifiers::default()),
        DirtyFlags::NONE
    );
    assert_eq!(rt.app().seen_modifiers.len(), sequence.len());

    // B. 外部文件悬停态（file_hover_at -> 静止按放 Alt/Shift -> file_drop_at 后静默）。
    let _ = rt.file_hover_at(
        vec![PathBuf::from("asset.png")],
        Vec2::new(60.0, 60.0),
        Modifiers::default(),
    );
    let _ = rt.frame(0.0);
    assert!(rt.is_drag_or_hover_active());
    assert!(
        rt.notify_modifiers_changed(mod_alt())
            .contains(DirtyFlags::PAINT)
    );
    let _ = rt.frame(0.0);
    assert!(
        rt.notify_modifiers_changed(mod_shift())
            .contains(DirtyFlags::PAINT)
    );
    let _ = rt.frame(0.0);

    let _ = rt.file_drop_at(
        vec![PathBuf::from("asset.png")],
        Vec2::new(60.0, 60.0),
        mod_shift(),
    );
    let _ = rt.frame(0.0);
    assert!(!rt.is_drag_or_hover_active());
    assert_eq!(
        rt.notify_modifiers_changed(Modifiers::default()),
        DirtyFlags::NONE
    );

    // C. 通用多形态外部载荷悬停态（dropped=false 激活，dropped=true 恢复静默）。
    let _ = rt.notify_inbound_drag_payload(
        PlatformDragPayload::from_files(vec![PathBuf::from("clip.mp4")]),
        false,
    );
    let _ = rt.frame(0.0);
    assert!(rt.is_drag_or_hover_active());
    assert!(
        rt.notify_modifiers_changed(mod_ctrl())
            .contains(DirtyFlags::PAINT)
    );
    let _ = rt.frame(0.0);

    let _ = rt.notify_inbound_drag_payload(
        PlatformDragPayload::from_files(vec![PathBuf::from("clip.mp4")]),
        true,
    );
    let _ = rt.frame(0.0);
    assert!(!rt.is_drag_or_hover_active());
    assert_eq!(
        rt.notify_modifiers_changed(Modifiers::default()),
        DirtyFlags::NONE
    );

    // D. 管理员降级模式外部悬停轮询态（hovering=true 激活，hovering=false 恢复静默）。
    let _ = rt.notify_elevated_drag_hover(true, Some(Vec2::new(80.0, 80.0)), (80, 80));
    let _ = rt.frame(0.0);
    assert!(rt.is_drag_or_hover_active());
    assert!(
        rt.notify_modifiers_changed(mod_alt())
            .contains(DirtyFlags::PAINT)
    );
    let _ = rt.frame(0.0);

    let _ = rt.notify_elevated_drag_hover(false, None, (80, 80));
    let _ = rt.frame(0.0);
    assert!(!rt.is_drag_or_hover_active());
    assert_eq!(
        rt.notify_modifiers_changed(Modifiers::default()),
        DirtyFlags::NONE
    );
}

#[test]
fn multi_window_drag_proxy_reuses_pooled_window_updates_frames_and_cleans_up_on_close() {
    let primary_cfg = WindowConfig::default().with_title("Primary");
    let mut coord =
        MultiWindowCoordinator::new(primary_cfg.clone(), |_: WindowId, _: &WindowConfig| {
            ModProbeApp::default()
        })
        .with_window_acquire_strategy(WindowAcquireStrategy::OnDemand);
    coord.set_headless_capabilities(FloatingWindowCapabilities::win32_full());
    let main_id = WindowId(1);
    coord.register_headless_window(main_id, primary_cfg);

    let hud_move = DragFeedbackHudSpec::InAppFileDrag {
        effect: DropEffect::Move,
        item_count: 3,
        target_label: Some("Textures".to_owned()),
        hold_progress: None,
        reject_reason: None,
        guard_state: unbound_workspace::DragGuardVisualState::Armed,
    };
    let hud_copy = DragFeedbackHudSpec::InAppFileDrag {
        effect: DropEffect::Copy,
        item_count: 3,
        target_label: Some("Textures".to_owned()),
        hold_progress: None,
        reject_reason: None,
        guard_state: unbound_workspace::DragGuardVisualState::Armed,
    };

    // 1. 首次启动 DragProxy 复合载荷（携带本地纹理槽位与多选计数）。
    let content_frame_1 =
        DragProxyContent::with_texture_slot(hud_move, 42, Vec2::new(144.0, 96.0), 3);
    coord.sync_drag_proxy_composite_state(
        main_id,
        "Move 3 items",
        ScreenRect::new(120, 140, 280, 150),
        true,
        content_frame_1,
    );
    assert!(coord.is_drag_proxy_active());

    let proxy_req = coord
        .take_window_request()
        .expect("initial DragProxy window request expected");
    let proxy_id = WindowId(2);
    coord.register_headless_window(proxy_id, proxy_req);

    // 首帧渲染确认纹理槽位 42 与实时 HUD 字形同时产出。
    {
        let proxy_ctx = coord.registry_mut().get_mut(proxy_id).unwrap();
        proxy_ctx
            .runtime
            .sync_physical_viewport(Vec2::new(280.0, 150.0), 1.0);
        let _ = proxy_ctx.runtime.frame(0.0);
        assert!(
            proxy_ctx
                .runtime
                .host_primitives()
                .iter()
                .any(|p| { p.prim_type() == PrimType::Image && p.border_token_or_tex == 42 })
        );
        assert!(
            proxy_ctx
                .runtime
                .host_primitives()
                .iter()
                .any(|p| p.prim_type() == PrimType::Glyph)
        );
    }

    // 2. 跨帧更新 HUD（按住 Ctrl 切换为 Copy），代理窗继续复用既有池化窗口且无新窗请求。
    let content_frame_2 =
        DragProxyContent::with_texture_slot(hud_copy, 42, Vec2::new(144.0, 96.0), 3);
    coord.sync_drag_proxy_composite_state(
        main_id,
        "Copy 3 items",
        ScreenRect::new(136, 152, 280, 150),
        true,
        content_frame_2.clone(),
    );
    assert!(
        coord.take_window_request().is_none(),
        "subsequent frames must reuse the live DragProxy window without spawning a duplicate"
    );
    assert_eq!(
        coord
            .registry()
            .get(proxy_id)
            .unwrap()
            .runtime
            .drag_proxy_content(),
        Some(&content_frame_2)
    );

    // 3. 关闭代理窗后彻底清除活跃态与运行时载荷，防止残影泄漏至下次拖拽。
    coord.close_drag_proxy_ghost_window();
    assert!(!coord.is_drag_proxy_active());
    assert!(
        coord
            .registry()
            .get(proxy_id)
            .unwrap()
            .runtime
            .drag_proxy_content()
            .is_none()
    );

    // 4. 第二次起拖复用同一池化代理窗 ID，验证纯 Snapshot 回退路径也可正常装载。
    let dummy_snapshot = Arc::new(DragSnapshotComposite {
        primitives: Vec::new(),
        transforms: vec![GpuTransform::IDENTITY],
        clips: Vec::new(),
        payloads: Vec::new(),
        content_size: Vec2::new(120.0, 80.0),
        envelope_size: Vec2::new(120.0, 80.0),
        feather: SnapshotFeather::NONE,
        sampled_count: 1,
        synthesized_backplate_count: 0,
    });
    let content_round_2 = DragProxyContent::with_snapshot(
        DragFeedbackHudSpec::tab_drag("Split Right"),
        dummy_snapshot,
        1,
    );
    coord.sync_drag_proxy_composite_state(
        main_id,
        "Split Right",
        ScreenRect::new(200, 180, 260, 130),
        true,
        content_round_2.clone(),
    );
    assert!(coord.is_drag_proxy_active());
    assert!(
        coord.take_window_request().is_none(),
        "second drag must reuse the pooled DragProxy window"
    );
    assert_eq!(
        coord
            .registry()
            .get(proxy_id)
            .unwrap()
            .runtime
            .drag_proxy_content(),
        Some(&content_round_2)
    );

    coord.close_drag_proxy_ghost_window();
    assert!(!coord.is_drag_proxy_active());
}
