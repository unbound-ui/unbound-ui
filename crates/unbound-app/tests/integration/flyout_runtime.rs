//! 统一 `Flyout` 单帧自适应测量、互斥组、滚动条贴右缘与非重叠 `split_z` 合批端到端测试。

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, FlyoutDesc,
    FlyoutExtent, FlyoutPadding, FlyoutPlacement, FlyoutScrollBody, FlyoutSizing, ViewBuilder,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::avoidance::ExclusionZone;
use unbound_widgets::overlay::OverlayGroupId;
use unbound_widgets::{Placement, ScrollPersistence};

const ANCHOR_KEY: u64 = 10_001;
const FLYOUT_A_KEY: u64 = 20_001;
const FLYOUT_B_KEY: u64 = 20_002;
const GROUP_SIDE: OverlayGroupId = OverlayGroupId::new(77);

#[derive(Default)]
struct FlyoutTestState {
    mode: FlyoutTestMode,
    dismissed: Vec<u64>,
    long_items: usize,
    with_bottom_exclusion: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum FlyoutTestMode {
    #[default]
    SingleAnchored,
    ExclusivePair {
        open_a: bool,
        open_b: bool,
    },
    NonOverlappingSiblings,
    OverlappingSiblings,
}

struct FlyoutTestApp;

impl Application for FlyoutTestApp {
    type State = FlyoutTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        Self::State::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::OverlayDismissed { node } = event {
            state.dismissed.push(node);
            if let FlyoutTestMode::ExclusivePair {
                ref mut open_a,
                ref mut open_b,
            } = state.mode
            {
                if node == FLYOUT_A_KEY {
                    *open_a = false;
                }
                if node == FLYOUT_B_KEY {
                    *open_b = false;
                }
            }
            return EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        if state.with_bottom_exclusion {
            ui.register_avoidance_exclusion_zone(
                ExclusionZone::new(Rect::new(0.0, 420.0, 800.0, 80.0)).with_gap(8.0),
            );
        }

        // 锚点按钮置于顶部 (40, 40, 120, 32)。
        let anchor_desc = RawNodeDesc::container()
            .absolute()
            .bounds(40.0, 40.0, 120.0, 32.0);
        ui.container(ANCHOR_KEY, anchor_desc, |_| {});

        match state.mode {
            FlyoutTestMode::SingleAnchored => {
                let desc = FlyoutDesc::anchored(ANCHOR_KEY, Placement::BottomStart)
                    .with_sizing(FlyoutSizing::fixed_width_auto_height(
                        240.0,
                        60.0,
                        f32::INFINITY,
                    ))
                    .with_padding(FlyoutPadding::Comfortable)
                    .with_scroll(FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral));
                ui.flyout(FLYOUT_A_KEY, desc, |slots| {
                    slots.header(|hdr| {
                        hdr.text_wrapped(30_001, "Flyout Title", 14.0, 600);
                    });
                    slots.sticky_subheader(|sub| {
                        sub.text_wrapped(30_002, "Filter bar", 12.0, 400);
                    });
                    slots.body(|body| {
                        let count = state.long_items.max(2);
                        for idx in 0..count {
                            let row_desc = RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(36.0));
                            body.container(40_000 + idx as u64, row_desc, |_| {});
                        }
                    });
                    slots.footer(|ftr| {
                        ftr.text_wrapped(30_003, "Footer action", 12.0, 400);
                    });
                });
            }
            FlyoutTestMode::ExclusivePair { open_a, open_b } => {
                if open_a {
                    let desc_a = FlyoutDesc::floating(Rect::new(40.0, 100.0, 220.0, 160.0))
                        .with_exclusive_group(GROUP_SIDE);
                    ui.flyout_simple(FLYOUT_A_KEY, desc_a, |body| {
                        body.text_wrapped(31_001, "Panel A", 13.0, 500);
                    });
                }
                if open_b {
                    let desc_b = FlyoutDesc::floating(Rect::new(60.0, 120.0, 220.0, 160.0))
                        .with_exclusive_group(GROUP_SIDE);
                    ui.flyout_simple(FLYOUT_B_KEY, desc_b, |body| {
                        body.text_wrapped(31_002, "Panel B", 13.0, 500);
                    });
                }
            }
            FlyoutTestMode::NonOverlappingSiblings => {
                let desc_a = FlyoutDesc::floating(Rect::new(20.0, 100.0, 220.0, 180.0))
                    .with_width(FlyoutExtent::fixed(220.0))
                    .with_height(FlyoutExtent::fixed(180.0));
                let desc_b = FlyoutDesc::floating(Rect::new(460.0, 100.0, 220.0, 180.0))
                    .with_width(FlyoutExtent::fixed(220.0))
                    .with_height(FlyoutExtent::fixed(180.0));
                ui.flyout_simple(FLYOUT_A_KEY, desc_a, |body| {
                    body.text_wrapped(32_001, "Left Flyout", 13.0, 500);
                });
                ui.flyout_simple(FLYOUT_B_KEY, desc_b, |body| {
                    body.text_wrapped(32_002, "Right Flyout", 13.0, 500);
                });
            }
            FlyoutTestMode::OverlappingSiblings => {
                let desc_a = FlyoutDesc::floating(Rect::new(100.0, 100.0, 240.0, 180.0))
                    .with_placement_rect(Rect::new(100.0, 100.0, 240.0, 180.0));
                let desc_b = FlyoutDesc::floating(Rect::new(200.0, 140.0, 240.0, 180.0));
                ui.flyout_simple(FLYOUT_A_KEY, desc_a, |body| {
                    body.text_wrapped(33_001, "Back Flyout", 13.0, 500);
                });
                ui.flyout_simple(FLYOUT_B_KEY, desc_b, |body| {
                    body.text_wrapped(33_002, "Front Flyout", 13.0, 500);
                });
            }
        }
    }
}

