//! 3D 视口运行时集成测试（无头模式）。
//!
//! 覆盖 Issue #245 / #256 / #258 / #259 的运行时契约：
//! 占位渲染与外部纹理软件降级、GPU Bindless 槽位切换、多实例并发布局、
//! 零尺寸退化安全跳过、多按键拖拽与滚轮手势路由、高 Z 轴 HUD 按钮命中优先级、
//! `set_viewport_render_scale` 零重排轻量同步，以及分屏动画调整与设备恢复槽位失效。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use unbound_abi::{Dim, Edges, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome,
    ExternalTextureHandle, Modifiers, ViewBuilder,
};
use unbound_gpu::ViewportId;
use unbound_gpu::data::PrimType;
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::button::emit_button;
use unbound_widgets::diff::SceneDiff;
use unbound_widgets::{ButtonDesc, Viewport3DDesc, Viewport3DGesture, Viewport3DGestureEvent};

const VP_KEY_1: u64 = 1001;
const VP_KEY_2: u64 = 1002;
const HUD_BUTTON_KEY: u64 = 2001;

fn prim_type_of(prim: &unbound_gpu::data::GpuPrimitiveInstance) -> PrimType {
    PrimType::from_u8((prim.prim_type_and_flags & 0xFF) as u8)
}

/// 单 3D 视口测试应用，支持动态尺寸、降级外部纹理与视图重建计数。
struct SingleViewportApp {
    viewport_id: ViewportId,
    size: Vec2,
    render_scale: f32,
    fallback_external: Option<ExternalTextureHandle>,
    interactive: bool,
    view_calls: Arc<AtomicUsize>,
}

struct SingleViewportState {
    size: Vec2,
    fallback_external: Option<ExternalTextureHandle>,
}

impl Application for SingleViewportApp {
    type State = SingleViewportState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SingleViewportState {
            size: self.size,
            fallback_external: self.fallback_external,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        self.view_calls.fetch_add(1, Ordering::Relaxed);
        let mut desc = Viewport3DDesc::new(self.viewport_id)
            .with_size(state.size)
            .with_render_scale(self.render_scale)
            .with_interactive(self.interactive)
            .with_alt("Primary 3D Viewport");
        if let Some(handle) = state.fallback_external {
            desc = desc.with_fallback_external_texture(Some(handle.0));
        }
        view.viewport_3d(VP_KEY_1, desc);
    }
}

/// 1. 占位渲染 -> 外部纹理软件降级 -> GPU Bindless 槽位提交与通道派发计数回环。
#[test]
fn placeholder_fallback_external_texture_and_gpu_slot_transition() {
    let vp_id = ViewportId::new(1);
    let view_calls = Arc::new(AtomicUsize::new(0));
    let app = SingleViewportApp {
        viewport_id: vp_id,
        size: Vec2::new(320.0, 200.0),
        render_scale: 1.0,
        fallback_external: None,
        interactive: true,
        view_calls,
    };
    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));

    // 首帧未绑定任何纹理：应发射占位图元（无 `PrimType::Image`）。
    let r1 = rt.frame(0.0);
    assert_eq!(r1.active_viewports_3d, 1);
    assert_eq!(r1.viewports_3d.len(), 1);
    assert_eq!(r1.viewports_3d[0].viewport_id, vp_id);
    assert_eq!(r1.viewports_3d[0].physical_size, Some((320, 200)));
    assert_eq!(r1.viewport_resize_count, 1);
    assert_eq!(r1.viewport_pass_dispatches, 0);
    let image_prims_1: Vec<_> = rt
        .scene()
        .primitives
        .iter()
        .filter(|p| prim_type_of(p) == PrimType::Image)
        .collect();
    assert!(image_prims_1.is_empty());

    // 上传外部 RGBA8 纹理并绑定为软件降级目标，随后提交外部槽位 52。
    let ext_handle = rt
        .asset_hub_mut()
        .upload_external_rgba8(2, 2, true, vec![255u8; 16]);
    rt.state_mut().fallback_external = Some(ext_handle);
    rt.asset_hub_mut()
        .commit_external_texture_slot(ext_handle, Ok(52));
    rt.invalidate();

    let r2 = rt.frame(0.0);
    assert_eq!(r2.active_viewports_3d, 1);
    assert_eq!(
        r2.viewports_3d[0].fallback_external_texture,
        Some(ext_handle)
    );
    let image_prims_2: Vec<_> = rt
        .scene()
        .primitives
        .iter()
        .filter(|p| prim_type_of(p) == PrimType::Image)
        .collect();
    assert_eq!(image_prims_2.len(), 1);
    assert_eq!(image_prims_2[0].border_token_or_tex, 52);

    // GPU 离屏视口槽位就绪（槽位 60）后应优先覆盖软件降级纹理。
    rt.commit_viewport_3d_slot(vp_id, Some(60));
    rt.record_viewport_pass_dispatches(2);
    let r3 = rt.frame(0.0);
    assert_eq!(r3.viewport_pass_dispatches, 2);
    let image_prims_3: Vec<_> = rt
        .scene()
        .primitives
        .iter()
        .filter(|p| prim_type_of(p) == PrimType::Image)
        .collect();
    assert_eq!(image_prims_3.len(), 1);
    assert_eq!(image_prims_3[0].border_token_or_tex, 60);
    // 验证 3D 视口发射的 `PrimType::Image` 图元携带默认 8px 圆角遮罩（`corner_radii`）。
    let expected_radii = unbound_math::f16::pack_radii([8.0; 4]);
    assert_eq!(image_prims_3[0].corner_radii, expected_radii);

    // 下一帧通道派发计数应清零，不重复累计。
    let r4 = rt.frame(0.0);
    assert_eq!(r4.viewport_pass_dispatches, 0);
}

/// 双 3D 视口并发布局测试应用。
struct DualViewportApp;

impl Application for DualViewportApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.row(9001, |row| {
            row.viewport_3d(
                VP_KEY_1,
                Viewport3DDesc::new(ViewportId::new(1))
                    .with_size(Vec2::new(400.0, 300.0))
                    .with_render_scale(1.0)
                    .with_alt("Left Viewport"),
            );
            row.viewport_3d(
                VP_KEY_2,
                Viewport3DDesc::new(ViewportId::new(2))
                    .with_size(Vec2::new(200.0, 150.0))
                    .with_render_scale(1.5)
                    .with_alt("Right Viewport"),
            );
        });
    }
}

/// 2. 多实例 `ViewportId(1)` 与 `ViewportId(2)` 并发布局、物理目标尺寸推导与 resize 统计。
#[test]
fn multi_instance_concurrent_layout_physical_extent_and_resize_count() {
    let mut rt = AppRuntime::new(DualViewportApp, Vec2::new(1000.0, 600.0));
    rt.sync_physical_viewport(Vec2::new(2000.0, 1200.0), 2.0);

    let r1 = rt.frame(0.0);
    assert_eq!(r1.active_viewports_3d, 2);
    assert_eq!(r1.viewports_3d.len(), 2);
    assert_eq!(r1.viewport_resize_count, 2);

    let e1 = r1
        .viewports_3d
        .iter()
        .find(|e| e.viewport_id == ViewportId::new(1))
        .expect("viewport 1 entry");
    let e2 = r1
        .viewports_3d
        .iter()
        .find(|e| e.viewport_id == ViewportId::new(2))
        .expect("viewport 2 entry");

    // `VP_KEY_2` 请求 `render_scale = 1.5`，经 `MAX_VIEWPORT_RENDER_SCALE (1.0)` 钳制为 `1.0`，
    // 在 `effective_scale = 2.0` 下对应物理尺寸 `200 * 2.0 * 1.0 = 400`、`150 * 2.0 * 1.0 = 300`。
    assert_eq!(e1.physical_size, Some((800, 600)));
    assert_eq!(e2.physical_size, Some((400, 300)));
    assert!((e1.effective_scale - 2.0).abs() < 1e-4);
    assert!((e2.render_scale - 1.0).abs() < 1e-4);

    // 稳态重绘帧：尺寸未变化，resize 计数应为 0。
    rt.invalidate();
    let r2 = rt.frame(0.0);
    assert_eq!(r2.active_viewports_3d, 2);
    assert_eq!(r2.viewport_resize_count, 0);
}

