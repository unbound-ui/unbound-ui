//! 统一 `Flyout` 自适应测量、虚拟列表高频过滤、亚克力合批、四级避让防震荡与滚动条 Z 序门禁测试。

use core::cell::Cell;

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, AvoidanceSession, DirtyFlags, EventOutcome,
    FlyoutDesc, FlyoutExtent, FlyoutPadding, FlyoutPlacement, FlyoutScrollBody, FlyoutSizing,
    MAX_FLYOUT_BACKDROP_TIERS, ViewBuilder, collect_backdrops,
};
use unbound_gpu::plan_frame_backdrop_stats;
use unbound_math::{Rect, Vec2};
use unbound_theme::SurfaceStyle;
use unbound_widgets::avoidance::{
    AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig, AvoidancePlacementState,
    AvoidanceShrinkAxes, ExclusionZone,
};
use unbound_widgets::overlay::OverlayGroupId;
use unbound_widgets::{Placement, ScrollPersistence};
use unbound_world::NodeId;

const ANCHOR_KEY: u64 = 10_001;
const FILTER_TRIGGER_KEY: u64 = 10_002;
const FLYOUT_A_KEY: u64 = 20_001;
const FLYOUT_B_KEY: u64 = 20_002;
const FLYOUT_C_KEY: u64 = 20_003;
const FLYOUT_D_KEY: u64 = 20_004;
const FLYOUT_E_KEY: u64 = 20_005;
const HEADER_PROBE_KEY: u64 = 30_101;
const FOOTER_PROBE_KEY: u64 = 30_102;
const GROUP_SIDE: OverlayGroupId = OverlayGroupId::new(77);

