//! L2 无头布局集成测试：验证 `split_pane_with` 子槽位零最小宽高与 `NodeFlags::CLIP` 裁剪。

use unbound_abi::{NodeFlags, RawNodeDesc};
use unbound_app::{AppContext, AppEvent, AppRuntime, Application, EventOutcome, ViewBuilder};
use unbound_math::Vec2;
use unbound_widgets::{SplitPane, SplitPaneTokens};

const SPLIT_KEY: u64 = 100;
const FIRST_KEY: u64 = SPLIT_KEY ^ 0x5350_4C54_5F31u64;
const SPACER_KEY: u64 = SPLIT_KEY ^ 0x5350_4C54_5F47u64;
const SECOND_KEY: u64 = SPLIT_KEY ^ 0x5350_4C54_5F32u64;

struct SplitPaneClipApp;

impl Application for SplitPaneClipApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let split = SplitPane::horizontal().with_ratio(0.5);
        ui.split_pane_with(
            SPLIT_KEY,
            split,
            |first| {
                // 1200px 宽子节点在 800px 窗口内不得撑破 `ratio = 0.5` 的左槽位。
                first.container(101, RawNodeDesc::container().size(1200.0, 40.0), |_| {});
            },
            |second| {
                second.container(102, RawNodeDesc::container().size(120.0, 40.0), |_| {});
            },
        );
    }
}

#[test]
fn wide_child_in_split_pane_is_clipped_to_ratio_without_pushing_second_pane_offscreen() {
    let mut rt = AppRuntime::new(SplitPaneClipApp, Vec2::new(800.0, 600.0));
    rt.frame(0.0);

    let first = rt.widget_rect(FIRST_KEY).expect("first pane rect");
    let spacer = rt.widget_rect(SPACER_KEY).expect("spacer rect");
    let second = rt.widget_rect(SECOND_KEY).expect("second pane rect");

    // 800px 窗口扣除默认 8px 分隔热区后均分（396px，若 6px 热区则为 397px）。
    assert!(
        (first.width() - 396.0).abs() <= 1.5,
        "first pane should stay near 396-397px, got {}",
        first.width()
    );
    assert!(
        (second.width() - 396.0).abs() <= 1.5,
        "second pane should stay near 396-397px, got {}",
        second.width()
    );
    assert!(
        (first.width() - second.width()).abs() < 0.5,
        "panes should be symmetric at ratio=0.5: first={}, second={}",
        first.width(),
        second.width()
    );
    assert!(
        second.origin.x + second.width() <= 800.0 + 0.5,
        "second pane must not be pushed off-screen: {:?}",
        second
    );

    // 确认左右槽位均带有 `NodeFlags::CLIP`。
    let first_id = rt.world().find_key(FIRST_KEY).expect("first node");
    let second_id = rt.world().find_key(SECOND_KEY).expect("second node");
    assert_ne!(
        rt.world().get(first_id).expect("first node").desc.flags & NodeFlags::CLIP.bits(),
        0
    );
    assert_ne!(
        rt.world().get(second_id).expect("second node").desc.flags & NodeFlags::CLIP.bits(),
        0
    );

    // 分隔条槽位中心与 SplitPane 视觉细线中心、命中热区中心一致（~400px）。
    let spacer_center_x = spacer.center().x;
    assert!(
        (spacer_center_x - 400.0).abs() < 0.5,
        "spacer center should be ~400px, got {}",
        spacer_center_x
    );

    let track_token = SplitPaneTokens::standard().track.raw() as u32;
    let divider_prim = rt
        .scene()
        .primitives
        .iter()
        .find(|p| p.fill_token_or_uv == track_token && p.size[1] > 500.0)
        .expect("split pane divider primitive");
    let divider_center_x = divider_prim.local_pos[0] + divider_prim.size[0] * 0.5;
    assert!(
        (divider_center_x - spacer_center_x).abs() < 0.5,
        "divider center ({divider_center_x}) must match spacer center ({spacer_center_x})"
    );

    let hit = rt
        .router()
        .pick(Vec2::new(spacer_center_x, 300.0))
        .expect("split pane hit region");
    assert_eq!(hit.node, SPLIT_KEY);
    assert!((hit.bounds.center().x - spacer_center_x).abs() < 0.5);
}