/// 3. 退化零宽 / 零高尺寸安全跳过（零图元、不计入活跃视口），恢复尺寸后正常恢复。
#[test]
fn degenerate_zero_size_safe_skip_and_recovery() {
    let vp_id = ViewportId::new(3);
    let view_calls = Arc::new(AtomicUsize::new(0));
    let app = SingleViewportApp {
        viewport_id: vp_id,
        size: Vec2::new(0.0, 300.0),
        render_scale: 1.0,
        fallback_external: None,
        interactive: true,
        view_calls,
    };
    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));

    // 零宽退化帧。
    let r_zero_w = rt.frame(0.0);
    assert_eq!(r_zero_w.active_viewports_3d, 0);
    assert!(r_zero_w.viewports_3d.is_empty());
    assert_eq!(r_zero_w.viewport_resize_count, 0);
    assert_eq!(r_zero_w.primitives, 0);

    // 零高退化帧。
    rt.state_mut().size = Vec2::new(400.0, 0.0);
    rt.invalidate();
    let r_zero_h = rt.frame(0.0);
    assert_eq!(r_zero_h.active_viewports_3d, 0);
    assert!(r_zero_h.viewports_3d.is_empty());
    assert_eq!(r_zero_h.viewport_resize_count, 0);
    assert_eq!(r_zero_h.primitives, 0);

    // 恢复正常尺寸后应完整发射图元并记录一次尺寸变化。
    rt.state_mut().size = Vec2::new(400.0, 300.0);
    rt.invalidate();
    let r_restored = rt.frame(0.0);
    assert_eq!(r_restored.active_viewports_3d, 1);
    assert_eq!(r_restored.viewports_3d[0].physical_size, Some((400, 300)));
    assert_eq!(r_restored.viewport_resize_count, 1);
    assert!(r_restored.primitives > 0);
}

/// 4. 多按键手势（左键旋转、右键平移、Shift+左键平移、滚轮缩放）与 `FrameReport` 往返验证。
#[test]
fn multi_button_gestures_and_wheel_round_trip() {
    let vp_id = ViewportId::new(4);
    let view_calls = Arc::new(AtomicUsize::new(0));
    let app = SingleViewportApp {
        viewport_id: vp_id,
        size: Vec2::new(500.0, 400.0),
        render_scale: 1.0,
        fallback_external: None,
        interactive: true,
        view_calls,
    };
    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 左键拖拽 -> OrbitDelta。
    rt.pointer_down(Vec2::new(100.0, 100.0), PointerButton::Left);
    rt.pointer_move(Vec2::new(124.0, 112.0));
    rt.pointer_up(Vec2::new(124.0, 112.0), PointerButton::Left);
    let r_orbit = rt.frame(0.0);
    assert_eq!(
        r_orbit.viewport_gesture_events,
        vec![Viewport3DGestureEvent {
            viewport_id: vp_id,
            gesture: Viewport3DGesture::OrbitDelta { dx: 24.0, dy: 12.0 },
        }]
    );

    // 右键拖拽 -> PanDelta。
    rt.pointer_down(Vec2::new(150.0, 150.0), PointerButton::Right);
    rt.pointer_move(Vec2::new(140.0, 170.0));
    rt.pointer_up(Vec2::new(140.0, 170.0), PointerButton::Right);
    let r_pan_right = rt.frame(0.0);
    assert_eq!(
        r_pan_right.viewport_gesture_events,
        vec![Viewport3DGestureEvent {
            viewport_id: vp_id,
            gesture: Viewport3DGesture::PanDelta {
                dx: -10.0,
                dy: 20.0,
            },
        }]
    );

    // Shift + 左键拖拽 -> PanDelta（通过 `key` 更新修饰键并配合 `set_modifiers` 复位）。
    rt.key(
        AppKey::Character(' '),
        true,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    );
    rt.pointer_down(Vec2::new(200.0, 200.0), PointerButton::Left);
    rt.pointer_move(Vec2::new(215.0, 195.0));
    rt.pointer_up(Vec2::new(215.0, 195.0), PointerButton::Left);
    rt.set_modifiers(Modifiers::default());
    let r_pan_shift = rt.frame(0.0);
    assert_eq!(
        r_pan_shift.viewport_gesture_events,
        vec![Viewport3DGestureEvent {
            viewport_id: vp_id,
            gesture: Viewport3DGesture::PanDelta { dx: 15.0, dy: -5.0 },
        }]
    );

    // 滚轮 -> ZoomDelta，且下一帧自动排空。
    rt.wheel(Vec2::new(200.0, 200.0), Vec2::new(0.0, 3.0));
    let r_zoom = rt.frame(0.0);
    assert_eq!(
        r_zoom.viewport_gesture_events,
        vec![Viewport3DGestureEvent {
            viewport_id: vp_id,
            gesture: Viewport3DGesture::ZoomDelta { delta: 3.0 },
        }]
    );
    let r_empty = rt.frame(0.0);
    assert!(r_empty.viewport_gesture_events.is_empty());
}

/// 上层 HUD 按钮覆盖 3D 视口测试应用。
struct HudOverlayApp;

struct HudOverlayState {
    hud_clicks: u32,
}

impl Application for HudOverlayApp {
    type State = HudOverlayState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        HudOverlayState { hud_clicks: 0 }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            if node == HUD_BUTTON_KEY {
                state.hud_clicks += 1;
                return EventOutcome::new(DirtyFlags::PAINT);
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.viewport_3d(
            VP_KEY_1,
            Viewport3DDesc::new(ViewportId::new(5))
                .with_size(Vec2::new(400.0, 300.0))
                .with_z(0)
                .with_alt("Scene Viewport"),
        );
        // 在视口左上角叠加更高 Z 序的 HUD 工具栏按钮。
        let mut hud_btn = ButtonDesc::new(Rect::new(20.0, 20.0, 100.0, 36.0), "Reset Camera");
        hud_btn.z = 16;
        let control = view.ctx.control_state(HUD_BUTTON_KEY, false, false);
        let out = emit_button(HUD_BUTTON_KEY, &hud_btn, control, &mut []);
        view.push(HUD_BUTTON_KEY, out);
    }
}

/// 5. 高 Z 序 HUD 按钮命中优先级：点击/拖拽 HUD 按钮触发按钮点击且产出零视口手势。
#[test]
fn upper_z_hud_button_overlay_blocks_viewport_gestures() {
    let mut rt = AppRuntime::new(HudOverlayApp, Vec2::new(600.0, 400.0));
    let _ = rt.frame(0.0);

    // 点击位于 HUD 按钮内部的坐标 `(50, 36)`。
    rt.pointer_down(Vec2::new(50.0, 36.0), PointerButton::Left);
    rt.pointer_move(Vec2::new(52.0, 37.0));
    rt.pointer_up(Vec2::new(52.0, 37.0), PointerButton::Left);
    let r_hud = rt.frame(0.0);
    assert_eq!(rt.state().hud_clicks, 1);
    assert!(
        r_hud.viewport_gesture_events.is_empty(),
        "clicking upper-Z HUD button must not emit viewport gestures"
    );

    // 在暴露的 3D 视口空白区域 `(250, 180)` 拖拽，应触发视口旋转且不增加按钮点击数。
    rt.pointer_down(Vec2::new(250.0, 180.0), PointerButton::Left);
    rt.pointer_move(Vec2::new(280.0, 190.0));
    rt.pointer_up(Vec2::new(280.0, 190.0), PointerButton::Left);
    let r_vp = rt.frame(0.0);
    assert_eq!(rt.state().hud_clicks, 1);
    assert_eq!(
        r_vp.viewport_gesture_events,
        vec![Viewport3DGestureEvent {
            viewport_id: ViewportId::new(5),
            gesture: Viewport3DGesture::OrbitDelta { dx: 30.0, dy: 10.0 },
        }]
    );
}