#[derive(Default)]
struct FlyoutTestState {
    mode: FlyoutTestMode,
    dismissed: Vec<u64>,
    long_items: usize,
    with_bottom_exclusion: bool,
    virtual_total_rows: usize,
    virtual_scroll_key: Cell<Option<u64>>,
    last_virtual_window: Cell<(usize, usize, f32)>,
    header_probe_node: Cell<Option<NodeId>>,
    footer_probe_node: Cell<Option<NodeId>>,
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
    FourNonOverlappingAcrylic,
    FiveNestedAcrylicChain,
    NativePopupSingle,
    VirtualTenThousandList,
    StackedScrollablePair,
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
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::OverlayDismissed { node } => {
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
                EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
            }
            AppEvent::Click {
                node: FILTER_TRIGGER_KEY,
                ..
            } => {
                // 模拟高频过滤骤缩至 3 行，并在 reduce() 内本地夹紧 scroll_y 以消除额外重建帧。
                state.virtual_total_rows = 3;
                if let Some(scroll_key) = state.virtual_scroll_key.get() {
                    let row_height = 32.0;
                    let viewport_h = 320.0;
                    let max_scroll =
                        ((state.virtual_total_rows as f32) * row_height - viewport_h).max(0.0);
                    let cur = ctx.scroll_offset(scroll_key);
                    let clamped_y = cur.y.clamp(0.0, max_scroll);
                    ctx.set_scroll_offset(scroll_key, Vec2::new(cur.x, clamped_y));
                }
                EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
            }
            _ => EventOutcome::default(),
        }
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
                        let node = hdr.container(
                            HEADER_PROBE_KEY,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(24.0)),
                            |inner| {
                                inner.text_wrapped(30_001, "Flyout Title", 14.0, 600);
                            },
                        );
                        state.header_probe_node.set(Some(node));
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
                        let node = ftr.container(
                            FOOTER_PROBE_KEY,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(24.0)),
                            |inner| {
                                inner.text_wrapped(30_003, "Footer action", 12.0, 400);
                            },
                        );
                        state.footer_probe_node.set(Some(node));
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
            FlyoutTestMode::FourNonOverlappingAcrylic => {
                let placements = [
                    (
                        FLYOUT_A_KEY,
                        Rect::new(24.0, 80.0, 240.0, 180.0),
                        "Flyout 1",
                    ),
                    (
                        FLYOUT_B_KEY,
                        Rect::new(300.0, 80.0, 240.0, 180.0),
                        "Flyout 2",
                    ),
                    (
                        FLYOUT_C_KEY,
                        Rect::new(580.0, 80.0, 240.0, 180.0),
                        "Flyout 3",
                    ),
                    (
                        FLYOUT_D_KEY,
                        Rect::new(860.0, 80.0, 240.0, 180.0),
                        "Flyout 4",
                    ),
                ];
                for (idx, (key, rect, label)) in placements.into_iter().enumerate() {
                    let desc = FlyoutDesc::floating(rect)
                        .with_width(FlyoutExtent::fixed(rect.width()))
                        .with_height(FlyoutExtent::fixed(rect.height()));
                    ui.flyout_simple(key, desc, |body| {
                        body.text_wrapped(34_000 + idx as u64, label, 13.0, 500);
                    });
                }
            }
            FlyoutTestMode::FiveNestedAcrylicChain => {
                let chain = [
                    (
                        FLYOUT_A_KEY,
                        None,
                        Rect::new(40.0, 60.0, 240.0, 160.0),
                        "Tier 0",
                    ),
                    (
                        FLYOUT_B_KEY,
                        Some(FLYOUT_A_KEY),
                        Rect::new(90.0, 100.0, 240.0, 160.0),
                        "Tier 1",
                    ),
                    (
                        FLYOUT_C_KEY,
                        Some(FLYOUT_B_KEY),
                        Rect::new(140.0, 140.0, 240.0, 160.0),
                        "Tier 2",
                    ),
                    (
                        FLYOUT_D_KEY,
                        Some(FLYOUT_C_KEY),
                        Rect::new(190.0, 180.0, 240.0, 160.0),
                        "Tier 3",
                    ),
                    (
                        FLYOUT_E_KEY,
                        Some(FLYOUT_D_KEY),
                        Rect::new(240.0, 220.0, 240.0, 160.0),
                        "Tier 4 Degraded",
                    ),
                ];
                for (idx, (key, parent, rect, label)) in chain.into_iter().enumerate() {
                    let mut desc = FlyoutDesc::floating(rect)
                        .with_width(FlyoutExtent::fixed(rect.width()))
                        .with_height(FlyoutExtent::fixed(rect.height()));
                    if let Some(p) = parent {
                        desc = desc.with_parent_overlay(p);
                    }
                    ui.flyout_simple(key, desc, |body| {
                        body.text_wrapped(35_000 + idx as u64, label, 13.0, 500);
                    });
                }
            }
            FlyoutTestMode::NativePopupSingle => {
                let desc = FlyoutDesc::floating(Rect::new(80.0, 80.0, 260.0, 180.0))
                    .with_prefer_native_popup(true);
                ui.flyout_simple(FLYOUT_A_KEY, desc, |body| {
                    body.text_wrapped(36_001, "Native Popup Host", 13.0, 500);
                });
            }
            FlyoutTestMode::VirtualTenThousandList => {
                let desc = FlyoutDesc::floating(Rect::new(60.0, 80.0, 320.0, 320.0))
                    .with_width(FlyoutExtent::fixed(320.0))
                    .with_height(FlyoutExtent::fixed(320.0))
                    .with_padding(FlyoutPadding::Compact)
                    .with_scroll(FlyoutScrollBody::virtual_fixed_row(
                        32.0,
                        state.virtual_total_rows,
                        ScrollPersistence::Ephemeral,
                    ));
                ui.flyout(FLYOUT_A_KEY, desc, |slots| {
                    slots.header(|hdr| {
                        hdr.text_wrapped(37_001, "Virtual Catalog", 14.0, 600);
                    });
                    slots.body_virtual(|body, window| {
                        state.last_virtual_window.set((
                            window.first_visible,
                            window.end_visible,
                            window.scroll_y,
                        ));
                        for row_idx in window.first_visible..window.end_visible {
                            let row_desc = RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(window.row_height));
                            body.container(50_000 + row_idx as u64, row_desc, |row| {
                                row.text_wrapped(60_000 + row_idx as u64, "Virtual Row", 12.0, 400);
                            });
                        }
                    });
                });
            }
            FlyoutTestMode::StackedScrollablePair => {
                let bottom_desc = FlyoutDesc::floating(Rect::new(80.0, 80.0, 260.0, 220.0))
                    .with_width(FlyoutExtent::fixed(260.0))
                    .with_height(FlyoutExtent::fixed(220.0))
                    .with_scroll(FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral));
                ui.flyout(FLYOUT_A_KEY, bottom_desc, |slots| {
                    slots.header(|hdr| {
                        hdr.text_wrapped(38_001, "Bottom Flyout", 13.0, 600);
                    });
                    slots.body(|body| {
                        for idx in 0..24u64 {
                            let row_desc = RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(32.0));
                            body.container(70_000 + idx, row_desc, |_| {});
                        }
                    });
                });

                let top_desc = FlyoutDesc::floating(Rect::new(140.0, 120.0, 260.0, 220.0))
                    .with_width(FlyoutExtent::fixed(260.0))
                    .with_height(FlyoutExtent::fixed(220.0))
                    .with_parent_overlay(FLYOUT_A_KEY)
                    .with_scroll(FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral));
                ui.flyout(FLYOUT_B_KEY, top_desc, |slots| {
                    slots.header(|hdr| {
                        hdr.text_wrapped(38_002, "Top Stacked Flyout", 13.0, 600);
                    });
                    slots.body(|body| {
                        for idx in 0..24u64 {
                            let row_desc = RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(32.0));
                            body.container(71_000 + idx, row_desc, |_| {});
                        }
                    });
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
fn adaptive_flyout_grows_with_content_and_clamps_with_fixed_header_footer_and_right_edge_scrollbar()
{
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 500.0));
    runtime.state_mut().mode = FlyoutTestMode::SingleAnchored;

    // 1. 内容少时贴身收缩，零二次子树重排。
    runtime.state_mut().long_items = 2;
    runtime.state_mut().with_bottom_exclusion = false;
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.flyout_subtree_relayout_count(), 0);
    let small_height = runtime
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("small flyout entry")
        .bounds
        .height();

    // 2. 内容增多且未触达视口上限时自然生长，仍保持零二次子树重排。
    runtime.state_mut().long_items = 5;
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.flyout_subtree_relayout_count(), 0);
    let medium_height = runtime
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("medium flyout entry")
        .bounds
        .height();
    assert!(
        medium_height > small_height + 60.0,
        "expected flyout to grow with content: small={small_height}, medium={medium_height}"
    );

    // 3. 触达底部排除区安全上限时仅执行 1 次局部子树重排，固定 Header/Footer 并启用贴右缘滚动条。
    runtime.state_mut().long_items = 28;
    runtime.state_mut().with_bottom_exclusion = true;
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.flyout_subtree_relayout_count(), 1);

    let clamped_bounds = runtime
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("clamped flyout entry")
        .bounds;
    assert!(clamped_bounds.max().y <= 412.5);

    let header_node = runtime
        .state()
        .header_probe_node
        .get()
        .expect("header probe node");
    let footer_node = runtime
        .state()
        .footer_probe_node
        .get()
        .expect("footer probe node");
    let header_rect = runtime
        .world()
        .get(header_node)
        .expect("header node in world")
        .world_rect;
    let footer_rect = runtime
        .world()
        .get(footer_node)
        .expect("footer node in world")
        .world_rect;

    let body_scroll = runtime
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("flyout body scroll area");
    let host_rect = body_scroll.scrollbar_host_rect.expect("host rect");

    // Header 固定在顶部、Footer 固定在底部，主体滚动视口严格夹在两者之间。
    assert!(header_rect.origin.y >= clamped_bounds.origin.y - 0.5);
    assert!(header_rect.max().y <= body_scroll.viewport.origin.y + 1.0);
    assert!(body_scroll.viewport.max().y <= footer_rect.origin.y + 1.0);
    assert!(footer_rect.max().y <= clamped_bounds.max().y + 0.5);
    // 滚动生效且滚动条宿主右缘严格贴齐 Flyout 最右缘。
    assert!(body_scroll.content_size.y > body_scroll.viewport.height());
    assert!((host_rect.max().x - clamped_bounds.max().x).abs() <= 1.0);
}

