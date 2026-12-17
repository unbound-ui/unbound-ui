//! Chrome 风格可视化 UI DevTools L3 离屏渲染像素验收测试（Spec #613 / 工单 #665）。
//!
//! 使用 [`OffscreenTestHarness`] 通过真实 Vulkan 离屏帧缓冲验证：
//! 1. 关闭 DevTools 渲染基准帧 `baseline`；
//! 2. 按 `F12` 开启 DevTools 并经 `Ctrl+Shift+C` Pick 选中页面目标按钮后渲染 `with_devtools`；
//! 3. 断言右侧 DevTools 抽屉区域非纯色且相对基准帧发生显著像素变化，
//!    同时目标按钮周围四层盒模型高亮区域产生真实可见像素变化。

use unbound_abi::{Dim, Edges, RawNodeDesc};
use unbound_app::testing::{
    InteractionDriver, OffscreenInitError, OffscreenTestHarness, RgbaImage,
};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, Modifiers, ViewBuilder,
};
use unbound_math::{Rect, Vec2};
use unbound_theme::{ThemeKind, Token};
use unbound_widgets::{ButtonDesc, ButtonVariant};

const ROOT_KEY: u64 = 5000;
const TARGET_BTN_KEY: u64 = 5001;

#[derive(Default)]
struct DevToolsL3State {
    clicks: u32,
}

#[derive(Default)]
struct DevToolsL3App;

impl Application for DevToolsL3App {
    type State = DevToolsL3State;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DevToolsL3State::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            if node == TARGET_BTN_KEY {
                state.clicks += 1;
                return EventOutcome::new(DirtyFlags::PAINT);
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .width(Dim::px(1000.0))
                .height(Dim::px(640.0))
                .padding(Edges::all(64.0))
                .fill_token(u32::from(Token::SURFACE.raw())),
            |root| {
                root.button(
                    TARGET_BTN_KEY,
                    ButtonDesc::label("InspectTarget").variant(ButtonVariant::Primary),
                );
            },
        );
    }
}

#[test]
fn l3_offscreen_devtools_panel_and_box_model_highlight_pixels_visible() {
    let mut harness = match OffscreenTestHarness::try_new(DevToolsL3App, 1000, 640) {
        Ok(h) => h.with_on_before_render(|rt| {
            rt.set_theme(ThemeKind::Dark);
        }),
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("skipping L3 DevTools offscreen pixel test: {reason}");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };

    // 1. 渲染基准帧（DevTools 关闭）。
    let baseline: RgbaImage = harness
        .render_frame(1.0 / 60.0)
        .expect("render baseline frame without DevTools");
    assert!(!harness.runtime().inspector().enabled());

    let btn_rect = harness
        .runtime()
        .widget_rect(TARGET_BTN_KEY)
        .expect("target button rect must be laid out");

    // 2. 按 F12 打开 DevTools，再按 Ctrl+Shift+C 进入 Pick 模式并点击选中目标按钮。
    harness.key_tap(AppKey::F(12), Modifiers::default());
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render frame after opening DevTools");

    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        alt: false,
        meta: false,
    };
    harness.key_tap(AppKey::Character('c'), ctrl_shift);
    assert!(harness.runtime().devtools_state().pick_mode.is_active());

    harness.click(btn_rect.center());
    assert_eq!(
        harness.runtime().devtools_state().selected_key,
        Some(TARGET_BTN_KEY),
        "Pick click must select target button"
    );
    assert!(!harness.runtime().devtools_state().pick_mode.is_active());
    assert_eq!(
        harness.runtime().state().clicks,
        0,
        "Pick click must not pass through to underlying button"
    );

    let with_devtools: RgbaImage = harness
        .render_frame(1.0 / 60.0)
        .expect("render frame with DevTools panel and box-model highlight");

    // 3. 断言右侧 DevTools 面板区域非纯色且相对基准帧存在显著像素变化。
    let panel_rect = harness
        .runtime()
        .devtools_state()
        .panel_rect(Vec2::new(1000.0, 640.0));
    assert!(
        !with_devtools.region_is_uniform(panel_rect),
        "DevTools right panel region {panel_rect:?} must not be a uniform solid color"
    );
    let panel_diff_ratio = with_devtools.diff_region_ratio(&baseline, panel_rect, 4);
    assert!(
        panel_diff_ratio > 0.1,
        "DevTools panel region must differ significantly from baseline, got ratio={panel_diff_ratio:.4}"
    );
    harness.assert_region_changed(&baseline, panel_rect, 0.1, "devtools_right_panel");

    // 4. 断言目标按钮周围四层盒模型高亮区域相对基准帧产生可见像素变化。
    let expand = 12.0;
    let highlight_rect = Rect::new(
        (btn_rect.origin.x - expand).max(0.0),
        (btn_rect.origin.y - expand).max(0.0),
        (btn_rect.size.x + expand * 2.0).min(1000.0 - (btn_rect.origin.x - expand).max(0.0)),
        (btn_rect.size.y + expand * 2.0).min(640.0 - (btn_rect.origin.y - expand).max(0.0)),
    );
    let highlight_diff_ratio = with_devtools.diff_region_ratio(&baseline, highlight_rect, 4);
    let highlight_max_delta = with_devtools.diff_region_max_delta(&baseline, highlight_rect);
    assert!(
        highlight_diff_ratio > 0.05 && highlight_max_delta > 10,
        "box-model highlight overlay around {btn_rect:?} must produce visible pixel changes: ratio={highlight_diff_ratio:.4}, max_delta={highlight_max_delta}"
    );
}

