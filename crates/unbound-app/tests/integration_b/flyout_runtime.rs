use core::cell::Cell;

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, AvoidanceSession, DirtyFlags, EventOutcome,
    FlyoutDesc, FlyoutExtent, FlyoutPadding, FlyoutScrollBody, FlyoutSizing,
    MAX_FLYOUT_BACKDROP_TIERS, ScrollViewConfig, ViewBuilder, collect_backdrops,
};
use unbound_gpu::plan_frame_backdrop_stats;
use unbound_math::{Rect, Vec2};
use unbound_theme::{SurfaceOverride, SurfaceStyle};
use unbound_widgets::avoidance::{
    AvoidanceItem, AvoidanceLayerId, AvoidanceLayoutConfig, AvoidancePlacementState,
    AvoidanceShrinkAxes, ExclusionZone,
};
use unbound_widgets::overlay::OverlayGroupId;
use unbound_widgets::{Placement, ScrollAxis, ScrollPersistence, ScrollbarAxis};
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
const TWO_COL_ROW_KEY: u64 = 30_201;
const TWO_COL_LEFT_KEY: u64 = 30_202;
const TWO_COL_RIGHT_SCROLL_KEY: u64 = 30_203;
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
    two_col_row_node: Cell<Option<NodeId>>,
    two_col_left_node: Cell<Option<NodeId>>,
    adaptive_scroll_axis: ScrollAxis,
    adaptive_item_width: f32,
    adaptive_item_height: f32,
    side_anchor_rect: Option<Rect>,
    side_placement: Placement,
    side_text_probe_node: Cell<Option<NodeId>>,
}

#[derive(Clone, Copy, Default, PartialEq)]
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
    MaterialRoutingSingle {
        prefer_native_popup: bool,
        dragging_or_resizing: bool,
        surface_override: Option<SurfaceOverride>,
    },
    VirtualTenThousandList,
    StackedScrollablePair,
    AdaptiveAutoAxis,
    TwoColumnAdaptiveNone,
    HorizontalAnchoredShrink {
        wrapped_text: bool,
    },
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

        let anchor_rect = state
            .side_anchor_rect
            .unwrap_or_else(|| Rect::new(40.0, 40.0, 120.0, 32.0));
        let anchor_desc = RawNodeDesc::container().absolute().bounds(
            anchor_rect.origin.x,
            anchor_rect.origin.y,
            anchor_rect.width(),
            anchor_rect.height(),
        );
        ui.container(ANCHOR_KEY, anchor_desc, |_| {});

        match state.mode {
            FlyoutTestMode::SingleAnchored => {
                let desc = FlyoutDesc::anchored(ANCHOR_KEY, Placement::BottomStart)
                    .with_sizing(FlyoutSizing::fixed_width_auto_height(240.0, 60.0))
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
                    let desc_a = FlyoutDesc::floating(Vec2::new(40.0, 100.0), 220.0)
                        .with_height(FlyoutExtent::fixed(160.0))
                        .with_exclusive_group(GROUP_SIDE);
                    ui.flyout_simple(FLYOUT_A_KEY, desc_a, |body| {
                        body.text_wrapped(31_001, "Panel A", 13.0, 500);
                    });
                }
                if open_b {
                    let desc_b = FlyoutDesc::floating(Vec2::new(60.0, 120.0), 220.0)
                        .with_height(FlyoutExtent::fixed(160.0))
                        .with_exclusive_group(GROUP_SIDE);
                    ui.flyout_simple(FLYOUT_B_KEY, desc_b, |body| {
                        body.text_wrapped(31_002, "Panel B", 13.0, 500);
                    });
                }
            }
            FlyoutTestMode::NonOverlappingSiblings => {
                let desc_a = FlyoutDesc::floating(Vec2::new(20.0, 100.0), 220.0)
                    .with_height(FlyoutExtent::fixed(180.0));
                let desc_b = FlyoutDesc::floating(Vec2::new(460.0, 100.0), 220.0)
                    .with_height(FlyoutExtent::fixed(180.0));
                ui.flyout_simple(FLYOUT_A_KEY, desc_a, |body| {
                    body.text_wrapped(32_001, "Left Flyout", 13.0, 500);
                });
                ui.flyout_simple(FLYOUT_B_KEY, desc_b, |body| {
                    body.text_wrapped(32_002, "Right Flyout", 13.0, 500);
                });
            }
            FlyoutTestMode::OverlappingSiblings => {
                let desc_a = FlyoutDesc::floating(Vec2::new(100.0, 100.0), 240.0)
                    .with_height(FlyoutExtent::fixed(180.0));
                let desc_b = FlyoutDesc::floating(Vec2::new(200.0, 140.0), 240.0)
                    .with_height(FlyoutExtent::fixed(180.0));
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
                    let desc = FlyoutDesc::floating(rect.origin, rect.width())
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
                        Rect::new(220.0, 200.0, 240.0, 160.0),
                        "Tier 4 Degraded",
                    ),
                ];
                for (idx, (key, parent, rect, label)) in chain.into_iter().enumerate() {
                    let mut desc = FlyoutDesc::floating(rect.origin, rect.width())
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
                let desc = FlyoutDesc::floating(Vec2::new(80.0, 80.0), 260.0)
                    .with_height(FlyoutExtent::fixed(180.0))
                    .with_prefer_native_popup(true);
                ui.flyout_simple(FLYOUT_A_KEY, desc, |body| {
                    body.text_wrapped(36_001, "Native Popup Host", 13.0, 500);
                });
            }
            FlyoutTestMode::MaterialRoutingSingle {
                prefer_native_popup,
                dragging_or_resizing,
                surface_override,
            } => {
                let mut desc = FlyoutDesc::floating(Vec2::new(80.0, 80.0), 260.0)
                    .with_height(FlyoutExtent::fixed(180.0))
                    .with_prefer_native_popup(prefer_native_popup)
                    .with_dragging_or_resizing(dragging_or_resizing);
                if let Some(override_val) = surface_override {
                    desc = desc.with_surface_override(override_val);
                }
                ui.flyout_simple(FLYOUT_A_KEY, desc, |body| {
                    body.text_wrapped(36_002, "Material Routing Probe", 13.0, 500);
                });
            }
            FlyoutTestMode::VirtualTenThousandList => {
                let desc = FlyoutDesc::floating(Vec2::new(60.0, 80.0), 320.0)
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
            FlyoutTestMode::AdaptiveAutoAxis => {
                let desc = FlyoutDesc::floating_at(Vec2::new(24.0, 24.0))
                    .with_sizing(
                        FlyoutSizing::default()
                            .with_width(FlyoutExtent::capped(140.0, 380.0))
                            .with_height(FlyoutExtent::auto(80.0)),
                    )
                    .with_padding(FlyoutPadding::Comfortable)
                    .with_scroll(
                        FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral)
                            .with_axis(state.adaptive_scroll_axis),
                    );
                ui.flyout(FLYOUT_A_KEY, desc, |slots| {
                    slots.header(|hdr| {
                        hdr.text_wrapped(36_001, "Adaptive Axis Flyout", 14.0, 600);
                    });
                    slots.body(|body| {
                        let count = state.long_items.max(1);
                        let item_w = state.adaptive_item_width.max(40.0);
                        let item_h = state.adaptive_item_height.max(20.0);
                        for idx in 0..count {
                            let row_desc = RawNodeDesc::container()
                                .width(Dim::px(item_w))
                                .height(Dim::px(item_h));
                            body.container(46_000 + idx as u64, row_desc, |_| {});
                        }
                    });
                });
            }
            FlyoutTestMode::StackedScrollablePair => {
                let bottom_desc = FlyoutDesc::floating(Vec2::new(80.0, 80.0), 260.0)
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

                let top_desc = FlyoutDesc::floating(Vec2::new(140.0, 120.0), 260.0)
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
            FlyoutTestMode::TwoColumnAdaptiveNone => {
                let desc = FlyoutDesc::anchored(ANCHOR_KEY, Placement::BottomStart)
                    .with_width(FlyoutExtent::fixed(520.0))
                    .with_height(FlyoutExtent::auto(80.0))
                    .with_padding(FlyoutPadding::None)
                    .with_scroll(FlyoutScrollBody::None);
                ui.flyout(FLYOUT_A_KEY, desc, |slots| {
                    slots.body(|body| {
                        let mut row_desc =
                            RawNodeDesc::container().row().width(Dim::percent(100.0));
                        row_desc.flex_grow = 1.0;
                        row_desc.flex_shrink = 1.0;
                        row_desc.min_height = Dim::px(0.0);

                        let row_node = body.container(TWO_COL_ROW_KEY, row_desc, |row| {
                            let mut left_desc =
                                RawNodeDesc::container().column().width(Dim::px(160.0));
                            left_desc.flex_shrink = 0.0;
                            let left_node = row.container(TWO_COL_LEFT_KEY, left_desc, |left| {
                                for idx in 0..4u64 {
                                    let nav_desc = RawNodeDesc::container()
                                        .width(Dim::percent(100.0))
                                        .height(Dim::px(40.0));
                                    left.container(72_000 + idx, nav_desc, |_| {});
                                }
                            });
                            state.two_col_left_node.set(Some(left_node));

                            row.scroll_view(
                                TWO_COL_RIGHT_SCROLL_KEY,
                                ScrollViewConfig::vertical()
                                    .adaptive(true)
                                    .persistence(ScrollPersistence::Ephemeral),
                                |content| {
                                    let count = state.long_items.max(1) as u64;
                                    for idx in 0..count {
                                        let item_desc = RawNodeDesc::container()
                                            .width(Dim::percent(100.0))
                                            .height(Dim::px(36.0));
                                        content.container(73_000 + idx, item_desc, |_| {});
                                    }
                                },
                            );
                        });
                        state.two_col_row_node.set(Some(row_node));
                    });
                });
            }
            FlyoutTestMode::HorizontalAnchoredShrink { wrapped_text } => {
                let desc = FlyoutDesc::anchored(ANCHOR_KEY, state.side_placement)
                    .with_sizing(
                        FlyoutSizing::default()
                            .with_width(FlyoutExtent::capped(120.0, 420.0))
                            .with_height(FlyoutExtent::auto(60.0)),
                    )
                    .with_padding(FlyoutPadding::Comfortable)
                    .with_scroll(
                        FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral)
                            .with_axis(state.adaptive_scroll_axis),
                    );
                ui.flyout(FLYOUT_A_KEY, desc, |slots| {
                    slots.header(|hdr| {
                        hdr.text_wrapped(39_001, "Side Anchored Flyout", 14.0, 600);
                    });
                    slots.body(|body| {
                        if wrapped_text {
                            let node = body.text_primary_wrap(
                                39_002,
                                "Long wrapped paragraph content inside an anchored side flyout that must reflow onto multiple lines when horizontally constrained",
                                unbound_text::TextStyle::sized(13.0),
                            );
                            state.side_text_probe_node.set(Some(node));
                        } else {
                            let count = state.long_items.max(1);
                            let item_w = state.adaptive_item_width.max(40.0);
                            let item_h = state.adaptive_item_height.max(20.0);
                            for idx in 0..count {
                                let row_desc = RawNodeDesc::container()
                                    .width(Dim::px(item_w))
                                    .height(Dim::px(item_h));
                                body.container(74_000 + idx as u64, row_desc, |_| {});
                            }
                        }
                    });
                });
            }
        }
    }
}