/// 6. `set_viewport_render_scale` 更新物理目标尺寸与 resize 计数，且不触发布局重算。
#[test]
fn set_viewport_render_scale_updates_physical_size_without_layout() {
    let vp_id = ViewportId::new(6);
    let view_calls = Arc::new(AtomicUsize::new(0));
    let app = SingleViewportApp {
        viewport_id: vp_id,
        size: Vec2::new(640.0, 360.0),
        render_scale: 1.0,
        fallback_external: None,
        interactive: true,
        view_calls: Arc::clone(&view_calls),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));

    let r1 = rt.frame(0.0);
    assert_eq!(r1.viewports_3d[0].physical_size, Some((640, 360)));
    assert_eq!(r1.viewport_resize_count, 1);
    let calls_after_init = view_calls.load(Ordering::Relaxed);

    // 稳态空帧确认快路径生效。
    let r_idle = rt.frame(0.0);
    assert_eq!(r_idle.diff, SceneDiff::Identical);
    assert_eq!(view_calls.load(Ordering::Relaxed), calls_after_init);

    // 动态调整渲染分辨率倍率至 0.5：不得触发布局重算或 `view()` 重建。
    rt.set_viewport_render_scale(vp_id, 0.5);
    let r_scaled = rt.frame(0.0);
    assert_eq!(r_scaled.diff, SceneDiff::Identical);
    assert_eq!(r_scaled.dirty, DirtyFlags::NONE);
    assert_eq!(view_calls.load(Ordering::Relaxed), calls_after_init);
    assert_eq!(r_scaled.active_viewports_3d, 1);
    assert!((r_scaled.viewports_3d[0].render_scale - 0.5).abs() < 1e-6);
    assert_eq!(r_scaled.viewports_3d[0].physical_size, Some((320, 180)));
    assert_eq!(r_scaled.viewport_resize_count, 1);

    // 紧接着的下一帧不应重复计入 resize。
    let r_next = rt.frame(0.0);
    assert_eq!(r_next.viewport_resize_count, 0);
    assert_eq!(r_next.viewports_3d[0].physical_size, Some((320, 180)));
}

/// 分屏动画宽度驱动的 3D 视口测试应用。
struct SplitPaneViewportApp;

struct SplitPaneViewportState {
    pane_width: f32,
    fallback_external: Option<ExternalTextureHandle>,
}

impl Application for SplitPaneViewportApp {
    type State = SplitPaneViewportState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SplitPaneViewportState {
            pane_width: 200.0,
            fallback_external: None,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        let mut desc = Viewport3DDesc::new(ViewportId::new(7))
            .with_size(Vec2::new(state.pane_width, 360.0))
            .with_alt("Split Pane Viewport");
        if let Some(handle) = state.fallback_external {
            desc = desc.with_fallback_external_texture(Some(handle.0));
        }
        view.viewport_3d_with_layout(
            VP_KEY_1,
            RawNodeDesc::container()
                .width(Dim::px(state.pane_width))
                .height(Dim::px(360.0)),
            desc,
        );
    }
}

/// 7. 分屏动画逐帧调整尺寸与模拟 `recover_gpu` 槽位失效恢复（零黑帧与零陈旧槽位）。
#[test]
fn animated_split_pane_resize_and_gpu_slot_invalidation_recovery() {
    let vp_id = ViewportId::new(7);
    let mut rt = AppRuntime::new(SplitPaneViewportApp, Vec2::new(900.0, 600.0));

    // 预备软件降级外部纹理与初始 GPU Bindless 槽位。
    let fallback_h = rt
        .asset_hub_mut()
        .upload_external_rgba8(2, 2, true, vec![200u8; 16]);
    rt.asset_hub_mut()
        .commit_external_texture_slot(fallback_h, Ok(51));
    rt.state_mut().fallback_external = Some(fallback_h);
    rt.commit_viewport_3d_slot(vp_id, Some(61));

    // 模拟分屏拖拽动画经过 5 个中间宽度帧。
    for width in [200.0_f32, 260.0, 320.0, 380.0, 440.0] {
        rt.state_mut().pane_width = width;
        rt.invalidate();
        let report = rt.frame(1.0 / 60.0);
        assert_eq!(report.active_viewports_3d, 1);
        assert_eq!(report.viewport_resize_count, 1);
        assert_eq!(
            report.viewports_3d[0].physical_size,
            Some((width as u32, 360))
        );
        let img = rt
            .scene()
            .primitives
            .iter()
            .find(|p| prim_type_of(p) == PrimType::Image)
            .expect("viewport image primitive");
        assert_eq!(img.border_token_or_tex, 61);
    }

    // 模拟 `recover_gpu`：失效全部 3D 视口 GPU 槽位，下一帧无缝回退到软件降级外部纹理 51。
    rt.invalidate_all_viewport_3d_slots();
    assert_eq!(rt.viewport_3d_slot(vp_id), None);
    let r_fallback = rt.frame(1.0 / 60.0);
    assert_eq!(r_fallback.active_viewports_3d, 1);
    let img_fallback = rt
        .scene()
        .primitives
        .iter()
        .find(|p| prim_type_of(p) == PrimType::Image)
        .expect("fallback external texture primitive");
    assert_eq!(img_fallback.border_token_or_tex, 51);

    // 模拟设备恢复完成并重新提交新 GPU 槽位 62。
    rt.commit_viewport_3d_slot(vp_id, Some(62));
    let r_recovered = rt.frame(1.0 / 60.0);
    assert_eq!(r_recovered.active_viewports_3d, 1);
    let img_recovered = rt
        .scene()
        .primitives
        .iter()
        .find(|p| prim_type_of(p) == PrimType::Image)
        .expect("recovered gpu slot primitive");
    assert_eq!(img_recovered.border_token_or_tex, 62);
}

