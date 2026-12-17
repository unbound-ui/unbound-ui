//! 仅返回 `DirtyFlags::PAINT` 时声明式控件固有尺寸变化自动重排与纯重绘快路径无头回归测试。

use unbound_abi::{Align, Dim, Edges, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_text::TextStyle;
use unbound_theme::Token;
use unbound_widgets::{BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant};

/// 布局宽度断言允许的浮点误差上限（逻辑像素）。
const WIDTH_TOLERANCE_PX: f32 = 0.5;

const VIEWPORT_SIZE: Vec2 = Vec2::new(800.0, 600.0);

fn require_widget_rect<A: Application>(rt: &AppRuntime<A>, key: u64) -> Rect {
    let rect = rt.widget_rect(key);
    assert!(rect.is_some(), "widget rect for key {key:#x} must exist");
    rect.unwrap_or(Rect::ZERO)
}

fn click_widget<A: Application>(rt: &mut AppRuntime<A>, key: u64) {
    let rect = require_widget_rect(rt, key);
    let center = Vec2::new(
        rect.origin.x + rect.width() * 0.5,
        rect.origin.y + rect.height() * 0.5,
    );
    let _ = rt.pointer_down(center, PointerButton::Left);
    let _ = rt.pointer_up(center, PointerButton::Left);
    let _ = rt.frame(0.016);
}

fn assert_width_approx(actual: f32, expected: f32, label: &str) {
    assert!(
        (actual - expected).abs() < WIDTH_TOLERANCE_PX,
        "{label}: expected width {expected:.2}px (+/- {WIDTH_TOLERANCE_PX}px), got {actual:.2}px"
    );
}

// ---------------------------------------------------------------------------
// 场景 1：ButtonDesc 文案变长与变短（仅返回 DirtyFlags::PAINT）
// ---------------------------------------------------------------------------

const BTN_ROOT_KEY: u64 = 0x9180_0001;
const BTN_TOGGLE_KEY: u64 = 0x9180_0002;

struct ButtonToggleState {
    selected: bool,
}

struct ButtonToggleApp {
    initial_selected: bool,
}

impl Application for ButtonToggleApp {
    type State = ButtonToggleState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ButtonToggleState {
            selected: self.initial_selected,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if matches!(event, AppEvent::Click { node, .. } if node == BTN_TOGGLE_KEY) {
            state.selected = !state.selected;
            return EventOutcome::new(DirtyFlags::PAINT);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let label = if state.selected { "Selected" } else { "Select" };
        let variant = if state.selected {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        };
        view.container(
            BTN_ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .align(Align::FlexStart)
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .padding(Edges::all(24.0)),
            |root| {
                root.button(
                    BTN_TOGGLE_KEY,
                    ButtonDesc::new(Rect::ZERO, label)
                        .with_size(ButtonSize::Sm)
                        .with_variant(variant),
                );
            },
        );
    }
}

#[test]
fn paint_only_button_label_growth_and_shrink_updates_layout_width() {
    // 分别从头布局短文案与长文案，取得基准固有宽度。
    let mut short_baseline = AppRuntime::new(
        ButtonToggleApp {
            initial_selected: false,
        },
        VIEWPORT_SIZE,
    );
    let _ = short_baseline.frame(0.0);
    let expected_short_w = require_widget_rect(&short_baseline, BTN_TOGGLE_KEY).width();

    let mut long_baseline = AppRuntime::new(
        ButtonToggleApp {
            initial_selected: true,
        },
        VIEWPORT_SIZE,
    );
    let _ = long_baseline.frame(0.0);
    let expected_long_w = require_widget_rect(&long_baseline, BTN_TOGGLE_KEY).width();

    assert!(
        expected_long_w > expected_short_w + 1.0,
        "Selected button baseline ({expected_long_w:.2}px) must be wider than Select ({expected_short_w:.2}px)"
    );

    // 交互实例初始为短文案 "Select"。
    let mut rt = AppRuntime::new(
        ButtonToggleApp {
            initial_selected: false,
        },
        VIEWPORT_SIZE,
    );
    let _ = rt.frame(0.0);
    let initial_w = require_widget_rect(&rt, BTN_TOGGLE_KEY).width();
    assert_width_approx(initial_w, expected_short_w, "initial Select button width");

    // 1. 点击返回 DirtyFlags::PAINT，文案变长为 "Selected"，宽度必须自动拓宽至基准宽度。
    click_widget(&mut rt, BTN_TOGGLE_KEY);
    assert!(rt.state().selected);
    let grown_w = require_widget_rect(&rt, BTN_TOGGLE_KEY).width();
    assert!(
        grown_w > initial_w + 1.0,
        "button width must widen after Select -> Selected ({initial_w:.2}px -> {grown_w:.2}px)"
    );
    assert_width_approx(grown_w, expected_long_w, "grown Selected button width");

    // 2. 再次点击返回 DirtyFlags::PAINT，文案变短回 "Select"，宽度必须自动收缩回基准宽度。
    click_widget(&mut rt, BTN_TOGGLE_KEY);
    assert!(!rt.state().selected);
    let shrunk_w = require_widget_rect(&rt, BTN_TOGGLE_KEY).width();
    assert!(
        shrunk_w + 1.0 < grown_w,
        "button width must shrink after Selected -> Select ({grown_w:.2}px -> {shrunk_w:.2}px)"
    );
    assert_width_approx(shrunk_w, expected_short_w, "shrunk Select button width");

    // 3. 第三次点击再次变长，验证反复切换不漂移。
    click_widget(&mut rt, BTN_TOGGLE_KEY);
    assert!(rt.state().selected);
    let regrown_w = require_widget_rect(&rt, BTN_TOGGLE_KEY).width();
    assert_width_approx(regrown_w, expected_long_w, "regrown Selected button width");
}

// ---------------------------------------------------------------------------
// 场景 2：text_inline / text_primary / text_muted 与 BadgeDesc（仅返回 DirtyFlags::PAINT）
// ---------------------------------------------------------------------------

const CONTENT_ROOT_KEY: u64 = 0x9180_0100;
const CONTENT_TRIGGER_KEY: u64 = 0x9180_0101;
const TEXT_INLINE_KEY: u64 = 0x9180_0102;
const TEXT_PRIMARY_KEY: u64 = 0x9180_0103;
const TEXT_MUTED_KEY: u64 = 0x9180_0104;
const BADGE_KEY: u64 = 0x9180_0105;

struct ContentToggleState {
    expanded: bool,
}

struct ContentToggleApp {
    initial_expanded: bool,
}

impl Application for ContentToggleApp {
    type State = ContentToggleState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ContentToggleState {
            expanded: self.initial_expanded,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if matches!(event, AppEvent::Click { node, .. } if node == CONTENT_TRIGGER_KEY) {
            state.expanded = !state.expanded;
            return EventOutcome::new(DirtyFlags::PAINT);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let (inline_txt, primary_txt, muted_txt, badge_txt) = if state.expanded {
            (
                "Synchronizing workspace packages",
                "All verification checks completed",
                "Step 2 of 5: Verifying component integrity",
                "Synchronization Complete",
            )
        } else {
            ("Idle", "Ready", "Step 2", "OK")
        };

        view.container(
            CONTENT_ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .align(Align::FlexStart)
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .padding(Edges::all(24.0))
                .gap(12.0),
            |root| {
                // 固定文案触发按钮，仅用于派发 DirtyFlags::PAINT 切换其余控件文案。
                root.button(
                    CONTENT_TRIGGER_KEY,
                    ButtonDesc::new(Rect::ZERO, "Toggle Content").with_size(ButtonSize::Sm),
                );
                root.text_inline(
                    TEXT_INLINE_KEY,
                    inline_txt,
                    TextStyle::sized(14.0),
                    Token::TEXT_PRIMARY,
                );
                root.text_primary(TEXT_PRIMARY_KEY, primary_txt, 14.0, 500);
                root.text_muted(TEXT_MUTED_KEY, muted_txt, 12.0);
                root.badge(
                    BADGE_KEY,
                    BadgeDesc::new(Rect::ZERO, badge_txt).variant(BadgeVariant::Primary),
                );
            },
        );
    }
}

#[test]
fn paint_only_inline_texts_and_badge_grow_and_shrink_layout_width() {
    let keys = [
        (TEXT_INLINE_KEY, "text_inline"),
        (TEXT_PRIMARY_KEY, "text_primary"),
        (TEXT_MUTED_KEY, "text_muted"),
        (BADGE_KEY, "BadgeDesc"),
    ];

    // 从头布局分别获取短文案与长文案的基准宽度。
    let mut short_baseline = AppRuntime::new(
        ContentToggleApp {
            initial_expanded: false,
        },
        VIEWPORT_SIZE,
    );
    let _ = short_baseline.frame(0.0);
    let expected_short: Vec<f32> = keys
        .iter()
        .map(|&(k, _)| require_widget_rect(&short_baseline, k).width())
        .collect();

    let mut long_baseline = AppRuntime::new(
        ContentToggleApp {
            initial_expanded: true,
        },
        VIEWPORT_SIZE,
    );
    let _ = long_baseline.frame(0.0);
    let expected_long: Vec<f32> = keys
        .iter()
        .map(|&(k, _)| require_widget_rect(&long_baseline, k).width())
        .collect();

    for (idx, &(_, name)) in keys.iter().enumerate() {
        assert!(
            expected_long[idx] > expected_short[idx] + 1.0,
            "{name} long baseline ({:.2}px) must exceed short baseline ({:.2}px)",
            expected_long[idx],
            expected_short[idx]
        );
    }

    // 交互实例从短文案起步，仅通过 DirtyFlags::PAINT 切换至长文案再切回短文案。
    let mut rt = AppRuntime::new(
        ContentToggleApp {
            initial_expanded: false,
        },
        VIEWPORT_SIZE,
    );
    let _ = rt.frame(0.0);

    // 1. 短 -> 长：四类控件均必须自动拓宽至匹配长文案基准宽度。
    click_widget(&mut rt, CONTENT_TRIGGER_KEY);
    assert!(rt.state().expanded);
    for (idx, &(key, name)) in keys.iter().enumerate() {
        let actual = require_widget_rect(&rt, key).width();
        assert!(
            actual > expected_short[idx] + 1.0,
            "{name} must widen on paint-only expansion ({:.2}px -> {actual:.2}px)",
            expected_short[idx]
        );
        assert_width_approx(actual, expected_long[idx], name);
    }

    // 2. 长 -> 短：四类控件均必须自动收缩回短文案基准宽度。
    click_widget(&mut rt, CONTENT_TRIGGER_KEY);
    assert!(!rt.state().expanded);
    for (idx, &(key, name)) in keys.iter().enumerate() {
        let actual = require_widget_rect(&rt, key).width();
        assert!(
            actual + 1.0 < expected_long[idx],
            "{name} must shrink on paint-only collapse ({:.2}px -> {actual:.2}px)",
            expected_long[idx]
        );
        assert_width_approx(actual, expected_short[idx], name);
    }
}

// ---------------------------------------------------------------------------
// 场景 3：SettingsCard 多行互斥切换（点击行按钮仅返回 DirtyFlags::PAINT）
// ---------------------------------------------------------------------------

const SETTINGS_ROOT_KEY: u64 = 0x9180_0200;
const SETTINGS_CARD_KEY: u64 = 0x9180_0201;
const SETTINGS_ROW_KEYS: [u64; 3] = [0x9180_0210, 0x9180_0211, 0x9180_0212];
const SETTINGS_BTN_KEYS: [u64; 3] = [0x9180_0220, 0x9180_0221, 0x9180_0222];

struct SettingsChoiceState {
    selected_index: usize,
}

struct SettingsChoiceApp;

impl Application for SettingsChoiceApp {
    type State = SettingsChoiceState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SettingsChoiceState { selected_index: 0 }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event
            && let Some(idx) = SETTINGS_BTN_KEYS.iter().position(|&key| key == node)
        {
            state.selected_index = idx;
            return EventOutcome::new(DirtyFlags::PAINT);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let rows = [
            (
                "Repair",
                "Reinstall missing or corrupted files and restore shortcuts.",
            ),
            ("Modify", "Add or remove optional application components."),
            (
                "Uninstall",
                "Remove this application, shortcuts, and system entries.",
            ),
        ];

        view.container(
            SETTINGS_ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .padding(Edges::all(24.0)),
            |root| {
                root.settings_card(SETTINGS_CARD_KEY, |card| {
                    for (idx, (title, subtitle)) in rows.iter().enumerate() {
                        let is_selected = state.selected_index == idx;
                        let label = if is_selected {
                            "Currently Selected"
                        } else {
                            "Select"
                        };
                        let variant = if is_selected {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        };
                        let btn_key = SETTINGS_BTN_KEYS[idx];
                        card.settings_row(SETTINGS_ROW_KEYS[idx], *title, *subtitle, |right, _| {
                            right.button(
                                btn_key,
                                ButtonDesc::new(Rect::ZERO, label)
                                    .with_size(ButtonSize::Sm)
                                    .with_variant(variant),
                            );
                        });
                    }
                });
            },
        );
    }
}

fn assert_settings_row_button_invariants(
    rt: &AppRuntime<SettingsChoiceApp>,
    selected_idx: usize,
    expected_selected_w: f32,
    expected_unselected_w: f32,
    step: &str,
) {
    assert_eq!(
        rt.state().selected_index,
        selected_idx,
        "{step}: selected index mismatch"
    );
    let widths: Vec<f32> = SETTINGS_BTN_KEYS
        .iter()
        .map(|&key| require_widget_rect(rt, key).width())
        .collect();

    let selected_w = widths[selected_idx];
    assert_width_approx(
        selected_w,
        expected_selected_w,
        &format!("{step}: selected row {selected_idx} width"),
    );

    let unselected: Vec<(usize, f32)> = widths
        .iter()
        .copied()
        .enumerate()
        .filter(|&(idx, _)| idx != selected_idx)
        .collect();
    assert_eq!(unselected.len(), 2);

    // 所有未选中行按钮宽度必须彼此相等，且与初始未选中宽度一致。
    assert_width_approx(
        unselected[0].1,
        unselected[1].1,
        &format!(
            "{step}: unselected rows {} vs {} width equality",
            unselected[0].0, unselected[1].0
        ),
    );
    for &(idx, w) in &unselected {
        assert_width_approx(
            w,
            expected_unselected_w,
            &format!("{step}: unselected row {idx} width"),
        );
        assert!(
            selected_w > w + 1.0,
            "{step}: selected row {selected_idx} ({selected_w:.2}px) must be wider than unselected row {idx} ({w:.2}px)"
        );
    }
}

#[test]
fn paint_only_settings_card_exclusive_selection_keeps_button_widths_consistent() {
    let mut rt = AppRuntime::new(SettingsChoiceApp, VIEWPORT_SIZE);
    let _ = rt.frame(0.0);

    let init_selected_w = require_widget_rect(&rt, SETTINGS_BTN_KEYS[0]).width();
    let init_unselected_w = require_widget_rect(&rt, SETTINGS_BTN_KEYS[1]).width();

    // 初始状态校验：第 0 行选中，第 1/2 行未选中且宽度一致。
    assert_settings_row_button_invariants(
        &rt,
        0,
        init_selected_w,
        init_unselected_w,
        "initial state",
    );

    // 依次切换选中行 0 -> 1 -> 2 -> 0 -> 2，每次仅返回 DirtyFlags::PAINT。
    for (step_idx, target_row) in [1usize, 2, 0, 2].into_iter().enumerate() {
        click_widget(&mut rt, SETTINGS_BTN_KEYS[target_row]);
        assert_settings_row_button_invariants(
            &rt,
            target_row,
            init_selected_w,
            init_unselected_w,
            &format!("switch #{step_idx} -> row {target_row}"),
        );
    }
}

// ---------------------------------------------------------------------------
// 场景 4：纯重绘快路径守卫（DirtyFlags::PAINT 且所有控件固有尺寸未变时不触发 Taffy 求解）
// ---------------------------------------------------------------------------

const FAST_PATH_ROOT_KEY: u64 = 0x9180_0300;
const FAST_PATH_VARIANT_BTN_KEY: u64 = 0x9180_0301;
const FAST_PATH_NOOP_BTN_KEY: u64 = 0x9180_0302;
const FAST_PATH_TEXT_KEY: u64 = 0x9180_0303;
const FAST_PATH_BADGE_KEY: u64 = 0x9180_0304;

struct FastPathState {
    primary_variant: bool,
    variant_clicks: usize,
    repaint_clicks: usize,
}

struct FastPathApp;

impl Application for FastPathApp {
    type State = FastPathState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        FastPathState {
            primary_variant: true,
            variant_clicks: 0,
            repaint_clicks: 0,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            match node {
                FAST_PATH_VARIANT_BTN_KEY => {
                    state.primary_variant = !state.primary_variant;
                    state.variant_clicks += 1;
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
                FAST_PATH_NOOP_BTN_KEY => {
                    state.repaint_clicks += 1;
                    return EventOutcome::new(DirtyFlags::PAINT);
                }
                _ => {}
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let variant = if state.primary_variant {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        };
        view.container(
            FAST_PATH_ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .padding(Edges::all(24.0))
                .gap(12.0),
            |root| {
                root.button(
                    FAST_PATH_VARIANT_BTN_KEY,
                    ButtonDesc::new(Rect::ZERO, "Toggle Style")
                        .with_size(ButtonSize::Sm)
                        .with_variant(variant),
                );
                root.button(
                    FAST_PATH_NOOP_BTN_KEY,
                    ButtonDesc::new(Rect::ZERO, "Repaint Only").with_size(ButtonSize::Sm),
                );
                root.text_primary(FAST_PATH_TEXT_KEY, "Static label", 14.0, 400);
                root.badge(
                    FAST_PATH_BADGE_KEY,
                    BadgeDesc::new(Rect::ZERO, "Stable").variant(BadgeVariant::Neutral),
                );
            },
        );
    }
}

#[test]
fn paint_only_without_intrinsic_size_change_skips_taffy_layout_solve() {
    let mut rt = AppRuntime::new(FastPathApp, VIEWPORT_SIZE);
    let _ = rt.frame(0.0);
    let initial_variant_btn_w = require_widget_rect(&rt, FAST_PATH_VARIANT_BTN_KEY).width();

    // 1. 仅切换 ButtonVariant::Primary -> Secondary（文案与固有尺寸不变）：不得触发 Taffy 求解。
    click_widget(&mut rt, FAST_PATH_VARIANT_BTN_KEY);
    assert_eq!(rt.state().variant_clicks, 1);
    let stats_after_variant_1 = rt.last_layout_stats();
    assert_eq!(
        stats_after_variant_1.boundaries_solved, 0,
        "variant-only paint must not solve layout boundaries"
    );
    assert_eq!(
        stats_after_variant_1.nodes_visited, 0,
        "variant-only paint must not visit layout nodes"
    );
    assert_width_approx(
        require_widget_rect(&rt, FAST_PATH_VARIANT_BTN_KEY).width(),
        initial_variant_btn_w,
        "variant toggle Primary -> Secondary button width",
    );

    // 2. 再次切换 ButtonVariant::Secondary -> Primary：同样走纯重绘快路径。
    click_widget(&mut rt, FAST_PATH_VARIANT_BTN_KEY);
    assert_eq!(rt.state().variant_clicks, 2);
    let stats_after_variant_2 = rt.last_layout_stats();
    assert_eq!(
        stats_after_variant_2.boundaries_solved, 0,
        "second variant-only paint must not solve layout boundaries"
    );
    assert_eq!(
        stats_after_variant_2.nodes_visited, 0,
        "second variant-only paint must not visit layout nodes"
    );

    // 3. 相同文案与相同变体的纯重绘事件：同样不得触发 Taffy 求解。
    click_widget(&mut rt, FAST_PATH_NOOP_BTN_KEY);
    assert_eq!(rt.state().repaint_clicks, 1);
    let stats_after_noop = rt.last_layout_stats();
    assert_eq!(
        stats_after_noop.boundaries_solved, 0,
        "identical-content paint must not solve layout boundaries"
    );
    assert_eq!(
        stats_after_noop.nodes_visited, 0,
        "identical-content paint must not visit layout nodes"
    );
}