#[test]
fn single_frame_anchored_flyout_fast_path_has_zero_subtree_relayout() {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 600.0));
    runtime.state_mut().mode = FlyoutTestMode::SingleAnchored;
    runtime.state_mut().long_items = 2;
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    assert_eq!(runtime.flyout_subtree_relayout_count(), 0);
    let entry = runtime
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("flyout entry registered");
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

    assert!(header_rect.origin.y >= clamped_bounds.origin.y - 0.5);
    assert!(header_rect.max().y <= body_scroll.viewport.origin.y + 1.0);
    assert!(body_scroll.viewport.max().y <= footer_rect.origin.y + 1.0);
    assert!(footer_rect.max().y <= clamped_bounds.max().y + 0.5);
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
    assert!(
        emitted_initial > 0 && emitted_initial <= 16,
        "expected bounded visible rows for 10,000-item list, got {emitted_initial}"
    );
    assert!(
        runtime.scene().primitives.len() < 256,
        "emitted primitives {} must stay O(visible_slots) for 10,000 rows",
        runtime.scene().primitives.len()
    );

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

    runtime.state_mut().mode = FlyoutTestMode::NativePopupSingle;
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.last_frame_split_z_tiers(), 1);
    assert_eq!(runtime.scene().backdrops.len(), 1);
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.last_frame_split_z_tiers(), 1);
    assert_eq!(runtime.scene().backdrops.len(), 1);

    let _ = runtime.set_native_popup_detached_render(FLYOUT_A_KEY, true);
    assert!(runtime.is_native_popup_detached_render(FLYOUT_A_KEY));
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.last_frame_split_z_tiers(), 0);
    assert!(runtime.scene().backdrops.is_empty());

    let _ = runtime.set_native_popup_detached_render(FLYOUT_A_KEY, false);
    assert!(!runtime.is_native_popup_detached_render(FLYOUT_A_KEY));
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.last_frame_split_z_tiers(), 1);
    assert_eq!(runtime.scene().backdrops.len(), 1);
}