#[test]
fn runtime_emits_viewport_3d_events_for_gestures_double_click_and_shortcuts() {
    use unbound_app::{
        ViewPreset, Viewport3DDragMode, Viewport3DEvent, Viewport3DNavigationConfig,
        Viewport3DNavigationPreset,
    };

    let vp_id = ViewportId::new(41);
    let app = SingleViewportApp {
        viewport_id: vp_id,
        size: Vec2::new(400.0, 300.0),
        render_scale: 1.0,
        fallback_external: None,
        interactive: true,
        view_calls: Arc::new(AtomicUsize::new(0)),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 1. Standard left-drag emits DragStart(Orbit), Gesture(OrbitDelta), DragEnd.
    let _ = rt.pointer_down(Vec2::new(100.0, 100.0), PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(120.0, 110.0));
    let _ = rt.pointer_up(Vec2::new(120.0, 110.0), PointerButton::Left);
    let r_drag = rt.frame(0.0);
    assert_eq!(
        r_drag.viewport_3d_events,
        vec![
            (
                vp_id,
                Viewport3DEvent::DragStart {
                    mode: Viewport3DDragMode::Orbit,
                },
            ),
            (
                vp_id,
                Viewport3DEvent::Gesture(Viewport3DGesture::OrbitDelta { dx: 20.0, dy: 10.0 }),
            ),
            (vp_id, Viewport3DEvent::DragEnd),
        ]
    );

    // 2. Double-click on interactive Viewport3D emits FocusBounds.
    let _ = rt.pointer_down(Vec2::new(120.0, 110.0), PointerButton::Left);
    let _ = rt.pointer_up(Vec2::new(120.0, 110.0), PointerButton::Left);
    let _ = rt.pointer_down(Vec2::new(120.0, 110.0), PointerButton::Left);
    let _ = rt.pointer_up(Vec2::new(120.0, 110.0), PointerButton::Left);
    let r_dbl = rt.frame(0.0);
    assert!(
        r_dbl
            .viewport_3d_events
            .iter()
            .any(|(id, ev)| *id == vp_id && *ev == Viewport3DEvent::FocusBounds),
        "double click on interactive viewport must emit FocusBounds: {:?}",
        r_dbl.viewport_3d_events
    );

    // 3. Focused Viewport3D handles standard 3D shortcuts: F, R, 5, 1/3/7 + optional Ctrl.
    let no_mod = Modifiers::default();
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    for (key, mods) in [
        (AppKey::Character('f'), no_mod),
        (AppKey::Character('r'), no_mod),
        (AppKey::Character('5'), no_mod),
        (AppKey::Character('1'), no_mod),
        (AppKey::Character('1'), ctrl),
        (AppKey::Character('3'), no_mod),
        (AppKey::Character('3'), ctrl),
        (AppKey::Character('7'), no_mod),
        (AppKey::Character('7'), ctrl),
    ] {
        let (_, consumed) = rt.key_with_repeat_consumed(key, true, mods, false);
        assert!(consumed, "3D shortcut {key:?} ({mods:?}) must be consumed");
    }
    let r_keys = rt.frame(0.0);
    assert_eq!(
        r_keys.viewport_3d_events,
        vec![
            (vp_id, Viewport3DEvent::FocusBounds),
            (vp_id, Viewport3DEvent::ResetCamera),
            (vp_id, Viewport3DEvent::ToggleProjection),
            (vp_id, Viewport3DEvent::SnapPreset(ViewPreset::Front)),
            (vp_id, Viewport3DEvent::SnapPreset(ViewPreset::Back)),
            (vp_id, Viewport3DEvent::SnapPreset(ViewPreset::Right)),
            (vp_id, Viewport3DEvent::SnapPreset(ViewPreset::Left)),
            (vp_id, Viewport3DEvent::SnapPreset(ViewPreset::Top)),
            (vp_id, Viewport3DEvent::SnapPreset(ViewPreset::Bottom)),
        ]
    );

    // 4. Per-viewport navigation config switches preset to Blender (Middle = Orbit, Ctrl+Middle = Zoom).
    rt.set_viewport_3d_navigation_config(
        vp_id,
        Viewport3DNavigationConfig::default().with_preset(Viewport3DNavigationPreset::Blender),
    );
    let _ = rt.pointer_down(Vec2::new(80.0, 80.0), PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(100.0, 90.0));
    let _ = rt.pointer_up(Vec2::new(100.0, 90.0), PointerButton::Left);
    let r_blender_left = rt.frame(0.0);
    assert!(
        r_blender_left.viewport_3d_events.is_empty(),
        "left drag must not orbit under Blender preset"
    );

    let _ = rt.key(AppKey::Character(' '), false, ctrl);
    let _ = rt.pointer_down(Vec2::new(80.0, 80.0), PointerButton::Middle);
    let _ = rt.pointer_move(Vec2::new(80.0, 70.0));
    let _ = rt.pointer_up(Vec2::new(80.0, 70.0), PointerButton::Middle);
    let r_blender_zoom = rt.frame(0.0);
    assert_eq!(
        r_blender_zoom.viewport_3d_events,
        vec![
            (
                vp_id,
                Viewport3DEvent::DragStart {
                    mode: Viewport3DDragMode::Zoom,
                },
            ),
            (
                vp_id,
                Viewport3DEvent::Gesture(Viewport3DGesture::ZoomDelta { delta: -10.0 }),
            ),
            (vp_id, Viewport3DEvent::DragEnd),
        ]
    );
}

#[test]
fn multi_window_coordinator_closes_viewport_3d_event_loop_into_reduce() {
    use unbound_app::{MeshViewportOp, MultiWindowCoordinator, ProjectionMode, Viewport3DState};
    use unbound_platform::{WindowConfig, WindowId};

    struct ManagedViewportApp {
        vp_id: ViewportId,
    }

    struct ManagedViewportAppState {
        viewport: Viewport3DState,
        received_count: usize,
    }

    impl Application for ManagedViewportApp {
        type State = ManagedViewportAppState;

        fn init(&mut self, ctx: &mut AppContext) -> Self::State {
            let viewport =
                Viewport3DState::new(self.vp_id).with_bounds([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]);
            viewport.sync_to_context(ctx);
            ManagedViewportAppState {
                viewport,
                received_count: 0,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if matches!(event, AppEvent::Viewport3D { id, .. } if id == self.vp_id) {
                state.received_count += 1;
            }
            if state.viewport.managed_update(&event, ctx) {
                EventOutcome::new(DirtyFlags::PAINT)
            } else {
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.viewport_3d(
                VP_KEY_1,
                Viewport3DDesc::new(self.vp_id)
                    .with_size(Vec2::new(400.0, 300.0))
                    .with_interactive(true),
            );
        }
    }

    let vp_id = ViewportId::new(55);
    let cfg = WindowConfig::default().with_title("Viewport3DLoop");
    let mut coord =
        MultiWindowCoordinator::new(cfg.clone(), move |_: WindowId, _: &WindowConfig| {
            ManagedViewportApp { vp_id }
        });
    coord.register_headless_window(WindowId(1), cfg);
    let _ = coord.step_headless_frame(WindowId(1), 0.0);

    let initial_yaw = coord
        .registry()
        .get(WindowId(1))
        .expect("window 1")
        .runtime
        .state()
        .viewport
        .camera
        .orbit_yaw;

    // Drive a drag and '5' shortcut on the runtime, then step coordinator frame.
    {
        let rt = &mut coord
            .registry_mut()
            .get_mut(WindowId(1))
            .expect("window 1")
            .runtime;
        let _ = rt.pointer_down(Vec2::new(100.0, 100.0), PointerButton::Left);
        let _ = rt.pointer_move(Vec2::new(140.0, 100.0));
        let _ = rt.pointer_up(Vec2::new(140.0, 100.0), PointerButton::Left);
        let _ = rt.key(AppKey::Character('5'), true, Modifiers::default());
    }

    let (_, report) = coord
        .step_headless_frame(WindowId(1), 1.0 / 60.0)
        .expect("step frame");
    assert_eq!(report.viewport_3d_events.len(), 4);

    let win = coord.registry_mut().get_mut(WindowId(1)).expect("window 1");
    assert_eq!(win.runtime.state().received_count, 4);
    assert_ne!(win.runtime.state().viewport.camera.orbit_yaw, initial_yaw);
    assert_eq!(
        win.runtime.state().viewport.camera.projection,
        ProjectionMode::Orthographic
    );

    // Managed update must have enqueued camera updates to GPU ops.
    let ops = win.runtime.drain_mesh_viewport_ops();
    assert!(
        ops.iter()
            .any(|op| matches!(op, MeshViewportOp::UpdateCamera { id, .. } if *id == vp_id)),
        "managed_update must enqueue UpdateCamera ops"
    );
}

#[test]
fn viewport_3d_state_dynamic_render_scale_inertia_and_reduced_motion() {
    use unbound_app::{
        MeshShadingMode, MeshSurfaceTexture, MeshSurfaceTextureSlot, MeshViewportOp, ViewPreset,
        Viewport3DDragMode, Viewport3DEvent, Viewport3DState, ViewportUpAxis,
    };

    let vp_id = ViewportId::new(77);
    let mut state = Viewport3DState::new(vp_id).with_bounds([-2.0, 0.0, -2.0], [2.0, 4.0, 2.0]);

    // 1. Dynamic render scale drops to 0.5 during drag, cancels turntable, and restores 1.0 on DragEnd.
    assert!(state.apply_event(&Viewport3DEvent::SetTurntable(true)));
    assert!(state.turntable_enabled);
    assert!((state.active_render_scale - 1.0).abs() < 1e-6);

    assert!(state.apply_event(&Viewport3DEvent::DragStart {
        mode: Viewport3DDragMode::Orbit,
    }));
    assert!(state.is_interacting);
    assert!(!state.turntable_enabled);
    assert!((state.active_render_scale - 0.5).abs() < 1e-6);

    let yaw_before_drag = state.camera.orbit_yaw;
    assert!(
        state.apply_event(&Viewport3DEvent::Gesture(Viewport3DGesture::OrbitDelta {
            dx: 25.0,
            dy: 0.0,
        }))
    );
    assert_ne!(state.camera.orbit_yaw, yaw_before_drag);

    assert!(state.apply_event(&Viewport3DEvent::DragEnd));
    assert!(!state.is_interacting);
    assert!((state.active_render_scale - 1.0).abs() < 1e-6);

    // 2. Orbit inertia continues decaying when reduced_motion == false.
    let yaw_after_release = state.camera.orbit_yaw;
    assert!(state.tick(1.0 / 60.0, false));
    assert_ne!(state.camera.orbit_yaw, yaw_after_release);

    // 3. Controlled mode: up-axis and shading mode sync cleanly.
    assert!(state.apply_event(&Viewport3DEvent::SetUpAxis(ViewportUpAxis::ZUp)));
    assert_eq!(state.camera.up_axis, ViewportUpAxis::ZUp);
    assert_eq!(state.params.up_axis, ViewportUpAxis::ZUp);
    assert!(state.apply_event(&Viewport3DEvent::SetShadingMode(
        MeshShadingMode::SolidWithWireframe
    )));
    assert_eq!(
        state.params.shading_mode,
        MeshShadingMode::SolidWithWireframe
    );

    // 4. Reduced motion disables inertia and snaps preset transitions instantaneously.
    state.set_reduced_motion(true);
    assert!(
        state.apply_event(&Viewport3DEvent::Gesture(Viewport3DGesture::OrbitDelta {
            dx: 20.0,
            dy: 0.0,
        }))
    );
    let yaw_rm = state.camera.orbit_yaw;
    assert!(!state.tick(1.0 / 60.0, true));
    assert!((state.camera.orbit_yaw - yaw_rm).abs() < 1e-6);

    assert!(state.apply_event(&Viewport3DEvent::SnapPreset(ViewPreset::Top)));
    assert!(state.transition.is_none());
    let (expected_yaw, expected_pitch) = ViewPreset::Top.yaw_pitch_for_axis(state.camera.up_axis);
    assert!((state.camera.orbit_yaw - expected_yaw).abs() < 1e-4);
    assert!((state.camera.orbit_pitch - expected_pitch).abs() < 1e-4);

    // 5. MeshSurfaceTexture resolves ExternalTextureHandle -> MeshSurfaceTextureSlot on runtime sync.
    let app = SingleViewportApp {
        viewport_id: vp_id,
        size: Vec2::new(320.0, 200.0),
        render_scale: 1.0,
        fallback_external: None,
        interactive: true,
        view_calls: Arc::new(AtomicUsize::new(0)),
    };
    let mut rt = AppRuntime::new(app, Vec2::new(800.0, 600.0));
    let tex_handle = rt
        .asset_hub_mut()
        .upload_external_rgba8(2, 2, true, vec![255u8; 16]);
    rt.asset_hub_mut()
        .commit_external_texture_slot(tex_handle, Ok(58));
    state.set_surface_texture(MeshSurfaceTexture::Albedo(tex_handle));
    state.sync_to_context(rt.context_mut());
    let ops = rt.drain_mesh_viewport_ops();
    let has_albedo_slot = ops.iter().any(|op| {
        matches!(
            op,
            MeshViewportOp::UpdateParams { id, params }
                if *id == vp_id && params.surface_texture == MeshSurfaceTextureSlot::Albedo(58)
        )
    });
    assert!(
        has_albedo_slot,
        "MeshSurfaceTexture::Albedo must resolve to Bindless slot 58: {ops:?}"
    );
}

#[test]
fn unified_viewport_3d_with_overlay_blocks_orbit_on_gizmo_and_custom_overlay() {
    use unbound_theme::Token;
    use unbound_widgets::{
        GizmoAxis, GizmoCorner, OrientationGizmo3DDesc, Viewport3DDragMode, Viewport3DEvent,
        Viewport3DHudAnchor, Viewport3DHudConfig, ViewportCamera3D, project_gizmo_axes,
    };

    const OVERLAY_BTN_KEY: u64 = 7101;
    const OVERLAY_PANEL_KEY: u64 = 7102;

    struct UnifiedOverlayApp {
        vp_id: ViewportId,
    }

    struct UnifiedOverlayState {
        camera: ViewportCamera3D,
        fallback_external: Option<ExternalTextureHandle>,
        overlay_btn_clicks: u32,
    }

    impl Application for UnifiedOverlayApp {
        type State = UnifiedOverlayState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let camera = ViewportCamera3D {
                orbit_yaw: 0.65,
                orbit_pitch: 0.35,
                ..ViewportCamera3D::default()
            };
            UnifiedOverlayState {
                camera,
                fallback_external: None,
                overlay_btn_clicks: 0,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                if node == OVERLAY_BTN_KEY {
                    state.overlay_btn_clicks += 1;
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
            let gizmo = OrientationGizmo3DDesc::new(state.camera)
                .with_corner(GizmoCorner::TopRight)
                .with_size(84.0)
                .with_margin(12.0);
            let hud = Viewport3DHudConfig::default()
                .with_toolbar(true, Viewport3DHudAnchor::TopLeft)
                .with_stats(true, Viewport3DHudAnchor::BottomLeft);
            let mut desc = Viewport3DDesc::new(self.vp_id)
                .with_size(Vec2::new(640.0, 480.0))
                .with_gizmo_desc(gizmo)
                .with_hud(hud)
                .with_alt("Unified 3D Viewport");
            if let Some(handle) = state.fallback_external {
                desc = desc.with_fallback_external_texture(Some(handle.0));
            }
            view.viewport_3d_with_overlay(
                VP_KEY_1,
                RawNodeDesc::container().size(640.0, 480.0),
                desc,
                |overlay| {
                    overlay.button(
                        OVERLAY_BTN_KEY,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 36.0), "Overlay Action"),
                    );
                    overlay.container(
                        OVERLAY_PANEL_KEY,
                        RawNodeDesc::container()
                            .size(160.0, 60.0)
                            .fill(Token::SURFACE_RAISED.raw()),
                        |_panel| {},
                    );
                },
            );
        }
    }

    let vp_id = ViewportId::new(81);
    let mut rt = AppRuntime::new(UnifiedOverlayApp { vp_id }, Vec2::new(800.0, 600.0));

    // Verify no-GPU fallback external texture slot preservation inside unified container.
    let fallback_h = rt
        .asset_hub_mut()
        .upload_external_rgba8(2, 2, true, vec![255u8; 16]);
    rt.asset_hub_mut()
        .commit_external_texture_slot(fallback_h, Ok(53));
    rt.state_mut().fallback_external = Some(fallback_h);
    rt.invalidate();

    let r1 = rt.frame(0.0);
    assert_eq!(r1.active_viewports_3d, 1);
    assert_eq!(
        r1.viewports_3d[0].fallback_external_texture,
        Some(fallback_h)
    );
    let img_prim = rt
        .scene()
        .primitives
        .iter()
        .find(|p| prim_type_of(p) == PrimType::Image)
        .expect("fallback external texture primitive");
    assert_eq!(img_prim.border_token_or_tex, 53);

    // 1. Clicking and dragging on the custom overlay button triggers Click with zero 3D orbit leak.
    let btn_rect = rt
        .widget_rect(OVERLAY_BTN_KEY)
        .expect("overlay button rect");
    let btn_center = btn_rect.center();
    let _ = rt.pointer_down(btn_center, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(btn_center.x + 2.0, btn_center.y + 1.0));
    let _ = rt.pointer_up(
        Vec2::new(btn_center.x + 2.0, btn_center.y + 1.0),
        PointerButton::Left,
    );
    let r_btn = rt.frame(0.0);
    assert_eq!(rt.state().overlay_btn_clicks, 1);
    assert!(
        r_btn.viewport_gesture_events.is_empty() && r_btn.viewport_3d_events.is_empty(),
        "custom overlay button must block 3D viewport gestures: {:?}",
        r_btn.viewport_3d_events
    );

    // 2. Dragging on the custom filled overlay panel container blocks 3D orbit/pan gestures.
    let panel_rect = rt
        .widget_rect(OVERLAY_PANEL_KEY)
        .expect("overlay panel rect");
    let panel_center = panel_rect.center();
    let _ = rt.pointer_down(panel_center, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(panel_center.x + 15.0, panel_center.y + 10.0));
    let _ = rt.pointer_up(
        Vec2::new(panel_center.x + 15.0, panel_center.y + 10.0),
        PointerButton::Left,
    );
    let r_panel = rt.frame(0.0);
    assert!(
        r_panel.viewport_gesture_events.is_empty() && r_panel.viewport_3d_events.is_empty(),
        "custom overlay panel must block 3D viewport gestures: {:?}",
        r_panel.viewport_3d_events
    );

    // 3. Hovering and dragging on a built-in gizmo axis tracks hover and blocks 3D orbit drag.
    let vp_rect = r1.viewports_3d[0].logical_rect;
    let cam = rt.state().camera;
    let gizmo_rect = OrientationGizmo3DDesc::new(cam)
        .with_corner(GizmoCorner::TopRight)
        .with_size(84.0)
        .with_margin(12.0)
        .gizmo_rect(vp_rect);
    let projected = project_gizmo_axes(gizmo_rect, &cam);
    let pos_x = projected
        .iter()
        .find(|p| p.axis == GizmoAxis::PosX)
        .expect("PosX projected");

    let _ = rt.pointer_move(pos_x.screen_pos);
    assert_eq!(
        rt.viewport_3d_gizmo_hovered_axis(VP_KEY_1),
        Some(GizmoAxis::PosX)
    );
    let _ = rt.frame(0.0);

    let _ = rt.pointer_down(pos_x.screen_pos, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(
        pos_x.screen_pos.x + 25.0,
        pos_x.screen_pos.y + 15.0,
    ));
    let _ = rt.pointer_up(
        Vec2::new(pos_x.screen_pos.x + 25.0, pos_x.screen_pos.y + 15.0),
        PointerButton::Left,
    );
    let r_gizmo_drag = rt.frame(0.0);
    assert!(
        r_gizmo_drag.viewport_gesture_events.is_empty(),
        "dragging from a gizmo axis must not leak orbit/pan gestures"
    );

    // 4. Dragging on empty 3D viewport area still emits OrbitDelta as expected.
    let empty_pos = Vec2::new(320.0, 300.0);
    let _ = rt.pointer_down(empty_pos, PointerButton::Left);
    let _ = rt.pointer_move(Vec2::new(empty_pos.x + 24.0, empty_pos.y + 12.0));
    let _ = rt.pointer_up(
        Vec2::new(empty_pos.x + 24.0, empty_pos.y + 12.0),
        PointerButton::Left,
    );
    let r_orbit = rt.frame(0.0);
    assert_eq!(
        r_orbit.viewport_3d_events,
        vec![
            (
                vp_id,
                Viewport3DEvent::DragStart {
                    mode: Viewport3DDragMode::Orbit,
                },
            ),
            (
                vp_id,
                Viewport3DEvent::Gesture(Viewport3DGesture::OrbitDelta { dx: 24.0, dy: 12.0 }),
            ),
            (vp_id, Viewport3DEvent::DragEnd),
        ]
    );
}

#[test]
fn unified_viewport_3d_gizmo_six_axis_clicks_drive_state_under_y_up_and_z_up() {
    use unbound_app::{MultiWindowCoordinator, Viewport3DState};
    use unbound_gpu::ViewportUpAxis;
    use unbound_platform::{WindowConfig, WindowId};
    use unbound_widgets::{
        GizmoAxis, GizmoCorner, OrientationGizmo3DDesc, ViewPreset, Viewport3DEvent,
        project_gizmo_axes,
    };

    struct GizmoLoopApp {
        vp_id: ViewportId,
    }

    struct GizmoLoopState {
        viewport: Viewport3DState,
        snapped_presets: Vec<ViewPreset>,
    }

    impl Application for GizmoLoopApp {
        type State = GizmoLoopState;

        fn init(&mut self, ctx: &mut AppContext) -> Self::State {
            ctx.set_reduced_motion(true);
            let mut viewport = Viewport3DState::new(self.vp_id);
            viewport.camera.orbit_yaw = 0.62;
            viewport.camera.orbit_pitch = 0.38;
            GizmoLoopState {
                viewport,
                snapped_presets: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Viewport3D {
                id,
                event: Viewport3DEvent::SnapPreset(preset),
            } = &event
            {
                if *id == self.vp_id {
                    state.snapped_presets.push(*preset);
                }
            }
            if state.viewport.managed_update(&event, ctx) {
                EventOutcome::new(DirtyFlags::PAINT)
            } else {
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
            let gizmo = OrientationGizmo3DDesc::new(state.viewport.camera)
                .with_corner(GizmoCorner::TopRight)
                .with_size(96.0)
                .with_margin(12.0);
            view.viewport_3d_with_overlay(
                VP_KEY_1,
                RawNodeDesc::container().size(640.0, 480.0),
                Viewport3DDesc::new(self.vp_id)
                    .with_size(Vec2::new(640.0, 480.0))
                    .with_gizmo_desc(gizmo),
                |_overlay| {},
            );
        }
    }

    let vp_id = ViewportId::new(82);
    let cfg = WindowConfig::default().with_title("GizmoSixAxisLoop");
    let mut coord =
        MultiWindowCoordinator::new(cfg.clone(), move |_: WindowId, _: &WindowConfig| {
            GizmoLoopApp { vp_id }
        });
    coord.register_headless_window(WindowId(1), cfg);

    for up_axis in [ViewportUpAxis::YUp, ViewportUpAxis::ZUp] {
        for axis in GizmoAxis::ALL {
            // Position camera at an oblique angle so all 6 gizmo axes are non-overlapping on screen.
            {
                let win = coord.registry_mut().get_mut(WindowId(1)).expect("window 1");
                win.runtime.state_mut().viewport.camera.set_up_axis(up_axis);
                win.runtime.state_mut().viewport.camera.orbit_yaw = 0.62;
                win.runtime.state_mut().viewport.camera.orbit_pitch = 0.38;
                win.runtime.state_mut().snapped_presets.clear();
                win.runtime.invalidate();
            }
            let (_, r_setup) = coord
                .step_headless_frame(WindowId(1), 1.0 / 60.0)
                .expect("setup frame");
            let vp_rect = r_setup.viewports_3d[0].logical_rect;
            let cam = coord
                .registry()
                .get(WindowId(1))
                .expect("window 1")
                .runtime
                .state()
                .viewport
                .camera;
            let gizmo_rect = OrientationGizmo3DDesc::new(cam)
                .with_corner(GizmoCorner::TopRight)
                .with_size(96.0)
                .with_margin(12.0)
                .gizmo_rect(vp_rect);
            let projected = project_gizmo_axes(gizmo_rect, &cam);
            let target_axis = projected
                .iter()
                .find(|p| p.axis == axis)
                .expect("axis projected");

            // Click the gizmo axis tip.
            {
                let rt = &mut coord
                    .registry_mut()
                    .get_mut(WindowId(1))
                    .expect("window 1")
                    .runtime;
                let _ = rt.pointer_down(target_axis.screen_pos, PointerButton::Left);
                let _ = rt.pointer_up(target_axis.screen_pos, PointerButton::Left);
            }
            let (_, r_click) = coord
                .step_headless_frame(WindowId(1), 1.0 / 60.0)
                .expect("click frame");
            let expected_preset = axis.view_preset_for_axis(up_axis);
            assert!(
                r_click.viewport_gesture_events.is_empty(),
                "clicking gizmo axis {axis:?} under {up_axis:?} must not emit orbit gestures"
            );
            assert_eq!(
                r_click.viewport_3d_events,
                vec![(vp_id, Viewport3DEvent::SnapPreset(expected_preset))],
                "clicking gizmo axis {axis:?} under {up_axis:?} must emit SnapPreset({expected_preset:?})"
            );

            let state = coord
                .registry()
                .get(WindowId(1))
                .expect("window 1")
                .runtime
                .state();
            assert_eq!(state.snapped_presets, vec![expected_preset]);
            let (expected_yaw, expected_pitch) = expected_preset.yaw_pitch_for_axis(up_axis);
            assert!(
                (state.viewport.camera.orbit_yaw - expected_yaw).abs() < 1e-3,
                "yaw mismatch for {axis:?} under {up_axis:?}"
            );
            assert!(
                (state.viewport.camera.orbit_pitch - expected_pitch).abs() < 1e-3,
                "pitch mismatch for {axis:?} under {up_axis:?}"
            );
        }
    }
}

#[test]
fn unified_viewport_3d_builtin_hud_toolbar_stats_and_scale_bar_e2e() {
    use unbound_app::{MultiWindowCoordinator, Viewport3DState};
    use unbound_gpu::{MeshShadingMode, ProjectionMode};
    use unbound_platform::{WindowConfig, WindowId};
    use unbound_widgets::{
        Viewport3DHudAnchor, Viewport3DScaleBarDesc, Viewport3DStatsData,
        Viewport3DStatsOverlayDesc, Viewport3DToolbarAction, Viewport3DToolbarDesc,
    };

    struct HudE2eApp {
        vp_id: ViewportId,
    }

    struct HudE2eState {
        viewport: Viewport3DState,
        width: f32,
    }

    impl Application for HudE2eApp {
        type State = HudE2eState;

        fn init(&mut self, ctx: &mut AppContext) -> Self::State {
            ctx.set_reduced_motion(true);
            HudE2eState {
                viewport: Viewport3DState::new(self.vp_id),
                width: 640.0,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if state.viewport.managed_update(&event, ctx) {
                EventOutcome::new(DirtyFlags::PAINT)
            } else {
                EventOutcome::new(DirtyFlags::NONE)
            }
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
            let toolbar = Viewport3DToolbarDesc::new()
                .with_shading_mode(state.viewport.params.shading_mode)
                .with_projection(state.viewport.camera.projection)
                .with_show_grid(state.viewport.params.show_grid)
                .with_show_aabb(state.viewport.params.show_aabb)
                .with_turntable_enabled(state.viewport.turntable_enabled)
                .with_anchor(Viewport3DHudAnchor::TopLeft);
            let stats = Viewport3DStatsOverlayDesc::new(
                Viewport3DStatsData::new()
                    .with_counts(1024, 512)
                    .with_bounds_size([2.0, 2.0, 2.0])
                    .with_render_scale(state.viewport.active_render_scale)
                    .with_projection(state.viewport.camera.projection),
            )
            .with_anchor(Viewport3DHudAnchor::BottomLeft);
            let scale_bar = Viewport3DScaleBarDesc::new(state.viewport.camera)
                .with_anchor(Viewport3DHudAnchor::BottomRight);

            view.viewport_3d_with_layout(
                VP_KEY_1,
                RawNodeDesc::container().size(state.width, 480.0),
                Viewport3DDesc::new(self.vp_id)
                    .with_size(Vec2::new(state.width, 480.0))
                    .with_toolbar(toolbar)
                    .with_stats_overlay(stats)
                    .with_scale_bar(scale_bar),
            );
        }
    }

    let vp_id = ViewportId::new(91);
    let cfg = WindowConfig::default().with_title("HudE2e");
    let mut coord =
        MultiWindowCoordinator::new(cfg.clone(), move |_: WindowId, _: &WindowConfig| {
            HudE2eApp { vp_id }
        });
    coord.register_headless_window(WindowId(1), cfg);
    let (_, r0) = coord
        .step_headless_frame(WindowId(1), 0.0)
        .expect("initial frame");
    let vp_rect = r0.viewports_3d[0].logical_rect;

    // 1. Click every toolbar button and verify Viewport3DState updates with zero orbit leak.
    let toolbar_desc = Viewport3DToolbarDesc::new().with_anchor(Viewport3DHudAnchor::TopLeft);
    let btn_rects = toolbar_desc.button_rects(vp_rect);
    for (idx, action) in Viewport3DToolbarAction::ALL.iter().enumerate() {
        let pos = btn_rects[idx].center();
        {
            let rt = &mut coord
                .registry_mut()
                .get_mut(WindowId(1))
                .expect("window 1")
                .runtime;
            let _ = rt.pointer_down(pos, PointerButton::Left);
            let _ = rt.pointer_up(pos, PointerButton::Left);
        }
        let (_, r) = coord
            .step_headless_frame(WindowId(1), 0.0)
            .expect("toolbar click frame");
        assert!(
            r.viewport_gesture_events.is_empty(),
            "clicking toolbar action {action:?} must not emit orbit gestures"
        );
        let st = &coord
            .registry()
            .get(WindowId(1))
            .expect("window 1")
            .runtime
            .state()
            .viewport;
        match action {
            Viewport3DToolbarAction::CycleShading => {
                assert_eq!(st.params.shading_mode, MeshShadingMode::SolidWithWireframe);
            }
            Viewport3DToolbarAction::ToggleProjection => {
                assert_eq!(st.camera.projection, ProjectionMode::Orthographic);
            }
            Viewport3DToolbarAction::ToggleGrid => {
                assert!(!st.params.show_grid);
            }
            Viewport3DToolbarAction::ToggleAabb => {
                assert!(st.params.show_aabb);
            }
            Viewport3DToolbarAction::ToggleTurntable => {
                assert!(st.turntable_enabled);
            }
            Viewport3DToolbarAction::ResetCamera => {
                assert_eq!(st.camera.projection, ProjectionMode::Perspective);
            }
            Viewport3DToolbarAction::FocusBounds => {}
        }
    }

    let st = &coord
        .registry()
        .get(WindowId(1))
        .expect("window 1")
        .runtime
        .state()
        .viewport;
    assert_eq!(st.params.shading_mode, MeshShadingMode::SolidWithWireframe);
    assert!(!st.params.show_grid);
    assert!(st.params.show_aabb);
    assert!(st.turntable_enabled);

    // 2. Click and drag on ScaleBar must not leak orbit/pan gestures.
    let sb_desc =
        Viewport3DScaleBarDesc::new(st.camera).with_anchor(Viewport3DHudAnchor::BottomRight);
    let sb_pos = sb_desc.scale_bar_rect(vp_rect).center();
    {
        let rt = &mut coord
            .registry_mut()
            .get_mut(WindowId(1))
            .expect("window 1")
            .runtime;
        let _ = rt.pointer_down(sb_pos, PointerButton::Left);
        let _ = rt.pointer_move(Vec2::new(sb_pos.x + 10.0, sb_pos.y + 4.0));
        let _ = rt.pointer_up(
            Vec2::new(sb_pos.x + 10.0, sb_pos.y + 4.0),
            PointerButton::Left,
        );
    }
    let (_, r_sb) = coord
        .step_headless_frame(WindowId(1), 0.0)
        .expect("scale bar click frame");
    assert!(
        r_sb.viewport_gesture_events.is_empty() && r_sb.viewport_3d_events.is_empty(),
        "scale bar must block 3D viewport gestures"
    );

    // 3. Narrow viewport auto-collapses stats overlay; clicking badge toggles it open without orbit leak.
    {
        let rt = &mut coord
            .registry_mut()
            .get_mut(WindowId(1))
            .expect("window 1")
            .runtime;
        rt.state_mut().width = 360.0;
        rt.invalidate();
    }
    let (_, r_narrow) = coord
        .step_headless_frame(WindowId(1), 0.0)
        .expect("narrow frame");
    let narrow_rect = r_narrow.viewports_3d[0].logical_rect;
    let stats_desc = Viewport3DStatsOverlayDesc::new(Viewport3DStatsData::default())
        .with_anchor(Viewport3DHudAnchor::BottomLeft);
    assert!(!stats_desc.is_expanded(narrow_rect));
    let badge_center = stats_desc.toggle_rect(narrow_rect).center();

    {
        let rt = &mut coord
            .registry_mut()
            .get_mut(WindowId(1))
            .expect("window 1")
            .runtime;
        let _ = rt.pointer_down(badge_center, PointerButton::Left);
        let _ = rt.pointer_up(badge_center, PointerButton::Left);
    }
    let (_, r_stats) = coord
        .step_headless_frame(WindowId(1), 0.0)
        .expect("stats toggle frame");
    assert!(
        r_stats.viewport_gesture_events.is_empty(),
        "stats badge click must not emit orbit gestures"
    );
}

/// 用于验证 `ViewBuilder::viewport_3d_with_layout` 显式布局尺寸约束与固有尺寸回退契约的测试应用。
struct ViewportLayoutConstraintApp {
    parent_size: Vec2,
    node_desc: RawNodeDesc,
}

impl Application for ViewportLayoutConstraintApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        let parent_desc = RawNodeDesc::container().size(self.parent_size.x, self.parent_size.y);
        let node_desc = self.node_desc;
        view.container(9100, parent_desc, |parent| {
            parent.viewport_3d_with_layout(
                VP_KEY_1,
                node_desc,
                Viewport3DDesc::new(ViewportId::new(11)),
            );
        });
    }
}

fn layout_viewport_with_desc(
    parent_size: Vec2,
    node_desc: RawNodeDesc,
) -> (Rect, Option<(u32, u32)>) {
    let app = ViewportLayoutConstraintApp {
        parent_size,
        node_desc,
    };
    let mut rt = AppRuntime::new(app, Vec2::new(1280.0, 960.0));
    let report = rt.frame(0.0);
    assert_eq!(report.active_viewports_3d, 1);
    assert_eq!(report.viewports_3d.len(), 1);
    let node_id = rt
        .world()
        .find_key(VP_KEY_1)
        .expect("viewport node must exist in world");
    let rect = rt
        .world()
        .get(node_id)
        .expect("viewport node data must exist")
        .rect;
    (rect, report.viewports_3d[0].physical_size)
}

/// 8. Issue #1195 回归：`viewport_3d_with_layout` 在固定尺寸父容器（`800×600`）中声明 `width: 100%, height: 100%`（常规布局与绝对定位 `inset(0)`）时，布局结果等于父容器尺寸而不被固有尺寸 `320×200` 覆写。
#[test]
fn viewport_3d_with_layout_percent_full_fills_fixed_parent() {
    let parent_size = Vec2::new(800.0, 600.0);

    // 常规流式百分比铺满父容器。
    let (rect_flow, phys_flow) = layout_viewport_with_desc(
        parent_size,
        RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0)),
    );
    assert!(
        (rect_flow.width() - 800.0).abs() < 1e-3 && (rect_flow.height() - 600.0).abs() < 1e-3,
        "expected flow 100%x100% viewport rect 800x600, got {}x{}",
        rect_flow.width(),
        rect_flow.height()
    );
    assert_eq!(phys_flow, Some((800, 600)));

    // 绝对定位 `inset(0)` + `100% × 100%` 铺满父容器。
    let (rect_abs, phys_abs) = layout_viewport_with_desc(
        parent_size,
        RawNodeDesc::container()
            .absolute()
            .inset(Edges::all(0.0))
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0)),
    );
    assert!(
        rect_abs.origin.x.abs() < 1e-3 && rect_abs.origin.y.abs() < 1e-3,
        "expected absolute inset(0) origin (0, 0), got ({}, {})",
        rect_abs.origin.x,
        rect_abs.origin.y
    );
    assert!(
        (rect_abs.width() - 800.0).abs() < 1e-3 && (rect_abs.height() - 600.0).abs() < 1e-3,
        "expected absolute 100%x100% viewport rect 800x600, got {}x{}",
        rect_abs.width(),
        rect_abs.height()
    );
    assert_eq!(phys_abs, Some((800, 600)));
}

