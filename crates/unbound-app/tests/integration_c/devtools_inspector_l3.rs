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