#[test]
fn flyout_material_routing_covers_drag_resize_and_explicit_override_precedence() {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(1280.0, 720.0));
    runtime
        .context_mut()
        .set_surface_style(SurfaceStyle::Acrylic);

    runtime.state_mut().mode = FlyoutTestMode::MaterialRoutingSingle {
        prefer_native_popup: false,
        dragging_or_resizing: true,
        surface_override: None,
    };
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.last_frame_split_z_tiers(), 0);
    assert!(runtime.scene().backdrops.is_empty());

    runtime.state_mut().mode = FlyoutTestMode::MaterialRoutingSingle {
        prefer_native_popup: true,
        dragging_or_resizing: false,
        surface_override: None,
    };
    runtime.set_viewport_resizing(true);
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.last_frame_split_z_tiers(), 0);
    assert!(runtime.scene().backdrops.is_empty());

    runtime.set_viewport_resizing(false);
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.last_frame_split_z_tiers(), 1);
    assert_eq!(runtime.scene().backdrops.len(), 1);

    runtime.state_mut().mode = FlyoutTestMode::MaterialRoutingSingle {
        prefer_native_popup: true,
        dragging_or_resizing: true,
        surface_override: Some(SurfaceOverride::Style(SurfaceStyle::Acrylic)),
    };
    let _ = runtime.set_native_popup_detached_render(FLYOUT_A_KEY, true);
    runtime.set_viewport_resizing(true);
    runtime.invalidate();
    let _ = runtime.frame(0.016);
    assert_eq!(runtime.last_frame_split_z_tiers(), 1);
    assert_eq!(runtime.scene().backdrops.len(), 1);

    let _ = runtime.set_native_popup_detached_render(FLYOUT_A_KEY, false);
    runtime.set_viewport_resizing(false);
    runtime.state_mut().mode = FlyoutTestMode::MaterialRoutingSingle {
        prefer_native_popup: false,
        dragging_or_resizing: false,
        surface_override: Some(SurfaceOverride::Style(SurfaceStyle::Solid)),
    };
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

    for frame in 0..100u64 {
        let width = if frame % 2 == 0 { 199.0 } else { 201.0 };
        let cfg = AvoidanceLayoutConfig::new(Rect::new(0.0, 0.0, width, 400.0));
        let out = session.solve(
            core::slice::from_ref(&item),
            &cfg,
            frame * 16,
            0.016,
            unbound_app::MotionPolicy::normal(),
        );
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
    let out = session.solve(
        &[chrome, popup],
        &cfg,
        1_000,
        0.016,
        unbound_app::MotionPolicy::normal(),
    );
    let solved_chrome = out.solution.get(10).expect("chrome item");
    let solved_popup = out.solution.get(20).expect("popup item");

    assert_eq!(solved_chrome.resolved_rect, chrome_rect);
    assert_eq!(solved_chrome.offset, Vec2::ZERO);
    assert!(!solved_chrome.displaced);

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

#[test]
fn adaptive_auto_flyout_both_axis_shrinks_without_scrollbars_and_activates_per_overflow_axis() {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 600.0));
    runtime.state_mut().mode = FlyoutTestMode::AdaptiveAutoAxis;
    runtime.state_mut().adaptive_scroll_axis = ScrollAxis::Both;
    runtime.state_mut().long_items = 2;
    runtime.state_mut().adaptive_item_width = 160.0;
    runtime.state_mut().adaptive_item_height = 28.0;
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let short_bounds = runtime
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("short flyout entry")
        .bounds;
    assert!(
        short_bounds.width() < 260.0,
        "expected narrow auto flyout to shrink tightly, got width={}",
        short_bounds.width()
    );
    assert!(
        short_bounds.height() < 200.0,
        "expected short auto flyout to shrink tightly, got height={}",
        short_bounds.height()
    );

    let short_scroll = runtime
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("flyout scroll area")
        .clone();
    assert_eq!(short_scroll.axis, ScrollAxis::Both);
    assert!(
        short_scroll.content_size.x <= short_scroll.viewport.width() + 0.5,
        "unexpected horizontal overflow for narrow content: content={} viewport={}",
        short_scroll.content_size.x,
        short_scroll.viewport.width()
    );
    assert!(
        short_scroll.content_size.y <= short_scroll.viewport.height() + 0.5,
        "unexpected vertical overflow for short content: content={} viewport={}",
        short_scroll.content_size.y,
        short_scroll.viewport.height()
    );
    assert!(
        runtime
            .scrollbar_thumb_rect(short_scroll.id, ScrollbarAxis::Vertical)
            .is_none(),
        "short content must not render vertical scrollbar thumb"
    );
    assert!(
        runtime
            .scrollbar_thumb_rect(short_scroll.id, ScrollbarAxis::Horizontal)
            .is_none(),
        "narrow content must not render horizontal scrollbar thumb"
    );

    let mut tall_rt = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 320.0));
    tall_rt.state_mut().mode = FlyoutTestMode::AdaptiveAutoAxis;
    tall_rt.state_mut().adaptive_scroll_axis = ScrollAxis::Both;
    tall_rt.state_mut().long_items = 20;
    tall_rt.state_mut().adaptive_item_width = 160.0;
    tall_rt.state_mut().adaptive_item_height = 32.0;
    tall_rt.invalidate();
    let _ = tall_rt.frame(0.016);

    let tall_bounds = tall_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("tall flyout entry")
        .bounds;
    assert!(
        tall_bounds.height() <= 304.5,
        "tall flyout height {} must clamp to safe viewport (<= 304)",
        tall_bounds.height()
    );
    let tall_scroll = tall_rt
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("tall scroll area")
        .clone();
    assert_eq!(tall_scroll.axis, ScrollAxis::Both);
    assert!(
        tall_scroll.content_size.y > tall_scroll.viewport.height() + 10.0,
        "expected vertical overflow: content={} viewport={}",
        tall_scroll.content_size.y,
        tall_scroll.viewport.height()
    );
    assert!(
        tall_scroll.content_size.x <= tall_scroll.viewport.width() + 0.5,
        "expected no horizontal overflow for narrow tall list: content={} viewport={}",
        tall_scroll.content_size.x,
        tall_scroll.viewport.width()
    );
    assert!(
        tall_rt
            .scrollbar_thumb_rect(tall_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "tall overflow must activate vertical scrollbar thumb"
    );
    assert!(
        tall_rt
            .scrollbar_thumb_rect(tall_scroll.id, ScrollbarAxis::Horizontal)
            .is_none(),
        "narrow tall overflow must not activate horizontal scrollbar thumb"
    );

    let mut wide_rt = AppRuntime::new(FlyoutTestApp, Vec2::new(260.0, 500.0));
    wide_rt.state_mut().mode = FlyoutTestMode::AdaptiveAutoAxis;
    wide_rt.state_mut().adaptive_scroll_axis = ScrollAxis::Both;
    wide_rt.state_mut().long_items = 2;
    wide_rt.state_mut().adaptive_item_width = 520.0;
    wide_rt.state_mut().adaptive_item_height = 28.0;
    wide_rt.invalidate();
    let _ = wide_rt.frame(0.016);

    let wide_bounds = wide_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("wide flyout entry")
        .bounds;
    assert!(
        wide_bounds.width() <= 244.5,
        "wide flyout width {} must clamp to narrow safe viewport (<= 244)",
        wide_bounds.width()
    );
    let wide_scroll = wide_rt
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("wide scroll area")
        .clone();
    assert_eq!(wide_scroll.axis, ScrollAxis::Both);
    assert!(
        wide_scroll.content_size.x >= 520.0,
        "wide content must expand naturally (>= 520) without truncation, got {}",
        wide_scroll.content_size.x
    );
    assert!(
        wide_scroll.content_size.x > wide_scroll.viewport.width() + 10.0,
        "expected horizontal overflow: content={} viewport={}",
        wide_scroll.content_size.x,
        wide_scroll.viewport.width()
    );
    assert!(
        wide_scroll.content_size.y <= wide_scroll.viewport.height() + 0.5,
        "expected no vertical overflow for short wide list: content={} viewport={}",
        wide_scroll.content_size.y,
        wide_scroll.viewport.height()
    );
    assert!(
        wide_rt
            .scrollbar_thumb_rect(wide_scroll.id, ScrollbarAxis::Horizontal)
            .is_some(),
        "wide overflow must activate horizontal scrollbar thumb"
    );
    assert!(
        wide_rt
            .scrollbar_thumb_rect(wide_scroll.id, ScrollbarAxis::Vertical)
            .is_none(),
        "short wide overflow must not activate vertical scrollbar thumb"
    );

    let mut both_rt = AppRuntime::new(FlyoutTestApp, Vec2::new(260.0, 240.0));
    both_rt.state_mut().mode = FlyoutTestMode::AdaptiveAutoAxis;
    both_rt.state_mut().adaptive_scroll_axis = ScrollAxis::Both;
    both_rt.state_mut().long_items = 18;
    both_rt.state_mut().adaptive_item_width = 520.0;
    both_rt.state_mut().adaptive_item_height = 32.0;
    both_rt.invalidate();
    let _ = both_rt.frame(0.016);

    let both_bounds = both_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("both overflow flyout entry")
        .bounds;
    assert!(both_bounds.width() <= 244.5);
    assert!(both_bounds.height() <= 224.5);
    let both_scroll = both_rt
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("both scroll area")
        .clone();
    assert_eq!(both_scroll.axis, ScrollAxis::Both);
    assert!(both_scroll.content_size.x >= 520.0);
    assert!(both_scroll.content_size.x > both_scroll.viewport.width() + 10.0);
    assert!(both_scroll.content_size.y > both_scroll.viewport.height() + 10.0);
    assert!(
        both_rt
            .scrollbar_thumb_rect(both_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "both overflow must activate vertical scrollbar thumb"
    );
    assert!(
        both_rt
            .scrollbar_thumb_rect(both_scroll.id, ScrollbarAxis::Horizontal)
            .is_some(),
        "both overflow must activate horizontal scrollbar thumb"
    );
}

#[test]
fn adaptive_auto_flyout_horizontal_only_axis_propagates_and_activates_horizontal_scrollbar() {
    let mut runtime = AppRuntime::new(FlyoutTestApp, Vec2::new(260.0, 400.0));
    runtime.state_mut().mode = FlyoutTestMode::AdaptiveAutoAxis;
    runtime.state_mut().adaptive_scroll_axis = ScrollAxis::Horizontal;
    runtime.state_mut().long_items = 2;
    runtime.state_mut().adaptive_item_width = 480.0;
    runtime.state_mut().adaptive_item_height = 28.0;
    runtime.invalidate();
    let _ = runtime.frame(0.016);

    let scroll = runtime
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("horizontal scroll area")
        .clone();
    assert_eq!(scroll.axis, ScrollAxis::Horizontal);
    assert!(scroll.content_size.x >= 480.0);
    assert!(scroll.content_size.x > scroll.viewport.width() + 10.0);
    assert!(
        runtime
            .scrollbar_thumb_rect(scroll.id, ScrollbarAxis::Horizontal)
            .is_some(),
        "horizontal-only flyout must activate horizontal scrollbar thumb"
    );
    assert!(
        runtime
            .scrollbar_thumb_rect(scroll.id, ScrollbarAxis::Vertical)
            .is_none(),
        "horizontal-only flyout must not activate vertical scrollbar thumb"
    );
}

#[test]
fn two_column_flyout_scroll_none_with_adaptive_scroll_view_expands_then_clamps_in_two_passes() {
    let mut ample_rt = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 700.0));
    ample_rt.state_mut().mode = FlyoutTestMode::TwoColumnAdaptiveNone;
    ample_rt.state_mut().long_items = 12;
    ample_rt.invalidate();
    let _ = ample_rt.frame(0.016);

    assert_eq!(
        ample_rt.flyout_subtree_relayout_count(),
        0,
        "ample viewport must complete two-column adaptive layout in Pass 1 without subtree relayout"
    );

    let ample_flyout_bounds = ample_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("ample two-column flyout entry")
        .bounds;
    let ample_row_node = ample_rt
        .state()
        .two_col_row_node
        .get()
        .expect("ample two-col row node");
    let ample_left_node = ample_rt
        .state()
        .two_col_left_node
        .get()
        .expect("ample two-col left node");
    let ample_row_rect = ample_rt
        .world()
        .get(ample_row_node)
        .expect("ample row in world")
        .world_rect;
    let ample_left_rect = ample_rt
        .world()
        .get(ample_left_node)
        .expect("ample left in world")
        .world_rect;

    let expected_natural_h = 12.0 * 36.0;
    assert!(
        ample_row_rect.height() >= expected_natural_h - 0.5,
        "two-column row should expand to max(left=160, right={expected_natural_h}), got {}",
        ample_row_rect.height()
    );
    assert!(
        ample_flyout_bounds.height() >= expected_natural_h - 0.5,
        "flyout root should expand to natural height >= {expected_natural_h}, got {}",
        ample_flyout_bounds.height()
    );
    assert!(
        ample_left_rect.width() >= 159.5,
        "left nav column must preserve fixed width 160px, got {}",
        ample_left_rect.width()
    );

    let ample_scroll = ample_rt
        .scroll_areas()
        .iter()
        .find(|area| area.id == TWO_COL_RIGHT_SCROLL_KEY)
        .expect("right adaptive scroll area in ample viewport")
        .clone();
    assert!(
        ample_scroll.content_size.y <= ample_scroll.viewport.height() + 0.5,
        "right column must not overflow in ample viewport: content={} viewport={}",
        ample_scroll.content_size.y,
        ample_scroll.viewport.height()
    );
    assert!(
        ample_rt
            .scrollbar_thumb_rect(ample_scroll.id, ScrollbarAxis::Vertical)
            .is_none(),
        "right column must not activate vertical scrollbar in ample viewport"
    );

    let mut tight_rt = AppRuntime::new(FlyoutTestApp, Vec2::new(800.0, 320.0));
    tight_rt.state_mut().mode = FlyoutTestMode::TwoColumnAdaptiveNone;
    tight_rt.state_mut().long_items = 12;
    tight_rt.invalidate();
    let _ = tight_rt.frame(0.016);

    assert_eq!(
        tight_rt.flyout_subtree_relayout_count(),
        1,
        "constrained viewport must trigger exactly 1 Pass-2 flyout subtree relayout"
    );

    let tight_flyout_bounds = tight_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("tight two-column flyout entry")
        .bounds;
    assert!(
        tight_flyout_bounds.height() < expected_natural_h - 40.0,
        "constrained flyout height {} must clamp well below natural height {expected_natural_h}",
        tight_flyout_bounds.height()
    );
    assert!(
        tight_flyout_bounds.max().y <= 312.5,
        "constrained flyout bottom {} must stay within viewport safe margin",
        tight_flyout_bounds.max().y
    );

    let tight_left_node = tight_rt
        .state()
        .two_col_left_node
        .get()
        .expect("tight two-col left node");
    let tight_left_rect = tight_rt
        .world()
        .get(tight_left_node)
        .expect("tight left in world")
        .world_rect;
    assert!(
        tight_left_rect.width() >= 159.5,
        "left nav column width must not collapse under tight viewport, got {}",
        tight_left_rect.width()
    );
    assert!(
        tight_left_rect.height() >= 159.5,
        "left nav column height must not collapse under tight viewport, got {}",
        tight_left_rect.height()
    );

    let tight_scroll = tight_rt
        .scroll_areas()
        .iter()
        .find(|area| area.id == TWO_COL_RIGHT_SCROLL_KEY)
        .expect("right adaptive scroll area in tight viewport")
        .clone();
    assert!(
        tight_scroll.content_size.y > tight_scroll.viewport.height() + 10.0,
        "right column must overflow and become scrollable under tight viewport: content={} viewport={}",
        tight_scroll.content_size.y,
        tight_scroll.viewport.height()
    );
    assert!(
        tight_rt
            .scrollbar_thumb_rect(tight_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "right column must activate vertical scrollbar thumb under tight viewport"
    );
}