/// 9. Issue #1195 回归：单轴显式约束 + 另一轴 `Auto` 时，显式轴生效、仅 `Auto` 轴回退固有尺寸。
#[test]
fn viewport_3d_with_layout_single_axis_explicit_preserves_auto_fallback() {
    let parent_size = Vec2::new(800.0, 600.0);

    // `width: 100%, height: Auto` -> `800×200`。
    let (rect_w_only, phys_w_only) = layout_viewport_with_desc(
        parent_size,
        RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::AUTO),
    );
    assert!(
        (rect_w_only.width() - 800.0).abs() < 1e-3 && (rect_w_only.height() - 200.0).abs() < 1e-3,
        "expected width=100% height=Auto -> 800x200, got {}x{}",
        rect_w_only.width(),
        rect_w_only.height()
    );
    assert_eq!(phys_w_only, Some((800, 200)));

    // `width: Auto, height: 100%` -> `320×600`。
    let (rect_h_only, phys_h_only) = layout_viewport_with_desc(
        parent_size,
        RawNodeDesc::container()
            .width(Dim::AUTO)
            .height(Dim::percent(100.0)),
    );
    assert!(
        (rect_h_only.width() - 320.0).abs() < 1e-3 && (rect_h_only.height() - 600.0).abs() < 1e-3,
        "expected width=Auto height=100% -> 320x600, got {}x{}",
        rect_h_only.width(),
        rect_h_only.height()
    );
    assert_eq!(phys_h_only, Some((320, 600)));
}