#[test]
fn virtual_fixed_row_ten_thousand_items_bounds_emitted_rows_and_clamps_filter_shrink_without_extra_rebuild()
 {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 600.0));
    runtime.state_mut().mode = FlyoutTestMode::VirtualTenThousandList;
    runtime.state_mut().virtual_total_rows = 10_000;
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    // 再跑一帧使首帧尺寸估算与实际世界矩形完全收敛。
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let scroll_area = runtime
        .scroll_areas()
        .iter()
        .find(|area| area.content_size.y > 100_000.0)
        .expect("virtual list scroll area");
    let scroll_key = scroll_area.id;
    runtime.state().virtual_scroll_key.set(Some(scroll_key));

    let (first_initial, end_initial, _) = runtime.state().last_virtual_window.get();
    let emitted_initial = end_initial.saturating_sub(first_initial);
    // 320dp 高度、32dp 行高下，可见窗口槽位上界约为 10 + 1 = 11 行，绝不随 10,000 行线性增长。
    assert!(
        emitted_initial > 0 && emitted_initial <= 16,
        "expected bounded visible rows for 10,000-item list, got {emitted_initial}"
    );
    assert!(
        runtime.scene().primitives.len() < 256,
        "emitted primitives {} must stay O(visible_slots) for 10,000 rows",
        runtime.scene().primitives.len()
    );

    // 滚动至深处第 5,000 行附近，验证可见窗口保持常量上界。
    runtime
        .context()
        .set_scroll_offset(scroll_key, Vec2::new(0.0, 160_000.0));
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    let (first_deep, end_deep, _) = runtime.state().last_virtual_window.get();
    assert!(
        first_deep >= 4_900,
        "expected deep scroll around row 5000, got first_visible={first_deep}"
    );
    assert!(end_deep.saturating_sub(first_deep) <= 16);

    // 派发过滤事件触发 reduce() 将列表骤缩至 3 行并本地夹紧 scroll_y，断言零额外 force_rebuild。
    let _ = runtime.dispatch(AppEvent::Click {
        node: FILTER_TRIGGER_KEY,
        pos: Vec2::ZERO,
        count: 1,
    });
    let _ = runtime.frame(0.016);

    let (first_after, end_after, scroll_after) = runtime.state().last_virtual_window.get();
    assert_eq!(first_after, 0);
    assert_eq!(end_after, 3);
    assert!(
        scroll_after.abs() <= 1e-3,
        "expected scroll_y clamped to 0.0 after shrink to 3 rows, got {scroll_after}"
    );
    assert!(
        !runtime.needs_full_rebuild(),
        "local scroll_y clamp in reduce() must avoid scheduling an extra force_rebuild frame"
    );
}