#[test]
fn anchored_side_flyout_horizontal_shrink_relayouts_once_and_wraps_vertical_text() {
    let mut ample_rt = AppRuntime::new(FlyoutTestApp, Vec2::new(900.0, 500.0));
    ample_rt.state_mut().mode = FlyoutTestMode::HorizontalAnchoredShrink { wrapped_text: true };
    ample_rt.state_mut().side_anchor_rect = Some(Rect::new(40.0, 60.0, 40.0, 32.0));
    ample_rt.state_mut().side_placement = Placement::RightStart;
    ample_rt.state_mut().adaptive_scroll_axis = ScrollAxis::Vertical;
    ample_rt.invalidate();
    let _ = ample_rt.frame(0.016);

    assert_eq!(ample_rt.flyout_subtree_relayout_count(), 0);
    let ample_bounds = ample_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("ample side flyout entry")
        .bounds;
    let ample_text_node = ample_rt
        .state()
        .side_text_probe_node
        .get()
        .expect("ample text probe node");
    let ample_text_rect = ample_rt
        .world()
        .get(ample_text_node)
        .expect("ample text in world")
        .world_rect;

    let mut tight_rt = AppRuntime::new(FlyoutTestApp, Vec2::new(400.0, 500.0));
    tight_rt.state_mut().mode = FlyoutTestMode::HorizontalAnchoredShrink { wrapped_text: true };
    tight_rt.state_mut().side_anchor_rect = Some(Rect::new(120.0, 60.0, 40.0, 32.0));
    tight_rt.state_mut().side_placement = Placement::RightStart;
    tight_rt.state_mut().adaptive_scroll_axis = ScrollAxis::Vertical;
    tight_rt.invalidate();
    let _ = tight_rt.frame(0.016);

    assert_eq!(
        tight_rt.flyout_subtree_relayout_count(),
        1,
        "horizontal shrink on RightStart flyout must trigger exactly 1 local subtree relayout"
    );
    let tight_bounds = tight_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("tight side flyout entry")
        .bounds;
    assert!(
        tight_bounds.width() < ample_bounds.width() - 40.0,
        "tight side flyout width {} must shrink below ample width {}",
        tight_bounds.width(),
        ample_bounds.width()
    );
    assert!(
        tight_bounds.origin.x >= 163.5 && tight_bounds.max().x <= 392.5,
        "tight RightStart flyout {:?} must remain anchored on right within safe viewport",
        tight_bounds
    );

    let tight_text_node = tight_rt
        .state()
        .side_text_probe_node
        .get()
        .expect("tight text probe node");
    let tight_text_rect = tight_rt
        .world()
        .get(tight_text_node)
        .expect("tight text in world")
        .world_rect;
    assert!(
        tight_text_rect.width() <= tight_bounds.width() + 0.5,
        "wrapped text width {} must stay inside shrunk flyout width {}",
        tight_text_rect.width(),
        tight_bounds.width()
    );
    assert!(
        tight_text_rect.height() > ample_text_rect.height() + 1.0,
        "wrapped text height {} must grow when horizontally shrunk (ample={})",
        tight_text_rect.height(),
        ample_text_rect.height()
    );

    let scroll = tight_rt
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("vertical scroll area on side flyout")
        .clone();
    assert_eq!(scroll.axis, ScrollAxis::Vertical);
    assert!(
        tight_rt
            .scrollbar_thumb_rect(scroll.id, ScrollbarAxis::Horizontal)
            .is_none(),
        "default Vertical axis must not activate horizontal scrollbar thumb"
    );
}

