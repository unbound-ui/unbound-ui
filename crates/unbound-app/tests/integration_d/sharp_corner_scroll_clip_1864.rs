//! Issue #1864 `unbound-app` 集成回归测试：
//! 1. `ClipScopeBegin` 在 f16 下溢极小正圆角与零圆角下不写入有限 `rounded_clip_0`；
//! 2. DevTools 左侧停靠平移宿主场景时，有限圆角裁剪槽随 `host_offset` 平移，
//!    而 `NOOP_ROUNDED_CLIP` 无操作哨兵保持 `[0.0, 0.0, 1.0e9, 1.0e9]` 绝不漂移。

use unbound_abi::{NodeFlags, RawNodeDesc};
use unbound_app::{AppContext, AppEvent, AppRuntime, Application, EventOutcome, ViewBuilder};
use unbound_devtools::DevToolsDockSide;
use unbound_gpu::{NOOP_ROUNDED_CLIP, is_finite_rounded_clip};
use unbound_math::Vec2;

const ROOT_KEY: u64 = 1864_0001;
const UNDERFLOW_CLIP_KEY: u64 = 1864_0002;
const ZERO_CLIP_KEY: u64 = 1864_0003;
const ROUNDED_CLIP_KEY: u64 = 1864_0004;

struct ClipSentinelProbeApp;

impl Application for ClipSentinelProbeApp {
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
        ui.container(
            ROOT_KEY,
            RawNodeDesc::container().size(800.0, 600.0),
            |ui| {
                // 1. 极小正值 1e-9（f16 打包下溢归零）裁剪容器：必须保持 NOOP_ROUNDED_CLIP。
                ui.container(
                    UNDERFLOW_CLIP_KEY,
                    RawNodeDesc::container()
                        .size(200.0, 80.0)
                        .flags(NodeFlags::CLIP)
                        .radius(1.0e-9),
                    |ui| {
                        ui.container(
                            1864_0012,
                            RawNodeDesc::container().size(180.0, 60.0),
                            |_| {},
                        );
                    },
                );
                // 2. 零半径裁剪容器：必须保持 NOOP_ROUNDED_CLIP。
                ui.container(
                    ZERO_CLIP_KEY,
                    RawNodeDesc::container()
                        .size(200.0, 80.0)
                        .flags(NodeFlags::CLIP)
                        .radius(0.0),
                    |ui| {
                        ui.container(
                            1864_0013,
                            RawNodeDesc::container().size(180.0, 60.0),
                            |_| {},
                        );
                    },
                );
                // 3. 常规 8px 圆角裁剪容器：应保留有限 rounded_clip_0 并随左停靠平移。
                ui.container(
                    ROUNDED_CLIP_KEY,
                    RawNodeDesc::container()
                        .size(200.0, 80.0)
                        .flags(NodeFlags::CLIP)
                        .radius(8.0),
                    |ui| {
                        ui.container(
                            1864_0014,
                            RawNodeDesc::container().size(180.0, 60.0),
                            |_| {},
                        );
                    },
                );
            },
        );
    }
}

#[test]
fn clip_scope_underflow_and_devtools_left_dock_preserve_noop_rounded_clip_sentinel() {
    let mut rt = AppRuntime::new(ClipSentinelProbeApp, Vec2::new(1200.0, 720.0));
    rt.frame(0.0);

    // 1. 无 DevTools 偏移基线：所有零半径（含 f16 下溢）裁剪节点均严格保持 NOOP_ROUNDED_CLIP。
    let base_clips = rt.scene().clips.clone();
    assert!(
        base_clips.len() >= 3,
        "expected at least 3 clip nodes, got {}",
        base_clips.len()
    );
    let mut saw_noop = false;
    let mut base_finite_center_x = None;
    for clip in &base_clips {
        if clip.radii_0 == [0; 4] {
            assert_eq!(
                clip.rounded_clip_0, NOOP_ROUNDED_CLIP,
                "zero/underflow radii_0 clip must keep NOOP_ROUNDED_CLIP sentinel"
            );
            saw_noop = true;
        } else {
            assert!(
                is_finite_rounded_clip(clip.rounded_clip_0),
                "non-zero radii_0 clip must have finite rounded_clip_0"
            );
            base_finite_center_x = Some(clip.rounded_clip_0[0]);
        }
        if clip.radii_1 == [0; 4] {
            assert_eq!(
                clip.rounded_clip_1, NOOP_ROUNDED_CLIP,
                "zero radii_1 clip must keep NOOP_ROUNDED_CLIP sentinel"
            );
        }
    }
    assert!(saw_noop, "expected at least one zero-radius clip node");
    let base_cx = base_finite_center_x.expect("expected one finite rounded clip node");

    // 2. 开启 DevTools 并左停靠，使宿主内容产生正 host_offset.x。
    rt.toggle_devtools();
    rt.devtools_state_mut().dock = DevToolsDockSide::Left;
    rt.frame(0.016);

    let host_offset = rt.devtools_content_viewport().origin;
    assert!(
        host_offset.x > 10.0,
        "left-docked DevTools must shift host content viewport right, got {host_offset:?}"
    );

    let mut shifted_noop_count = 0usize;
    let mut shifted_finite_matches = 0usize;
    for clip in &rt.scene().clips {
        if clip.radii_0 == [0; 4] {
            // 无操作哨兵的中心坐标必须恒为 [0.0, 0.0]，绝不被加上 host_offset。
            assert_eq!(
                clip.rounded_clip_0, NOOP_ROUNDED_CLIP,
                "left-docked DevTools must not drift NOOP_ROUNDED_CLIP slot 0"
            );
            shifted_noop_count += 1;
        } else if is_finite_rounded_clip(clip.rounded_clip_0)
            && (clip.rounded_clip_0[0] - (base_cx + host_offset.x)).abs() < 1.0
        {
            shifted_finite_matches += 1;
        }
        if clip.radii_1 == [0; 4] {
            assert_eq!(
                clip.rounded_clip_1, NOOP_ROUNDED_CLIP,
                "left-docked DevTools must not drift NOOP_ROUNDED_CLIP slot 1"
            );
        }
    }
    assert!(
        shifted_noop_count >= 2,
        "expected >= 2 untouched NOOP_ROUNDED_CLIP nodes, got {shifted_noop_count}"
    );
    assert!(
        shifted_finite_matches >= 1,
        "expected finite rounded clip center to shift by host_offset.x={}",
        host_offset.x
    );
}