/// 10. Issue #1195 回归：双轴均为 `Auto`（`RawNodeDesc::default()`）时仍回退至固有尺寸 `320×200`。
#[test]
fn viewport_3d_with_layout_both_auto_falls_back_to_intrinsic_size() {
    let (rect, phys) = layout_viewport_with_desc(Vec2::new(800.0, 600.0), RawNodeDesc::default());
    assert!(
        (rect.width() - 320.0).abs() < 1e-3 && (rect.height() - 200.0).abs() < 1e-3,
        "expected default Auto x Auto -> 320x200, got {}x{}",
        rect.width(),
        rect.height()
    );
    assert_eq!(phys, Some((320, 200)));
}

/// 11. Issue #1195 回归：显式像素尺寸（`640×480`）不被 `Viewport3DDesc::new` 固有尺寸 `320×200` 覆写。
#[test]
fn viewport_3d_with_layout_explicit_pixel_size_not_overwritten_by_intrinsic() {
    let (rect, phys) = layout_viewport_with_desc(
        Vec2::new(800.0, 600.0),
        RawNodeDesc::container()
            .width(Dim::px(640.0))
            .height(Dim::px(480.0)),
    );
    assert!(
        (rect.width() - 640.0).abs() < 1e-3 && (rect.height() - 480.0).abs() < 1e-3,
        "expected explicit 640x480 px viewport, got {}x{}",
        rect.width(),
        rect.height()
    );
    assert_eq!(phys, Some((640, 480)));
}