#[test]
fn anchored_side_flyout_horizontal_shrink_honors_explicit_horizontal_and_both_scroll_axes() {
    let mut horiz_rt = AppRuntime::new(FlyoutTestApp, Vec2::new(400.0, 420.0));
    horiz_rt.state_mut().mode = FlyoutTestMode::HorizontalAnchoredShrink {
        wrapped_text: false,
    };
    horiz_rt.state_mut().side_anchor_rect = Some(Rect::new(236.0, 60.0, 40.0, 32.0));
    horiz_rt.state_mut().side_placement = Placement::LeftStart;
    horiz_rt.state_mut().adaptive_scroll_axis = ScrollAxis::Horizontal;
    horiz_rt.state_mut().long_items = 2;
    horiz_rt.state_mut().adaptive_item_width = 520.0;
    horiz_rt.state_mut().adaptive_item_height = 28.0;
    horiz_rt.invalidate();
    let _ = horiz_rt.frame(0.016);

    assert_eq!(
        horiz_rt.flyout_subtree_relayout_count(),
        1,
        "horizontal shrink on LeftStart flyout must trigger exactly 1 local subtree relayout"
    );
    let horiz_bounds = horiz_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("horizontal LeftStart flyout entry")
        .bounds;
    assert!(
        horiz_bounds.origin.x >= 7.5 && horiz_bounds.max().x <= 232.5,
        "LeftStart flyout {:?} must stay on left side inside safe viewport",
        horiz_bounds
    );
    assert!(horiz_bounds.width() <= 225.0);

    let horiz_scroll = horiz_rt
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("explicit Horizontal scroll area")
        .clone();
    assert_eq!(horiz_scroll.axis, ScrollAxis::Horizontal);
    assert!(horiz_scroll.content_size.x >= 520.0);
    assert!(
        horiz_rt
            .scrollbar_thumb_rect(horiz_scroll.id, ScrollbarAxis::Horizontal)
            .is_some(),
        "explicit Horizontal axis must activate horizontal scrollbar thumb"
    );
    assert!(
        horiz_rt
            .scrollbar_thumb_rect(horiz_scroll.id, ScrollbarAxis::Vertical)
            .is_none(),
        "explicit Horizontal axis must not activate vertical scrollbar thumb"
    );

    let mut both_rt = AppRuntime::new(FlyoutTestApp, Vec2::new(400.0, 260.0));
    both_rt.state_mut().mode = FlyoutTestMode::HorizontalAnchoredShrink {
        wrapped_text: false,
    };
    both_rt.state_mut().side_anchor_rect = Some(Rect::new(120.0, 40.0, 40.0, 32.0));
    both_rt.state_mut().side_placement = Placement::RightStart;
    both_rt.state_mut().adaptive_scroll_axis = ScrollAxis::Both;
    both_rt.state_mut().long_items = 16;
    both_rt.state_mut().adaptive_item_width = 520.0;
    both_rt.state_mut().adaptive_item_height = 32.0;
    both_rt.invalidate();
    let _ = both_rt.frame(0.016);

    assert_eq!(
        both_rt.flyout_subtree_relayout_count(),
        1,
        "bidirectional shrink on RightStart flyout must trigger exactly 1 local subtree relayout"
    );
    let both_bounds = both_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_A_KEY)
        .expect("both-axis RightStart flyout entry")
        .bounds;
    assert!(both_bounds.origin.x >= 163.5 && both_bounds.max().x <= 392.5);
    assert!(both_bounds.max().y <= 252.5);

    let both_scroll = both_rt
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("explicit Both scroll area")
        .clone();
    assert_eq!(both_scroll.axis, ScrollAxis::Both);
    assert!(both_scroll.content_size.x >= 520.0);
    assert!(both_scroll.content_size.y > both_scroll.viewport.height() + 10.0);
    assert!(
        both_rt
            .scrollbar_thumb_rect(both_scroll.id, ScrollbarAxis::Horizontal)
            .is_some(),
        "explicit Both axis must activate horizontal scrollbar thumb"
    );
    assert!(
        both_rt
            .scrollbar_thumb_rect(both_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "explicit Both axis must activate vertical scrollbar thumb"
    );
}

#[test]
fn native_popup_dismissed_suppresses_anchor_reopen_within_window() {
    use unbound_input::PointerButton;
    use unbound_widgets::ButtonDesc;

    const ROOT_KEY: u64 = 0x1391_0001;
    const ANCHOR_CONTAINER_KEY: u64 = 0x1391_0002;
    const ANCHOR_CHILD_BTN_KEY: u64 = 0x1391_0003;
    const OTHER_BTN_KEY: u64 = 0x1391_0004;
    const POPUP_KEY: u64 = 0x1391_0005;
    const POPUP_BODY_KEY: u64 = 0x1391_0006;

    #[derive(Default)]
    struct SuppressState {
        open: bool,
        anchor_clicks: usize,
        other_clicks: usize,
        native_dismissed: usize,
    }

    struct SuppressApp;

    impl Application for SuppressApp {
        type State = SuppressState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            SuppressState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click {
                    node: ANCHOR_CONTAINER_KEY | ANCHOR_CHILD_BTN_KEY,
                    ..
                } => {
                    state.anchor_clicks += 1;
                    state.open = !state.open;
                    EventOutcome::stopping(DirtyFlags::ALL)
                }
                AppEvent::Click {
                    node: OTHER_BTN_KEY,
                    ..
                } => {
                    state.other_clicks += 1;
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                AppEvent::NativePopupDismissed { id: POPUP_KEY } => {
                    state.native_dismissed += 1;
                    state.open = false;
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container().row().size(640.0, 400.0).gap(16.0),
                |row| {
                    row.container(
                        ANCHOR_CONTAINER_KEY,
                        RawNodeDesc::container()
                            .row()
                            .size(140.0, 36.0)
                            .flags(unbound_abi::NodeFlags::INTERACTIVE),
                        |anchor| {
                            anchor.button(
                                ANCHOR_CHILD_BTN_KEY,
                                ButtonDesc::new(Rect::new(0.0, 0.0, 90.0, 28.0), "Toggle"),
                            );
                        },
                    );
                    row.button(
                        OTHER_BTN_KEY,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 110.0, 36.0), "Other"),
                    );
                },
            );
            if state.open {
                ui.flyout_simple(
                    POPUP_KEY,
                    FlyoutDesc::anchored(ANCHOR_CONTAINER_KEY, Placement::BottomStart)
                        .with_sizing(FlyoutSizing::fixed(180.0, 90.0))
                        .with_prefer_native_popup(true),
                    |body| {
                        body.spacer(POPUP_BODY_KEY);
                    },
                );
            }
        }
    }

    let mut rt = AppRuntime::new(SuppressApp, Vec2::new(640.0, 400.0));
    rt.state_mut().open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert!(rt.overlays().stack().contains(POPUP_KEY));

    let anchor_rect = rt
        .widget_rect(ANCHOR_CONTAINER_KEY)
        .expect("anchor container rect");
    let child_rect = rt
        .widget_rect(ANCHOR_CHILD_BTN_KEY)
        .expect("anchor child button rect");
    let other_rect = rt.widget_rect(OTHER_BTN_KEY).expect("other button rect");
    let anchor_outer_pos = Vec2::new(anchor_rect.max().x - 8.0, anchor_rect.center().y);
    let child_pos = child_rect.center();
    let other_pos = other_rect.center();

    let _ = rt.notify_native_popup_dismissed(POPUP_KEY);
    let _ = rt.frame(0.08);
    assert!(!rt.state().open);
    let _ = rt.pointer_down(anchor_outer_pos, PointerButton::Left);
    let _ = rt.pointer_up(anchor_outer_pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.state().anchor_clicks,
        0,
        "click on anchor within 250ms after native popup dismissal must be absorbed"
    );
    assert!(!rt.state().open);

    rt.state_mut().open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert!(rt.overlays().stack().contains(POPUP_KEY));
    let _ = rt.notify_native_popup_dismissed(POPUP_KEY);
    let _ = rt.frame(0.10);
    let _ = rt.pointer_down(child_pos, PointerButton::Left);
    let _ = rt.pointer_up(child_pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.state().anchor_clicks,
        0,
        "click on anchor subtree child within 250ms after native popup dismissal must be absorbed"
    );
    assert!(!rt.state().open);

    rt.state_mut().open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert!(rt.overlays().stack().contains(POPUP_KEY));
    let _ = rt.notify_native_popup_dismissed(POPUP_KEY);
    let _ = rt.frame(0.05);
    let _ = rt.pointer_down(other_pos, PointerButton::Left);
    let _ = rt.pointer_up(other_pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.state().other_clicks,
        1,
        "unrelated control click within 250ms window must NOT be swallowed"
    );

    rt.state_mut().open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert!(rt.overlays().stack().contains(POPUP_KEY));
    let _ = rt.notify_native_popup_dismissed(POPUP_KEY);
    let _ = rt.frame(0.30);
    let _ = rt.pointer_down(child_pos, PointerButton::Left);
    let _ = rt.pointer_up(child_pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.state().anchor_clicks,
        1,
        "click on anchor after 250ms window must reopen flyout"
    );
    assert!(rt.state().open);
}