#[test]
fn four_non_overlapping_acrylic_flyouts_share_single_kawase_pyramid_and_four_composites() {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(1280.0, 720.0));
    runtime
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    runtime.state_mut().mode = FlyoutTestMode::FourNonOverlappingAcrylic;
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    assert_eq!(runtime.last_frame_split_z_tiers(), 1);
    assert_eq!(runtime.scene().backdrops.len(), 4);

    let gpu_backdrops = collect_backdrops(&runtime.scene().backdrops, 1.0);
    let stats = plan_frame_backdrop_stats(&gpu_backdrops, 1280, 720);
    assert_eq!(stats.tier_count, 1);
    assert_eq!(stats.kawase_pyramid_count, 1);
    assert_eq!(stats.composite_count, 4);
}

#[test]
fn nested_flyouts_exceeding_max_backdrop_tiers_and_native_popup_degrade_material() {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(1280.0, 720.0));
    runtime
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    runtime.state_mut().mode = FlyoutTestMode::FiveNestedAcrylicChain;
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    // 超过 MAX_FLYOUT_BACKDROP_TIERS (4) 的第 5 层必须自动降级跳过模糊 Pass。
    assert_eq!(
        runtime.last_frame_split_z_tiers(),
        MAX_FLYOUT_BACKDROP_TIERS
    );
    assert_eq!(runtime.scene().backdrops.len(), MAX_FLYOUT_BACKDROP_TIERS);
    let gpu_backdrops = collect_backdrops(&runtime.scene().backdrops, 1.0);
    let stats = plan_frame_backdrop_stats(&gpu_backdrops, 1280, 720);
    assert_eq!(stats.tier_count as usize, MAX_FLYOUT_BACKDROP_TIERS);
    assert_eq!(
        stats.kawase_pyramid_count as usize,
        MAX_FLYOUT_BACKDROP_TIERS
    );
    assert_eq!(stats.composite_count as usize, MAX_FLYOUT_BACKDROP_TIERS);

    // 显式请求原生弹出窗宿主时，必须触发材质降级并输出 0 个模糊请求。
    runtime.state_mut().mode = FlyoutTestMode::NativePopupSingle;
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.last_frame_split_z_tiers(), 0);
    assert!(runtime.scene().backdrops.is_empty());
}