trait FlyoutDescExt {
    fn with_placement_rect(self, rect: Rect) -> Self;
}

impl FlyoutDescExt for FlyoutDesc {
    fn with_placement_rect(mut self, rect: Rect) -> Self {
        self.placement = FlyoutPlacement::Floating { desired_rect: rect };
        self
    }
}

#[test]
fn single_frame_anchored_flyout_fast_path_has_zero_subtree_relayout() {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 600.0));
    runtime.state_mut().mode = FlyoutTestMode::SingleAnchored;
    runtime.state_mut().long_items = 2;
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    // 空间充足，应走无压缩快路径：0 次二次局部 Taffy 求解。
    assert_eq!(runtime.flyout_subtree_relayout_count(), 0);
    let entry = runtime
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("flyout entry registered");
    // 首帧即精确落在锚点 (40, 40, 120, 32) 下方，无 1 帧滞后。
    assert!(entry.bounds.origin.y >= 72.0);
    assert!((entry.bounds.width() - 240.0).abs() <= 1.0);
}

#[test]
fn single_frame_anchored_flyout_shrink_path_runs_exactly_one_subtree_relayout_and_respects_exclusion_zone()
 {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 500.0));
    runtime.state_mut().mode = FlyoutTestMode::SingleAnchored;
    runtime.state_mut().long_items = 24;
    runtime.state_mut().with_bottom_exclusion = true;
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    // 内容高度远超可用高度，应仅触发 1 次局部子树重排，且不压住底部排除区 (y >= 420 - 8 = 412)。
    assert_eq!(runtime.flyout_subtree_relayout_count(), 1);
    let entry = runtime
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("flyout entry registered");
    assert!(
        entry.bounds.max().y <= 412.5,
        "flyout bottom {} exceeded exclusion safe bound 412.0",
        entry.bounds.max().y
    );

    // 验证滚动条宿主矩形横向严格贴齐 Flyout 外框最右缘。
    let body_scroll = runtime
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("flyout body scroll area");
    let host_rect = body_scroll.scrollbar_host_rect.expect("host rect");
    assert!((host_rect.max().x - entry.bounds.max().x).abs() <= 1.0);
}

#[test]
fn exclusive_group_flyouts_auto_dismiss_previous_peer_and_dispatch_event() {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 600.0));
    runtime.state_mut().mode = FlyoutTestMode::ExclusivePair {
        open_a: true,
        open_b: false,
    };
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert!(runtime.overlays().stack().contains(FLYOUT_A_KEY));

    // 同组打开 B：应自动关闭 A 并派发 OverlayDismissed { node: FLYOUT_A_KEY }。
    runtime.state_mut().mode = FlyoutTestMode::ExclusivePair {
        open_a: true,
        open_b: true,
    };
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    assert!(runtime.overlays().stack().contains(FLYOUT_B_KEY));
    assert!(!runtime.overlays().stack().contains(FLYOUT_A_KEY));
    assert!(runtime.state().dismissed.contains(&FLYOUT_A_KEY));
}

#[test]
fn non_overlapping_sibling_flyouts_batch_into_single_split_z_tier() {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 600.0));
    runtime.state_mut().mode = FlyoutTestMode::NonOverlappingSiblings;
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.last_frame_split_z_tiers(), 1);

    // 切换为重叠同级 Flyout 时，必须拆分为 2 个独立 split_z 分段。
    runtime.state_mut().mode = FlyoutTestMode::OverlappingSiblings;
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.last_frame_split_z_tiers(), 2);
}
