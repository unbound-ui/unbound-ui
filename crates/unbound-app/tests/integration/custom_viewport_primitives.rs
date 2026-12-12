//! 通用 `CustomViewport` 容器、通用布局回调控件原语与输入仲裁集成测试（#1350）。
//!
//! 覆盖：
//! 1. `UiBuilder::custom_viewport_with_overlay` 覆盖层 Z 抬升点击拦截（无头 + Lavapipe L3）；
//! 2. `UiBuilder::custom_layout_widget` Taffy 布局回调、实时悬停状态与跨边界指针捕获；
//! 3. 嵌套在 `ScrollArea` 内的 `CustomViewport` 通过声明式标志与 `AppContext::stop_pointer_propagation()`
//!    可靠抑制中键自动滚动与父级滚轮冒泡（含未抑制对照组）。

use std::sync::{Arc, Mutex};

use unbound_abi::{Edges, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_gpu::{
    CustomViewportPass, ViewportDeviceContext, ViewportId, ViewportPassContext,
    ViewportRenderPassDesc,
};
use unbound_input::{CursorKind, HitRegion, PointerButton, Shape};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::primitive::surface;
use unbound_widgets::{
    ButtonDesc, CONTROL_LAYER, CustomViewportDesc, PointerPhase, ScrollPersistence, ScrollableArea,
    WidgetOutput,
};

const SCROLL_AREA_KEY: u64 = 0x1350_0001;
const VIEWPORT_KEY: u64 = 0x1350_0002;
const OVERLAY_BTN_KEY: u64 = 0x1350_0003;
const CUSTOM_WIDGET_KEY: u64 = 0x1350_0004;

// =============================================================================
// 1. 覆盖层 Z 抬升点击拦截 + 布局回调控件命中与跨边界指针捕获
// =============================================================================

#[derive(Default)]
struct OverlayAndLayoutState {
    overlay_clicks: usize,
    viewport_downs: usize,
    custom_widget_downs: usize,
    custom_widget_drag_starts: Vec<Vec2>,
    custom_widget_drags: Vec<Vec2>,
    custom_widget_drag_ends: usize,
    custom_widget_ups: usize,
    observed_rects: Arc<Mutex<Vec<Rect>>>,
    observed_phases: Arc<Mutex<Vec<PointerPhase>>>,
}

struct OverlayAndLayoutApp {
    viewport_id: ViewportId,
}

impl Application for OverlayAndLayoutApp {
    type State = OverlayAndLayoutState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        OverlayAndLayoutState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == OVERLAY_BTN_KEY => {
                state.overlay_clicks += 1;
                EventOutcome::stopping(DirtyFlags::PAINT)
            }
            AppEvent::PointerDown { target, .. } if target == Some(VIEWPORT_KEY) => {
                state.viewport_downs += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::PointerDown { target, .. } if target == Some(CUSTOM_WIDGET_KEY) => {
                state.custom_widget_downs += 1;
                EventOutcome::stopping(DirtyFlags::PAINT)
            }
            AppEvent::DragStart { node, pos, .. } if node == CUSTOM_WIDGET_KEY => {
                state.custom_widget_drag_starts.push(pos);
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Drag { node, pos, .. } if node == CUSTOM_WIDGET_KEY => {
                state.custom_widget_drags.push(pos);
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::DragEnd { node, .. } if node == CUSTOM_WIDGET_KEY => {
                state.custom_widget_drag_ends += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::PointerUp { target, .. } if target == Some(CUSTOM_WIDGET_KEY) => {
                state.custom_widget_ups += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let rects = Arc::clone(&state.observed_rects);
        let phases = Arc::clone(&state.observed_phases);
        let vp_desc = CustomViewportDesc::new(self.viewport_id)
            .with_size(Vec2::new(360.0, 220.0))
            .with_interactive(true)
            .with_cursor(CursorKind::Grab)
            .with_alt("Overlay Test Viewport");

        view.container(
            0x1350_0100,
            RawNodeDesc::container()
                .column()
                .gap(8.0)
                .padding(Edges::all(8.0)),
            |v| {
                v.custom_viewport_with_overlay(
                    VIEWPORT_KEY,
                    RawNodeDesc::container()
                        .row()
                        .gap(8.0)
                        .padding(Edges::all(12.0))
                        .size(360.0, 220.0),
                    vp_desc,
                    |ov| {
                        ov.button(
                            OVERLAY_BTN_KEY,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Overlay Action"),
                        );
                    },
                );

                v.custom_layout_widget(
                    CUSTOM_WIDGET_KEY,
                    RawNodeDesc::container().size(200.0, 48.0),
                    move |emit_ctx, _text_ctx| {
                        rects.lock().expect("lock rects").push(emit_ctx.rect);
                        phases
                            .lock()
                            .expect("lock phases")
                            .push(emit_ctx.state.phase);
                        let fill = match emit_ctx.state.phase {
                            PointerPhase::Hovered => Token::ACCENT,
                            PointerPhase::Pressed => Token::OUTLINE_STRONG,
                            PointerPhase::Idle => Token::SURFACE_RAISED,
                        };
                        let z = emit_ctx.z_base.saturating_add(10);
                        WidgetOutput {
                            primitives: vec![surface(emit_ctx.rect, 6.0, fill, z)],
                            hit: Some(
                                HitRegion::new(
                                    emit_ctx.key,
                                    CONTROL_LAYER,
                                    u32::from(z),
                                    emit_ctx.rect,
                                )
                                .with_shape(Shape::Rounded {
                                    radii: [6.0; 4],
                                    corner_n: 2.0,
                                })
                                .with_cursor(CursorKind::Pointer),
                            ),
                            focusable: true,
                            ..Default::default()
                        }
                    },
                );
            },
        );
    }
}

#[test]
fn custom_viewport_overlay_intercepts_clicks_and_layout_widget_captures_drag() {
    let mut rt = AppRuntime::new(
        OverlayAndLayoutApp {
            viewport_id: ViewportId::new(101),
        },
        Vec2::new(480.0, 360.0),
    );
    let report = rt.frame(0.016);
    assert_eq!(report.custom_viewports().len(), 1);
    assert_eq!(
        report.custom_viewports()[0].viewport_id,
        ViewportId::new(101)
    );

    // 点击覆盖层按钮：按钮位于 (8 + 12, 8 + 12) = (20, 20)，尺寸 120x32，中心约 (80, 36)。
    let btn_center = Vec2::new(80.0, 36.0);
    rt.pointer_move(btn_center);
    rt.pointer_down(btn_center, PointerButton::Left);
    rt.pointer_up(btn_center, PointerButton::Left);
    assert_eq!(
        rt.state().overlay_clicks,
        1,
        "overlay button inside custom_viewport_with_overlay must intercept click"
    );
    assert_eq!(
        rt.state().viewport_downs,
        0,
        "underlying custom viewport must not receive click intercepted by overlay button"
    );

    // 点击视口空白区域（按钮下方，例如 (220, 150)）：应命中底层 CustomViewport。
    let vp_blank = Vec2::new(220.0, 150.0);
    rt.pointer_down(vp_blank, PointerButton::Left);
    rt.pointer_up(vp_blank, PointerButton::Left);
    assert_eq!(
        rt.state().viewport_downs,
        1,
        "clicking uncovered viewport region must hit custom viewport"
    );

    // 验证通用布局回调控件收到 Taffy 求解出的真实矩形（位于视口下方：y = 8 + 220 + 8 = 236）。
    let last_rect = *rt
        .state()
        .observed_rects
        .lock()
        .expect("lock rects")
        .last()
        .expect("custom_layout_widget must have been called");
    assert!((last_rect.size.x - 200.0).abs() < 0.5);
    assert!((last_rect.size.y - 48.0).abs() < 0.5);
    assert!(last_rect.origin.y >= 230.0);

    // 悬停 + 按下 + 拖出边界 + 抬起，验证悬停状态与跨边界指针捕获。
    let widget_center = Vec2::new(
        last_rect.origin.x + last_rect.size.x * 0.5,
        last_rect.origin.y + last_rect.size.y * 0.5,
    );
    rt.pointer_move(widget_center);
    let _ = rt.frame(0.016);
    assert!(
        rt.state()
            .observed_phases
            .lock()
            .expect("lock phases")
            .contains(&PointerPhase::Hovered),
        "custom_layout_widget must observe PointerPhase::Hovered"
    );

    rt.pointer_down(widget_center, PointerButton::Left);
    let outside_pos_1 = Vec2::new(450.0, 340.0);
    let outside_pos_2 = Vec2::new(460.0, 350.0);
    rt.pointer_move(outside_pos_1);
    rt.pointer_move(outside_pos_2);
    rt.pointer_up(outside_pos_2, PointerButton::Left);

    assert_eq!(rt.state().custom_widget_downs, 1);
    assert_eq!(
        rt.state().custom_widget_drag_starts,
        vec![outside_pos_1],
        "pointer capture must deliver DragStart to custom_layout_widget outside its bounds"
    );
    assert_eq!(
        rt.state().custom_widget_drags,
        vec![outside_pos_2],
        "pointer capture must continue delivering Drag events outside widget bounds"
    );
    assert_eq!(rt.state().custom_widget_drag_ends, 1);
    assert_eq!(rt.state().custom_widget_ups, 1);
}

// =============================================================================
// 2. 嵌套于 ScrollArea 内的中键自动滚动与滚轮冒泡抑制（声明式 / 编程式 / 对照组）
// =============================================================================

#[derive(Clone, Copy)]
enum ArbitrationMode {
    /// 声明式标志：`suppress_middle_auto_scroll = true` + `consume_wheel = true`。
    Declarative,
    /// 编程式拦截：标志均为 `false`，但在 `PointerDown(Middle)` 与 `Wheel` 中调用 `ctx.stop_pointer_propagation()`。
    ProgrammaticStop,
    /// 对照组：标志均为 `false` 且不拦截，验证外层 `ScrollArea` 正常滚动。
    PassThrough,
}

#[derive(Default)]
struct ScrollArbitrationState {
    wheel_events: usize,
    middle_downs: usize,
}

struct ScrollArbitrationApp {
    mode: ArbitrationMode,
}

impl Application for ScrollArbitrationApp {
    type State = ScrollArbitrationState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ScrollArbitrationState::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::PointerDown {
                target,
                button: PointerButton::Middle,
                ..
            } if target == Some(VIEWPORT_KEY) => {
                state.middle_downs += 1;
                if matches!(self.mode, ArbitrationMode::ProgrammaticStop) {
                    ctx.stop_pointer_propagation();
                }
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Wheel {
                target: Some(VIEWPORT_KEY),
                ..
            } => {
                state.wheel_events += 1;
                if matches!(self.mode, ArbitrationMode::ProgrammaticStop) {
                    ctx.stop_pointer_propagation();
                }
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.register_scroll_area(ScrollableArea::vertical(
            SCROLL_AREA_KEY,
            Rect::new(0.0, 0.0, 400.0, 300.0),
            1200.0,
            ScrollPersistence::Ephemeral,
        ));
        let declarative = matches!(self.mode, ArbitrationMode::Declarative);
        let desc = CustomViewportDesc::new(ViewportId::new(202))
            .with_size(Vec2::new(320.0, 200.0))
            .with_interactive(true)
            .with_suppress_middle_auto_scroll(declarative)
            .with_consume_wheel(declarative)
            .with_alt("Scroll Nested Viewport");
        view.custom_viewport(VIEWPORT_KEY, desc);
    }
}

#[test]
fn custom_viewport_suppresses_middle_auto_scroll_and_parent_wheel_declaratively_and_programmatically()
 {
    let vp_center = Vec2::new(160.0, 100.0);

    // 路径 A：声明式标志
    let mut rt_decl = AppRuntime::new(
        ScrollArbitrationApp {
            mode: ArbitrationMode::Declarative,
        },
        Vec2::new(400.0, 300.0),
    );
    let _ = rt_decl.frame(0.016);
    rt_decl.pointer_down(vp_center, PointerButton::Middle);
    assert!(
        !rt_decl.is_auto_scrolling(),
        "declarative suppress_middle_auto_scroll must prevent ScrollArea middle auto-scroll"
    );
    rt_decl.pointer_up(vp_center, PointerButton::Middle);

    let (_, consumed_decl) = rt_decl.wheel_consumed(vp_center, Vec2::new(0.0, -3.0));
    assert!(consumed_decl);
    assert_eq!(rt_decl.state().wheel_events, 1);
    assert!(
        rt_decl.context().scroll_offset(SCROLL_AREA_KEY).y.abs() < 1e-3,
        "declarative consume_wheel must prevent parent ScrollArea from scrolling"
    );

    // 路径 B：编程式 AppContext::stop_pointer_propagation()
    let mut rt_prog = AppRuntime::new(
        ScrollArbitrationApp {
            mode: ArbitrationMode::ProgrammaticStop,
        },
        Vec2::new(400.0, 300.0),
    );
    let _ = rt_prog.frame(0.016);
    rt_prog.pointer_down(vp_center, PointerButton::Middle);
    assert_eq!(rt_prog.state().middle_downs, 1);
    assert!(
        !rt_prog.is_auto_scrolling(),
        "AppContext::stop_pointer_propagation() in PointerDown must prevent middle auto-scroll"
    );
    rt_prog.pointer_up(vp_center, PointerButton::Middle);

    let (_, consumed_prog) = rt_prog.wheel_consumed(vp_center, Vec2::new(0.0, -3.0));
    assert!(consumed_prog);
    assert_eq!(rt_prog.state().wheel_events, 1);
    assert!(
        rt_prog.context().scroll_offset(SCROLL_AREA_KEY).y.abs() < 1e-3,
        "AppContext::stop_pointer_propagation() in Wheel must prevent parent ScrollArea from scrolling"
    );

    // 对照组：未设置标志且未停止传播时，父级 ScrollArea 正常滚动且中键自动滚动正常启动
    let mut rt_pass = AppRuntime::new(
        ScrollArbitrationApp {
            mode: ArbitrationMode::PassThrough,
        },
        Vec2::new(400.0, 300.0),
    );
    let _ = rt_pass.frame(0.016);
    let (_, consumed_pass) = rt_pass.wheel_consumed(vp_center, Vec2::new(0.0, -3.0));
    assert!(consumed_pass);
    assert!(
        rt_pass.context().scroll_offset(SCROLL_AREA_KEY).y > 10.0,
        "without suppression flags or stop_pointer_propagation, parent ScrollArea must scroll"
    );
    rt_pass.pointer_down(vp_center, PointerButton::Middle);
    assert!(
        rt_pass.is_auto_scrolling(),
        "without suppression flags or stop_pointer_propagation, middle click must start auto-scroll"
    );
}

// =============================================================================
// 3. Lavapipe L3 OffscreenTestHarness 离屏像素合成与覆盖层验收
// =============================================================================

#[cfg(feature = "offscreen")]
#[derive(Debug)]
struct SolidColorTestPass {
    id: ViewportId,
    clear_color: [f32; 4],
}

#[cfg(feature = "offscreen")]
impl CustomViewportPass for SolidColorTestPass {
    fn viewport_id(&self) -> ViewportId {
        self.id
    }

    fn render_pass_desc(&self) -> ViewportRenderPassDesc {
        let mut desc = ViewportRenderPassDesc::new(self.id);
        desc.clear_color = self.clear_color;
        desc
    }

    fn on_attach(&mut self, _dev: &ViewportDeviceContext<'_>) -> Result<(), unbound_gpu::GpuError> {
        Ok(())
    }

    fn on_detach(&mut self, _dev: &ViewportDeviceContext<'_>) {}

    fn record_pass(&mut self, _ctx: &ViewportPassContext<'_>) {}
}

#[cfg(feature = "offscreen")]
#[test]
fn offscreen_custom_viewport_with_overlay_composites_pixels_and_intercepts_click() {
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};

    let vp_id = ViewportId::new(303);
    let mut harness =
        match OffscreenTestHarness::try_new(OverlayAndLayoutApp { viewport_id: vp_id }, 480, 360) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(_)) => return,
            Err(err) => panic!("unexpected offscreen init error: {err}"),
        };
    harness
        .register_viewport_pass_factory(move || {
            Box::new(SolidColorTestPass {
                id: vp_id,
                clear_color: [0.10, 0.85, 0.20, 1.0],
            })
        })
        .expect("register custom viewport pass factory");

    let _ = harness.render_frame(0.016).expect("render first frame");
    let frame = harness
        .render_frame(0.016)
        .expect("render composited frame");

    // 视口空白区域中心 (220, 150) 应采样到绿色离屏渲染目标。
    let px = frame.pixel(220, 150);
    assert!(
        px[1] > 160 && px[1] > px[0] + 60 && px[1] > px[2] + 60,
        "expected green custom viewport pixel at (220, 150), got {px:?}"
    );

    // 验证覆盖层按钮点击仍可可靠拦截。
    let btn_center = Vec2::new(80.0, 36.0);
    harness.runtime_mut().pointer_move(btn_center);
    harness
        .runtime_mut()
        .pointer_down(btn_center, PointerButton::Left);
    harness
        .runtime_mut()
        .pointer_up(btn_center, PointerButton::Left);
    assert_eq!(harness.runtime().state().overlay_clicks, 1);
    assert_eq!(harness.runtime().state().viewport_downs, 0);
}