#[test]
fn avoidance_session_jitter_100_frames_has_at_most_one_transition() {
    let mut session = AvoidanceSession::default();
    let item = AvoidanceItem::movable(
        1,
        AvoidanceLayerId::POPUP,
        50,
        Rect::new(0.0, 0.0, 200.0, 120.0),
    )
    .with_min_size(Vec2::new(120.0, 80.0))
    .with_shrink_axes(AvoidanceShrinkAxes::Horizontal);

    // 在临界视口宽度 200dp 附近以 ±1dp 连续抖动 100 帧（1600ms，远超 200ms 冷却时间），
    // 非对称升级余量（20dp）必须彻底抑制来回震荡。
    for frame in 0..100u64 {
        let width = if frame % 2 == 0 { 199.0 } else { 201.0 };
        let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, width, 400.0));
        let out = session.solve(core::slice::from_ref(&item), &cfg, frame * 16, 0.016, true);
        assert_eq!(
            out.solution.get(1).expect("item 1").placement_state,
            AvoidancePlacementState::Shrunk
        );
    }
    assert!(
        session.transition_count() <= 1,
        "expected <= 1 state transition across 100 jitter frames, got {}",
        session.transition_count()
    );
}

#[test]
fn cross_layer_exclusion_zone_shrinks_popup_safe_area_without_displacing_chrome() {
    let mut session = AvoidanceSession::default();
    let chrome_rect = Rect::new(0.0, 520.0, 800.0, 80.0);
    session.register_exclusion_zone(ExclusionZone::new(chrome_rect).with_gap(8.0));

    let chrome = AvoidanceItem::fixed(10, AvoidanceLayerId::CHROME, 100, chrome_rect);
    let popup = AvoidanceItem::movable(
        20,
        AvoidanceLayerId::POPUP,
        50,
        Rect::new(120.0, 440.0, 260.0, 140.0),
    )
    .with_min_size(Vec2::new(180.0, 96.0))
    .with_shrink_axes(AvoidanceShrinkAxes::Vertical);

    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let safe_vp = session.compute_safe_viewport(viewport, 8.0);
    assert!(
        safe_vp.max().y <= 512.5,
        "expected bottom exclusion zone to shrink safe viewport to <= 512, got {}",
        safe_vp.max().y
    );

    let cfg = AvoidanceLayoutConfig::new(viewport);
    let out = session.solve(&[chrome, popup], &cfg, 1_000, 0.016, true);
    let solved_chrome = out.solution.get(10).expect("chrome item");
    let solved_popup = out.solution.get(20).expect("popup item");

    // 底层 Chrome 绝对不能被上层 Popup 推挤。
    assert_eq!(solved_chrome.resolved_rect, chrome_rect);
    assert_eq!(solved_chrome.offset, Vec2::ZERO);
    assert!(!solved_chrome.displaced);

    // 上层 Popup 必须避开跨层排除区与底层 Chrome。
    assert!(
        solved_popup.resolved_rect.max().y <= 512.5,
        "popup bottom {} intruded into bottom exclusion zone (512.0)",
        solved_popup.resolved_rect.max().y
    );
    assert!(!solved_popup.resolved_rect.intersects(&chrome_rect));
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

#[test]
fn stacked_flyouts_keep_top_scrollbar_z_strictly_above_both_backdrops_and_right_aligned() {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 600.0));
    runtime
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);
    runtime.state_mut().mode = FlyoutTestMode::StackedScrollablePair;
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let bottom_bounds = runtime
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("bottom flyout entry")
        .bounds;
    let top_bounds = runtime
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_B_KEY)
        .expect("top flyout entry")
        .bounds;

    assert_eq!(runtime.scene().backdrops.len(), 2);
    let bottom_backdrop = runtime
        .scene()
        .backdrops
        .iter()
        .find(|b| (b.rect.origin.x - bottom_bounds.origin.x).abs() <= 1.0)
        .expect("bottom flyout backdrop");
    let top_backdrop = runtime
        .scene()
        .backdrops
        .iter()
        .find(|b| (b.rect.origin.x - top_bounds.origin.x).abs() <= 1.0)
        .expect("top flyout backdrop");
    assert!(
        top_backdrop.z > bottom_backdrop.z,
        "expected top backdrop z ({}) > bottom backdrop z ({})",
        top_backdrop.z,
        bottom_backdrop.z
    );

    let top_scroll = runtime
        .scroll_areas()
        .iter()
        .find(|area| {
            area.scrollbar_host_rect
                .is_some_and(|r| (r.max().x - top_bounds.max().x).abs() <= 1.0)
        })
        .expect("top flyout right-aligned scroll area");
    let top_host = top_scroll.scrollbar_host_rect.expect("top host rect");
    assert!((top_host.max().x - top_bounds.max().x).abs() <= 1.0);
    assert!(
        top_scroll.z > top_backdrop.z && top_scroll.z > bottom_backdrop.z,
        "top scrollbar z ({}) must exceed top backdrop z ({}) and bottom backdrop z ({})",
        top_scroll.z,
        top_backdrop.z,
        bottom_backdrop.z
    );

    // 验证实际发射至 GPU 的顶层滚动条图元 Z 序严格高于底层与顶层浮层底板。
    let has_top_scrollbar_primitive = runtime.scene().primitives.iter().any(|prim| {
        let right_x = prim.local_pos[0] + prim.size[0];
        prim.depth_u16() > top_backdrop.z
            && prim.depth_u16() > bottom_backdrop.z
            && prim.local_pos[0] >= top_bounds.max().x - 20.0
            && right_x <= top_bounds.max().x + 1.0
            && prim.local_pos[1] >= top_bounds.origin.y
            && prim.local_pos[1] < top_bounds.max().y
    });
    assert!(
        has_top_scrollbar_primitive,
        "expected top flyout right-edge scrollbar primitive with z > top_backdrop.z ({})",
        top_backdrop.z
    );
}