#[test]
fn flyout_header_with_close_and_header_bar_with_close_render_icon_only_and_dismiss() {
    use accesskit::Role;
    use unbound_input::PointerButton;
    use unbound_widgets::ButtonDesc;

    const ROOT_KEY: u64 = 0x1392_0001;
    const ANCHOR_KEY_LOCAL: u64 = 0x1392_0002;
    const FLYOUT_KEY: u64 = 0x1392_0003;
    const CLOSE_BTN_KEY: u64 = 0x1392_0004;
    const CUSTOM_LEFT_KEY: u64 = 0x1392_0005;
    const BODY_ITEM_KEY: u64 = 0x1392_0006;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum HeaderMode {
        WithClose,
        BarWithClose,
        Headerless,
    }

    struct HeaderCloseState {
        open: bool,
        mode: HeaderMode,
        close_clicks: usize,
    }

    struct HeaderCloseApp;

    impl Application for HeaderCloseApp {
        type State = HeaderCloseState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            HeaderCloseState {
                open: true,
                mode: HeaderMode::WithClose,
                close_clicks: 0,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click {
                    node: CLOSE_BTN_KEY,
                    ..
                } => {
                    state.close_clicks += 1;
                    state.open = false;
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container().column().size(640.0, 420.0),
                |col| {
                    col.button(
                        ANCHOR_KEY_LOCAL,
                        ButtonDesc::new(Rect::new(20.0, 20.0, 100.0, 32.0), "Open"),
                    );
                },
            );
            if state.open {
                let desc = FlyoutDesc::anchored(ANCHOR_KEY_LOCAL, Placement::BottomStart)
                    .with_sizing(FlyoutSizing::fixed(260.0, 180.0));
                match state.mode {
                    HeaderMode::WithClose => {
                        ui.flyout(FLYOUT_KEY, desc, |slots| {
                            slots.header_with_close("Filter Options", CLOSE_BTN_KEY);
                            slots.body(|body| {
                                body.text_primary(BODY_ITEM_KEY, "Body Item", 13.0, 400);
                            });
                        });
                    }
                    HeaderMode::BarWithClose => {
                        ui.flyout(FLYOUT_KEY, desc, |slots| {
                            slots.header_bar_with_close(
                                |left| {
                                    left.text_primary(CUSTOM_LEFT_KEY, "Custom Title", 14.0, 600);
                                },
                                CLOSE_BTN_KEY,
                            );
                            slots.body(|body| {
                                body.text_primary(BODY_ITEM_KEY, "Body Item", 13.0, 400);
                            });
                        });
                    }
                    HeaderMode::Headerless => {
                        ui.flyout_simple(FLYOUT_KEY, desc, |body| {
                            body.text_primary(BODY_ITEM_KEY, "Quick Action", 13.0, 400);
                        });
                    }
                }
            }
        }
    }

    let mut rt = AppRuntime::new(HeaderCloseApp, Vec2::new(640.0, 420.0));
    let _ = rt.frame(0.016);
    let close_rect = rt
        .widget_rect(CLOSE_BTN_KEY)
        .expect("header_with_close must mount close icon button");
    assert!(
        (close_rect.width() - 28.0).abs() <= 0.5 && (close_rect.height() - 28.0).abs() <= 0.5,
        "close icon button must match StandardModal 28x28 size, got {:?}",
        close_rect.size
    );
    let close_a11y = rt
        .semantics()
        .get(CLOSE_BTN_KEY)
        .expect("close icon button must expose a11y node");
    assert_eq!(close_a11y.role, Role::Button);
    assert_eq!(close_a11y.label, "Close");
    assert!(
        rt.semantics()
            .iter()
            .filter(|&(id, node)| id != CLOSE_BTN_KEY && node.label == "Close")
            .count()
            == 0,
        "header_with_close must not render visible 'Close' text label"
    );

    let click_pos = close_rect.center();
    let _ = rt.pointer_down(click_pos, PointerButton::Left);
    let _ = rt.pointer_up(click_pos, PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(rt.state().close_clicks, 1);
    assert!(!rt.state().open);
    assert!(!rt.overlays().stack().contains(FLYOUT_KEY));

    rt.state_mut().mode = HeaderMode::BarWithClose;
    rt.state_mut().open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    let bar_close_rect = rt
        .widget_rect(CLOSE_BTN_KEY)
        .expect("header_bar_with_close must mount close icon button");
    assert!(
        (bar_close_rect.width() - 28.0).abs() <= 0.5
            && (bar_close_rect.height() - 28.0).abs() <= 0.5
    );
    let _ = rt.pointer_down(bar_close_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(bar_close_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    assert_eq!(rt.state().close_clicks, 2);
    assert!(!rt.state().open);

    rt.state_mut().mode = HeaderMode::Headerless;
    rt.state_mut().open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert!(
        rt.widget_rect(CLOSE_BTN_KEY).is_none(),
        "headerless flyout must not render close button"
    );
    assert!(rt.semantics().get(CLOSE_BTN_KEY).is_none());
}

#[test]
fn non_modal_flyout_auto_focuses_on_open_degrades_escape_and_restores_trigger_focus() {
    use unbound_app::{AppKey, ImeUpdate, Modifiers};
    use unbound_widgets::overlay::OverlayKind;
    use unbound_widgets::{ButtonDesc, TextInputDesc};

    assert!(FlyoutDesc::anchored(1, Placement::BottomStart).auto_focus_on_open);
    assert!(
        FlyoutDesc::anchored(1, Placement::BottomStart)
            .with_kind(OverlayKind::Modal)
            .auto_focus_on_open
    );
    assert!(
        !FlyoutDesc::anchored(1, Placement::BottomStart)
            .with_kind(OverlayKind::Tooltip)
            .auto_focus_on_open
    );
    assert!(
        !FlyoutDesc::floating(Vec2::ZERO, 120.0)
            .with_kind(OverlayKind::WindowOverlay)
            .auto_focus_on_open
    );
    assert!(
        !FlyoutDesc::anchored(1, Placement::BottomStart)
            .with_auto_focus_on_open(false)
            .with_kind(OverlayKind::Modal)
            .auto_focus_on_open
    );
    assert!(
        FlyoutDesc::anchored(1, Placement::BottomStart)
            .with_kind(OverlayKind::Tooltip)
            .with_auto_focus_on_open(true)
            .auto_focus_on_open
    );

    const ROOT_KEY: u64 = 0x1393_0001;
    const TRIGGER_KEY: u64 = 0x1393_0002;
    const FLYOUT_KEY: u64 = 0x1393_0003;
    const CHILD_BTN_KEY: u64 = 0x1393_0004;
    const CHILD_INPUT_KEY: u64 = 0x1393_0005;
    const SPACER_KEY: u64 = 0x1393_0006;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum FocusCase {
        PopoverWithButton,
        PopoverEmpty,
        PopoverWithInput,
        Tooltip,
        WindowOverlay,
    }

    struct AutoFocusState {
        open: bool,
        case: FocusCase,
        dismissed: Vec<u64>,
    }

    struct AutoFocusApp;

    impl Application for AutoFocusApp {
        type State = AutoFocusState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            AutoFocusState {
                open: false,
                case: FocusCase::PopoverWithButton,
                dismissed: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::OverlayDismissed { node } = event {
                state.dismissed.push(node);
                if node == FLYOUT_KEY {
                    state.open = false;
                    return EventOutcome::new(DirtyFlags::ALL);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container().column().size(640.0, 420.0),
                |col| {
                    col.button(
                        TRIGGER_KEY,
                        ButtonDesc::new(Rect::new(20.0, 20.0, 100.0, 32.0), "Trigger"),
                    );
                },
            );
            if state.open {
                match state.case {
                    FocusCase::PopoverWithButton => {
                        ui.flyout_simple(
                            FLYOUT_KEY,
                            FlyoutDesc::anchored(TRIGGER_KEY, Placement::BottomStart)
                                .with_sizing(FlyoutSizing::fixed(200.0, 100.0)),
                            |body| {
                                body.button(
                                    CHILD_BTN_KEY,
                                    ButtonDesc::new(Rect::new(0.0, 0.0, 100.0, 32.0), "Apply"),
                                );
                            },
                        );
                    }
                    FocusCase::PopoverEmpty => {
                        ui.flyout_simple(
                            FLYOUT_KEY,
                            FlyoutDesc::anchored(TRIGGER_KEY, Placement::BottomStart)
                                .with_sizing(FlyoutSizing::fixed(200.0, 100.0)),
                            |body| {
                                body.spacer(SPACER_KEY);
                            },
                        );
                    }
                    FocusCase::PopoverWithInput => {
                        ui.flyout_simple(
                            FLYOUT_KEY,
                            FlyoutDesc::anchored(TRIGGER_KEY, Placement::BottomStart)
                                .with_sizing(FlyoutSizing::fixed(220.0, 100.0)),
                            |body| {
                                body.text_input(
                                    CHILD_INPUT_KEY,
                                    TextInputDesc::text("").placeholder("Search..."),
                                );
                            },
                        );
                    }
                    FocusCase::Tooltip => {
                        ui.flyout_simple(
                            FLYOUT_KEY,
                            FlyoutDesc::anchored(TRIGGER_KEY, Placement::BottomStart)
                                .with_kind(OverlayKind::Tooltip)
                                .with_sizing(FlyoutSizing::fixed(160.0, 48.0)),
                            |body| {
                                body.spacer(SPACER_KEY);
                            },
                        );
                    }
                    FocusCase::WindowOverlay => {
                        ui.flyout_simple(
                            FLYOUT_KEY,
                            FlyoutDesc::floating(Vec2::new(240.0, 240.0), 180.0)
                                .with_height(FlyoutExtent::fixed(80.0))
                                .with_kind(OverlayKind::WindowOverlay),
                            |body| {
                                body.button(
                                    CHILD_BTN_KEY,
                                    ButtonDesc::new(Rect::new(0.0, 0.0, 80.0, 28.0), "HUD"),
                                );
                            },
                        );
                    }
                }
            }
        }
    }

    let mut rt = AppRuntime::new(AutoFocusApp, Vec2::new(640.0, 420.0));
    let _ = rt.frame(0.016);

    rt.focus_node(Some(TRIGGER_KEY));
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_KEY));

    rt.state_mut().case = FocusCase::PopoverWithButton;
    rt.state_mut().open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.context().focused_raw(),
        Some(CHILD_BTN_KEY),
        "Popover must auto-focus its first focusable child on open"
    );

    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.016);
    assert!(consumed);
    assert!(!rt.state().open);
    assert_eq!(
        rt.context().focused_raw(),
        Some(TRIGGER_KEY),
        "Escape dismissal must restore focus to trigger button via ReturnFocusEntry"
    );

    rt.state_mut().case = FocusCase::PopoverEmpty;
    rt.state_mut().open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert_eq!(
        rt.context().focused_raw(),
        Some(FLYOUT_KEY),
        "Popover without focusable children must fall back to focusing flyout container itself"
    );
    let (_, consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.016);
    assert!(consumed);
    assert!(!rt.state().open);
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_KEY));

    rt.state_mut().case = FocusCase::PopoverWithInput;
    rt.state_mut().open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(CHILD_INPUT_KEY));

    let _ = rt.ime(ImeUpdate {
        enabled: true,
        preedit: "nihao".to_owned(),
        cursor_range: Some((0, 5)),
        commit: None,
        cancelled: false,
    });
    let _ = rt.frame(0.016);
    let (_, consumed_ime) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.016);
    assert!(consumed_ime);
    assert!(
        rt.state().open,
        "first Escape during IME preedit must cancel IME without closing Popover"
    );
    assert_eq!(rt.context().focused_raw(), Some(CHILD_INPUT_KEY));

    let (_, consumed_close) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.016);
    assert!(consumed_close);
    assert!(!rt.state().open, "second Escape must dismiss Popover");
    assert_eq!(rt.context().focused_raw(), Some(TRIGGER_KEY));

    for non_focusing_case in [FocusCase::Tooltip, FocusCase::WindowOverlay] {
        rt.state_mut().case = non_focusing_case;
        rt.state_mut().open = true;
        rt.invalidate();
        let _ = rt.frame(0.016);
        assert_eq!(
            rt.context().focused_raw(),
            Some(TRIGGER_KEY),
            "Tooltip/WindowOverlay must not steal focus on open"
        );
        rt.state_mut().open = false;
        rt.invalidate();
        let _ = rt.frame(0.016);
    }
}