#[derive(Default)]
struct InspectorSurfaceCoexistState {
    menu_open: bool,
}

struct InspectorSurfaceCoexistApp;

const COEXIST_MENU_TRIGGER_KEY: u64 = 5200;

impl Application for InspectorSurfaceCoexistApp {
    type State = InspectorSurfaceCoexistState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        InspectorSurfaceCoexistState { menu_open: true }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::OverlayDismissed { node } = event
            && node == unbound_app::settings::overflow_menu_popup_key(COEXIST_MENU_TRIGGER_KEY)
        {
            state.menu_open = false;
            return EventOutcome::new(DirtyFlags::ALL);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.button(
            TARGET_BTN_KEY,
            ButtonDesc::label("HostButton").variant(ButtonVariant::Primary),
        );

        let mut inspector = unbound_app::inspector::Inspector::new();
        inspector.set_enabled(true);
        let _ = view.inspector_floating_surface(&inspector, |panel| {
            panel.text_muted(5201, "Inspector Surface", 12.0);
        });

        if state.menu_open {
            let items = [
                unbound_widgets::MenuItem::action("Inspect"),
                unbound_widgets::MenuItem::action("Copy"),
            ];
            let _ = view.overflow_menu_popup(
                COEXIST_MENU_TRIGGER_KEY,
                Rect::new(40.0, 40.0, 28.0, 28.0),
                view.ctx.viewport,
                &items,
            );
        }
    }
}

#[test]
fn inspector_floating_surface_coexists_with_escape_and_tooltips() {
    use unbound_abi::ZBand;
    use unbound_app::AppRuntime;
    use unbound_app::inspector::{INSPECTOR_OVERLAY_KEY, INSPECTOR_PANEL_Z_BASE, INSPECTOR_Z};
    use unbound_app::settings::overflow_menu_popup_key;

    assert_eq!(INSPECTOR_Z, ZBand::TOP_MOST_MAX);
    assert_eq!(ZBand::classify(INSPECTOR_PANEL_Z_BASE), ZBand::TopMost);

    let popup_key = overflow_menu_popup_key(COEXIST_MENU_TRIGGER_KEY);
    let mut runtime = AppRuntime::new(InspectorSurfaceCoexistApp, Vec2::new(1000.0, 640.0));
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    assert!(
        runtime.overlays().stack().contains(INSPECTOR_OVERLAY_KEY),
        "inspector floating surface must register in OverlayManager"
    );
    assert!(
        runtime
            .overlays()
            .is_non_blocking_overlay(INSPECTOR_OVERLAY_KEY),
        "inspector floating surface must be non-blocking FloatingChrome"
    );
    assert!(
        runtime.overlays().stack().contains(popup_key),
        "foreground overflow menu must register alongside inspector"
    );

    let inspector_node = runtime
        .world()
        .find_key(INSPECTOR_OVERLAY_KEY)
        .expect("inspector floating surface node must exist");
    let inspector_z = runtime
        .world()
        .get(inspector_node)
        .expect("inspector node data must exist")
        .desc
        .z_index;
    assert!(
        (i32::from(ZBand::TOP_MOST_BASE)..=i32::from(ZBand::TOP_MOST_MAX)).contains(&inspector_z),
        "inspector floating surface z_index={inspector_z} must stay within ZBand::TopMost"
    );

    // 按下 Esc 仅退栈前景溢出菜单，非阻断 Inspector 保持开启且不抑制宿主 Tooltip。
    let _ = runtime.dispatch(AppEvent::Key {
        key: AppKey::Escape,
        pressed: true,
        modifiers: Modifiers::default(),
    });
    let _ = runtime.frame(0.016);

    assert!(
        !runtime.overlays().stack().contains(popup_key),
        "Escape must dismiss foreground overflow menu"
    );
    assert!(
        runtime.overlays().stack().contains(INSPECTOR_OVERLAY_KEY),
        "Escape must keep non-blocking inspector floating surface open"
    );
    assert!(
        !runtime.overlays().has_blocking_overlay(),
        "non-blocking inspector alone must not report blocking overlay state"
    );
    assert!(
        !runtime
            .overlays()
            .has_tooltip_blocking_overlay(Some(TARGET_BTN_KEY), |_, _| false),
        "non-blocking inspector must not suppress host managed tooltips"
    );
}