#[test]
fn input_attached_dropdowns_and_non_stealing_flyout_preserve_input_focus() {
    use unbound_app::{AppKey, Modifiers};
    use unbound_widgets::{
        AddressBarDesc, AddressBarState, ButtonDesc, ComboItem, ComboboxDesc, SearchBoxDesc,
    };

    const ROOT_KEY: u64 = 0x1394_0001;
    const SEARCH_KEY: u64 = 0x1394_0002;
    const COMBO_KEY: u64 = 0x1394_0003;
    const ADDR_KEY: u64 = 0x1394_0004;
    const ATTACHED_FLYOUT_KEY: u64 = 0x1394_0005;
    const SUGGESTION_BTN_KEY: u64 = 0x1394_0006;

    struct InputAttachedState {
        attached_open: bool,
        addr_state: AddressBarState,
    }

    struct InputAttachedApp;

    impl Application for InputAttachedApp {
        type State = InputAttachedState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            InputAttachedState {
                attached_open: false,
                addr_state: AddressBarState::default(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::OverlayDismissed {
                node: ATTACHED_FLYOUT_KEY,
            } = event
            {
                state.attached_open = false;
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container()
                    .column()
                    .size(720.0, 480.0)
                    .gap(12.0),
                |col| {
                    col.search_box(
                        SEARCH_KEY,
                        SearchBoxDesc::new(Rect::new(0.0, 0.0, 260.0, 32.0))
                            .with_placeholder("Search items"),
                    );
                    col.combobox(
                        COMBO_KEY,
                        ComboboxDesc::new(
                            Rect::new(0.0, 0.0, 260.0, 32.0),
                            vec![ComboItem::new("a", "Alpha"), ComboItem::new("b", "Beta")],
                        ),
                    );
                    col.address_bar(
                        ADDR_KEY,
                        AddressBarDesc::new(
                            Rect::new(0.0, 0.0, 420.0, 32.0),
                            vec!["C:".to_owned(), "Projects".to_owned()],
                        ),
                        &state.addr_state,
                    );
                },
            );
            if state.attached_open {
                ui.flyout_simple(
                    ATTACHED_FLYOUT_KEY,
                    FlyoutDesc::anchored(SEARCH_KEY, Placement::BottomStart)
                        .with_sizing(FlyoutSizing::fixed(260.0, 120.0))
                        .with_auto_focus_on_open(false),
                    |body| {
                        body.button(
                            SUGGESTION_BTN_KEY,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 220.0, 28.0), "Suggestion 1"),
                        );
                    },
                );
            }
        }
    }

    let mut rt = AppRuntime::new(InputAttachedApp, Vec2::new(720.0, 480.0));
    let _ = rt.frame(0.016);

    rt.focus_node(Some(SEARCH_KEY));
    let _ = rt.text("rust");
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(SEARCH_KEY));

    rt.state_mut().attached_open = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert!(rt.overlays().stack().contains(ATTACHED_FLYOUT_KEY));
    assert_eq!(
        rt.context().focused_raw(),
        Some(SEARCH_KEY),
        "input-attached Popover with auto_focus_on_open(false) must not steal SearchBox focus"
    );

    let _ = rt.text(" ui");
    let _ = rt.frame(0.016);
    assert_eq!(rt.search_box_value(SEARCH_KEY).as_deref(), Some("rust ui"));

    let (_, consumed_clear) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.016);
    assert!(consumed_clear);
    assert_eq!(rt.search_box_value(SEARCH_KEY).as_deref(), Some(""));
    assert!(
        rt.state().attached_open,
        "first Escape must be consumed by non-empty SearchBox before dismissing attached Popover"
    );
    assert_eq!(rt.context().focused_raw(), Some(SEARCH_KEY));

    rt.focus_node(Some(COMBO_KEY));
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(COMBO_KEY));
    let (_, consumed_dismiss) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.016);
    assert!(consumed_dismiss);
    assert!(!rt.state().attached_open);
    assert_eq!(rt.context().focused_raw(), Some(SEARCH_KEY));

    rt.focus_node(Some(COMBO_KEY));
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(COMBO_KEY));

    rt.state_mut().addr_state.editing = true;
    rt.focus_node(Some(ADDR_KEY));
    rt.invalidate();
    let _ = rt.frame(0.016);
    assert_eq!(rt.context().focused_raw(), Some(ADDR_KEY));
}

#[test]
fn flyout_three_tier_viewport_height_contract() {
    const ROOT_KEY: u64 = 0x1575_0001;
    const ANCHOR_KEY_LOCAL: u64 = 0x1575_0002;
    const FLYOUT_KEY: u64 = 0x1575_0003;

    struct TierState {
        row_count: usize,
    }

    struct TierApp;
    impl Application for TierApp {
        type State = TierState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            TierState { row_count: 3 }
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0)),
                |_| {},
            );
            ui.container(
                ANCHOR_KEY_LOCAL,
                RawNodeDesc::container()
                    .absolute()
                    .bounds(40.0, 40.0, 120.0, 32.0),
                |_| {},
            );
            let desc = FlyoutDesc::anchored(ANCHOR_KEY_LOCAL, Placement::BottomStart)
                .with_sizing(FlyoutSizing::fixed_width_auto_height(280.0, 60.0))
                .with_padding(FlyoutPadding::Comfortable)
                .with_scroll(FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral));
            ui.flyout(FLYOUT_KEY, desc, |slots| {
                slots.body(|body| {
                    for idx in 0..state.row_count {
                        body.container(
                            0x1575_1000 + idx as u64,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(36.0)),
                            |_| {},
                        );
                    }
                });
            });
        }
    }

    let mut tall_rt = AppRuntime::new(TierApp, Vec2::new(1920.0, 1080.0));
    tall_rt.state_mut().row_count = 3;
    tall_rt.invalidate();
    let _ = tall_rt.frame(0.016);

    let short_bounds = tall_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_KEY)
        .expect("short flyout entry")
        .bounds;
    assert!(
        short_bounds.height() < 260.0,
        "short content in tall viewport must hug content tightly, got height={}",
        short_bounds.height()
    );
    let short_scroll = tall_rt
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("short flyout scroll area")
        .clone();
    assert!(
        short_scroll.content_size.y <= short_scroll.viewport.height() + 0.5,
        "short content must not overflow vertically: content={} viewport={}",
        short_scroll.content_size.y,
        short_scroll.viewport.height()
    );
    assert!(
        tall_rt
            .scrollbar_thumb_rect(short_scroll.id, ScrollbarAxis::Vertical)
            .is_none(),
        "short content must not activate vertical scrollbar thumb"
    );

    tall_rt.state_mut().row_count = 40;
    tall_rt.invalidate();
    let _ = tall_rt.frame(0.016);

    let long_tall_bounds = tall_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_KEY)
        .expect("long tall flyout entry")
        .bounds;
    assert!(
        long_tall_bounds.height() > 600.0,
        "long content in 1920x1080 must expand past 600dp, got height={}",
        long_tall_bounds.height()
    );
    assert!(
        long_tall_bounds.max().y <= 1080.0 - 8.0 + 0.5,
        "long flyout must stay within bottom safe margin, got max.y={}",
        long_tall_bounds.max().y
    );
    let long_tall_scroll = tall_rt
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("long tall flyout scroll area")
        .clone();
    assert!(
        long_tall_scroll.content_size.y > long_tall_scroll.viewport.height() + 1.0,
        "long content exceeding safe viewport must trigger vertical overflow"
    );
    assert!(
        tall_rt
            .scrollbar_thumb_rect(long_tall_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "long content exceeding safe viewport must activate vertical scrollbar thumb"
    );

    let mut short_rt = AppRuntime::new(TierApp, Vec2::new(1280.0, 360.0));
    short_rt.state_mut().row_count = 40;
    short_rt.invalidate();
    let _ = short_rt.frame(0.016);

    let long_short_bounds = short_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_KEY)
        .expect("long short flyout entry")
        .bounds;
    assert!(
        long_short_bounds.origin.y >= 8.0 - 0.5 && long_short_bounds.max().y <= 360.0 - 8.0 + 0.5,
        "short viewport flyout must stay inside safe margins, got {long_short_bounds:?}"
    );
    let long_short_scroll = short_rt
        .scroll_areas()
        .iter()
        .find(|area| area.scrollbar_host_rect.is_some())
        .expect("long short flyout scroll area")
        .clone();
    assert!(
        short_rt
            .scrollbar_thumb_rect(long_short_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "long content in short viewport must activate vertical scrollbar thumb"
    );
}

#[test]
fn flyout_floating_defaults_to_adaptive_height_without_silent_fixed_cap() {
    const FLYOUT_KEY: u64 = 0x1575_0011;

    struct FloatingAdaptiveState {
        rows: usize,
    }

    struct FloatingAdaptiveApp;
    impl Application for FloatingAdaptiveApp {
        type State = FloatingAdaptiveState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            FloatingAdaptiveState { rows: 2 }
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let desc = FlyoutDesc::floating(Vec2::new(40.0, 40.0), 280.0)
                .with_padding(FlyoutPadding::Comfortable)
                .with_scroll(FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral));
            ui.flyout(FLYOUT_KEY, desc, |slots| {
                slots.body(|body| {
                    for idx in 0..state.rows {
                        body.container(
                            0x1575_2000 + idx as u64,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(36.0)),
                            |_| {},
                        );
                    }
                });
            });
        }
    }

    let mut rt = AppRuntime::new(FloatingAdaptiveApp, Vec2::new(1920.0, 1080.0));
    rt.state_mut().rows = 2;
    rt.invalidate();
    let _ = rt.frame(0.016);
    let short_h = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_KEY)
        .expect("short floating entry")
        .bounds
        .height();
    assert!(
        short_h < 200.0,
        "floating flyout must hug short content, got {short_h}"
    );

    rt.state_mut().rows = 30;
    rt.invalidate();
    let _ = rt.frame(0.016);
    let tall_bounds = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_KEY)
        .expect("tall floating entry")
        .bounds;
    assert!(
        tall_bounds.height() > 600.0,
        "floating flyout must expand past 600dp in tall viewport, got {}",
        tall_bounds.height()
    );
    assert!(
        tall_bounds.max().y <= 1080.0 - 8.0 + 0.5,
        "floating flyout must respect viewport safe margin, got max.y={}",
        tall_bounds.max().y
    );
}

#[test]
fn flyout_body_virtual_first_frame_uses_safe_viewport_instead_of_360dp_cap() {
    const FLYOUT_KEY: u64 = 0x1575_0021;

    struct VirtualFirstFrameState {
        first_frame_visible_count: Cell<usize>,
    }

    struct VirtualFirstFrameApp;
    impl Application for VirtualFirstFrameApp {
        type State = VirtualFirstFrameState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            VirtualFirstFrameState {
                first_frame_visible_count: Cell::new(0),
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

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let desc = FlyoutDesc::floating(Vec2::new(40.0, 40.0), 320.0)
                .with_padding(FlyoutPadding::Compact)
                .with_scroll(FlyoutScrollBody::virtual_fixed_row(
                    32.0,
                    100,
                    ScrollPersistence::Ephemeral,
                ));
            ui.flyout(FLYOUT_KEY, desc, |slots| {
                slots.body_virtual(|body, window| {
                    state
                        .first_frame_visible_count
                        .set(window.end_visible.saturating_sub(window.first_visible));
                    for row_idx in window.first_visible..window.end_visible {
                        body.container(
                            0x1575_3000 + row_idx as u64,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(window.row_height)),
                            |_| {},
                        );
                    }
                });
            });
        }
    }

    let mut rt = AppRuntime::new(VirtualFirstFrameApp, Vec2::new(1920.0, 1080.0));
    let _ = rt.frame(0.016);
    let visible_rows = rt.state().first_frame_visible_count.get();
    assert!(
        visible_rows >= 25,
        "first-frame virtual window in 1920x1080 must follow safe viewport height instead of 360dp cap, got {visible_rows} rows"
    );
}

#[test]
fn flyout_anchored_exclusion_zone_has_no_double_safe_margin_subtraction() {
    const ANCHOR_KEY_LOCAL: u64 = 0x1575_0031;
    const FLYOUT_KEY: u64 = 0x1575_0032;

    struct ExclMarginState {
        top_bar: bool,
    }

    struct ExclMarginApp;
    impl Application for ExclMarginApp {
        type State = ExclMarginState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            ExclMarginState { top_bar: false }
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let (anchor_rect, placement) = if state.top_bar {
                ui.register_avoidance_exclusion_zone(
                    ExclusionZone::new(Rect::new(0.0, 0.0, 1280.0, 48.0)).with_gap(6.0),
                );
                (Rect::new(40.0, 650.0, 120.0, 32.0), Placement::TopStart)
            } else {
                ui.register_avoidance_exclusion_zone(
                    ExclusionZone::new(Rect::new(0.0, 660.0, 1280.0, 60.0)).with_gap(8.0),
                );
                (Rect::new(40.0, 40.0, 120.0, 32.0), Placement::BottomStart)
            };

            ui.container(
                ANCHOR_KEY_LOCAL,
                RawNodeDesc::container().absolute().bounds(
                    anchor_rect.origin.x,
                    anchor_rect.origin.y,
                    anchor_rect.width(),
                    anchor_rect.height(),
                ),
                |_| {},
            );

            let desc = FlyoutDesc::anchored(ANCHOR_KEY_LOCAL, placement)
                .with_sizing(FlyoutSizing::fixed_width_auto_height(260.0, 60.0))
                .with_safe_margin(8.0)
                .with_padding(FlyoutPadding::Comfortable)
                .with_scroll(FlyoutScrollBody::scrollable(ScrollPersistence::Ephemeral));
            ui.flyout(FLYOUT_KEY, desc, |slots| {
                slots.body(|body| {
                    for idx in 0..30u64 {
                        body.container(
                            0x1575_4000 + idx,
                            RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(36.0)),
                            |_| {},
                        );
                    }
                });
            });
        }
    }

    let mut rt = AppRuntime::new(ExclMarginApp, Vec2::new(1280.0, 720.0));
    rt.state_mut().top_bar = false;
    rt.invalidate();
    let _ = rt.frame(0.016);

    let bottom_bounds = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_KEY)
        .expect("bottom exclusion flyout entry")
        .bounds;
    assert!(
        (bottom_bounds.max().y - 652.0).abs() <= 1.0,
        "bottom exclusion edge must be 652.0 without double margin subtraction, got max.y={}",
        bottom_bounds.max().y
    );

    rt.state_mut().top_bar = true;
    rt.invalidate();
    let _ = rt.frame(0.016);

    let top_bounds = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == FLYOUT_KEY)
        .expect("top exclusion flyout entry")
        .bounds;
    assert!(
        (top_bounds.origin.y - 54.0).abs() <= 1.0,
        "top exclusion edge must be 54.0 without double margin subtraction, got origin.y={}",
        top_bounds.origin.y
    );
}
