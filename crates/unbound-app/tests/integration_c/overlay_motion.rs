//! 统一浮层滑出动效（`OverlayMotionRuntime` + `PopupSlide`）全链路无头集成与边界回归测试。
//!
//! 严格面向公开契约与用户可观测行为（基于 `HeadlessTestHarness` + `TestClock` + `SceneCollector`）：
//! 1. 一级右键菜单（`depth == 0` 默认配置）首帧 0ms 瞬显，零变换、零裁剪、`!has_active_animations()`；
//! 2. 右键二级及三级级联子菜单首帧触发 `SlideFromTop`、中帧仅 `DirtyFlags::PAINT` + `Tier1ZeroLayout`（零额外布局）、
//!    `>= 150ms` 精确收敛归 `DirtyFlags::NONE`；同级快速切换不同二级子菜单新键从 `t = 0` 重播且旧键即刻清理；
//! 3. 左键 `MenuDesc::with_motion(OverlayMotionKind::PopupSlide)` 开启根级滑出；
//! 4. 全量 6 条下拉管线：`Select`、`Combobox` / `InputDropdown` / `SearchBox`、`Flyout(PopupSlide)`、
//!    `AddressBar` 下拉、`settings::overflow_menu` 与 `WorkspaceShell` 浮层；
//! 5. 贴底自适应翻转 `Placement::Top*` 镜像为 `SlideFromBottom`；`Flyout(Fade / None)` 不误触发位移裁剪；
//! 6. 实时过滤与懒加载子菜单高度变化（同 `panel_key` 连续帧）绝不重播动画；
//! 7. 动画中帧命中终态落位矩形不漂移；点击 / Escape / 外部轻关闭 0ms 瞬切并立即停表；
//! 8. `MotionPolicy` 策略矩阵：`reduced_motion`、`Movement` 分类关闭、总开关关闭时 0ms 瞬切，
//!    `SurfaceFade` 关闭但 `Movement` 开启时仍正常滑出。

use unbound_anim::{CategoryMotionPolicy, MotionCategory, MotionPolicy};
use unbound_app::prelude::*;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, CpuRedrawTier, DirtyFlags, EventOutcome,
    FlyoutDesc, HeadlessTestHarness, Modifiers, overflow_menu_item_key, overflow_menu_popup_key,
    select_option_key,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    AddressBarDesc, AddressBarState, ButtonDesc, ComboItem, ComboboxDesc, ContextMenuDismissReason,
    ControlState, InputDropdownDesc, InputDropdownItem, InputDropdownState, MenuItem, MenuItemId,
    OpenTabFlyoutEntry, OverlayMotionKind, Placement, SearchBoxDesc, SearchItem, SelectDesc,
    TabActionsFlyoutState, TabActionsFlyoutWidget, TextCtx, UiWidget, WidgetOutput,
    emit_input_dropdown,
};

const ANCHOR_KEY: u64 = 0xE001;
const MENU_KEY: u64 = 0xE010;
const FLYOUT_KEY: u64 = 0xE020;
const SELECT_KEY: u64 = 0xE030;
const COMBO_KEY: u64 = 0xE040;
const SEARCH_KEY: u64 = 0xE050;
const INPUT_DD_KEY: u64 = 0xE060;
const ADDR_KEY: u64 = 0xE070;
const OVERFLOW_TRIGGER_KEY: u64 = 0xE080;
const WORKSPACE_FLYOUT_KEY: u64 = 0xE090;

/// 从当前场景的变换表中提取所有非零垂直平移量 `ty`（用于验证 `SlideFromTop` 负偏移与 `SlideFromBottom` 正偏移）。
fn non_zero_slide_tys<A: Application>(rt: &AppRuntime<A>) -> Vec<f32> {
    rt.scene()
        .transforms
        .iter()
        .skip(1)
        .map(|tf| tf.translation[1])
        .filter(|ty| ty.abs() > 1e-3)
        .collect()
}

/// 按公开 API `context_menu_level_rects` 计算指定层级与行索引的命中中心点。
fn context_menu_row_center<A: Application>(
    rt: &AppRuntime<A>,
    menu_key: u64,
    level: usize,
    row_idx: usize,
) -> Vec2 {
    let levels = rt.context_menu_level_rects(menu_key);
    let panel = levels
        .get(level)
        .copied()
        .unwrap_or_else(|| panic!("context menu level {level} panel rect should exist"));
    Vec2::new(
        panel.center().x,
        panel.origin.y
            + unbound_widgets::MENU_PANEL_PADDING
            + unbound_widgets::CONTEXT_MENU_ITEM_HEIGHT * (row_idx as f32 + 0.5),
    )
}

#[derive(Default)]
struct ContextMenuMotionState {
    service: ContextMenuService,
    clicked_paths: Vec<Vec<usize>>,
}

struct ContextMenuMotionApp {
    initial_items: Vec<MenuItem>,
    root_motion: OverlayMotionKind,
}

impl ContextMenuMotionApp {
    fn new(root_motion: OverlayMotionKind, items: Vec<MenuItem>) -> Self {
        Self {
            initial_items: items,
            root_motion,
        }
    }

    fn nested_three_level(root_motion: OverlayMotionKind) -> Self {
        let items = vec![
            MenuItem::action("Branch A").with_submenu(vec![
                MenuItem::action("Deep Sub").with_submenu(vec![
                    MenuItem::action("Leaf One").with_id("leaf_one"),
                    MenuItem::action("Leaf Two").with_id("leaf_two"),
                ]),
                MenuItem::action("Sub A2").with_id("sub_a2"),
            ]),
            MenuItem::action("Branch B").with_submenu(vec![
                MenuItem::action("Sub B1").with_id("sub_b1"),
                MenuItem::action("Sub B2").with_id("sub_b2"),
            ]),
            MenuItem::action("Copy").with_id("copy"),
        ];
        Self::new(root_motion, items)
    }
}

impl Application for ContextMenuMotionApp {
    type State = ContextMenuMotionState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ContextMenuMotionState::default()
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        view.button(ANCHOR_KEY, ButtonDesc::label("Anchor"));
        let viewport = view.viewport_rect();
        if let Some(desc) = state.service.current_desc(180.0, 260.0, viewport) {
            let desc = desc.with_motion(self.root_motion);
            view.context_menu(MENU_KEY, desc, state.service.state());
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::ContextMenuAction { menu, path } = event {
            if menu == MENU_KEY {
                state.clicked_paths.push(path);
                let _ = state.service.dismiss(ContextMenuDismissReason::Activated);
                return EventOutcome::new(DirtyFlags::ALL);
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }
}

/// 初始化并打开测试用上下文菜单状态，返回活跃会话令牌。
fn open_context_menu_harness(
    harness: &mut HeadlessTestHarness<ContextMenuMotionApp>,
) -> unbound_widgets::SessionToken {
    let items = harness.runtime().app().initial_items.clone();
    let token = harness.runtime_mut().state_mut().service.open(
        Vec2::new(40.0, 40.0),
        ANCHOR_KEY,
        None,
        items,
    );
    harness.runtime_mut().invalidate();
    token.expect("context menu open should yield session token")
}

#[test]
fn context_menu_root_is_instant_and_nested_submenus_slide_with_tier1_zero_layout() {
    let mut harness = HeadlessTestHarness::new(
        ContextMenuMotionApp::nested_three_level(OverlayMotionKind::None),
        800,
        600,
    );
    let _ = open_context_menu_harness(&mut harness);
    let _ = harness.step_frame(0.0);

    // 1. 默认一级右键菜单（depth == 0）首帧 0ms 瞬显：零滑出动画、零活跃动画、零垂直位移变换。
    assert!(!harness.runtime().has_active_overlay_motions());
    assert!(!harness.runtime().has_active_animations());
    assert!(
        non_zero_slide_tys(harness.runtime()).is_empty(),
        "level-1 context menu default must not inject slide transform"
    );

    // 2. 悬停一级菜单第 0 行（Branch A）-> 0ms 即时展开二级子菜单并启动 SlideFromTop。
    let _ = harness.runtime_mut().pointer_move(Vec2::new(100.0, 58.0));
    let _ = harness.step_frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());
    assert!(harness.runtime().has_active_animations());
    let frame0_tys = non_zero_slide_tys(harness.runtime());
    assert!(
        frame0_tys.iter().any(|&ty| ty < -1.0),
        "level-2 submenu first frame should apply negative Y offset (SlideFromTop), got: {frame0_tys:?}"
    );

    // 3. 中帧步进：严格仅标 DirtyFlags::PAINT（零 LAYOUT）且命中 Tier1ZeroLayout，毛玻璃透明度在 (0, 1)。
    let dirty_mid = harness.runtime_mut().tick(0.05);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let report_mid = harness.runtime_mut().frame(0.0);
    assert_eq!(report_mid.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);
    assert!(harness.runtime().has_active_overlay_motions());
    let mid_tys = non_zero_slide_tys(harness.runtime());
    assert!(
        mid_tys.iter().any(|&ty| ty > -12.0 && ty < 0.0),
        "level-2 submenu mid-frame offset should ease into (-12, 0), got: {mid_tys:?}"
    );
    assert!(
        report_mid
            .backdrops
            .iter()
            .any(|b| b.opacity > 0.0 && b.opacity < 1.0),
        "level-2 submenu mid-frame backdrop should modulate opacity"
    );

    // 4. 悬停二级子菜单第 0 行（Deep Sub）-> 展开三级级联子菜单并从 t = 0 启动 SlideFromTop。
    assert_eq!(
        harness.runtime().context_menu_level_rects(MENU_KEY).len(),
        2,
        "level-2 submenu should be expanded"
    );
    let sub2_row0_center = context_menu_row_center(harness.runtime(), MENU_KEY, 1, 0);
    let _ = harness.runtime_mut().pointer_move(sub2_row0_center);
    let _ = harness.step_frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());
    assert_eq!(
        harness.runtime().context_menu_level_rects(MENU_KEY).len(),
        3,
        "level-3 cascading submenu should be expanded"
    );
    let sub3_tys = non_zero_slide_tys(harness.runtime());
    assert!(
        sub3_tys.iter().any(|&ty| ty <= -11.5),
        "level-3 submenu first frame should start with full negative offset, got: {sub3_tys:?}"
    );

    // 5. 通过 TestClock 确定性推进 >= 150ms -> 全部子菜单精确收敛停表，继续 tick 归 DirtyFlags::NONE。
    let _ = harness.advance_ms(170);
    assert!(!harness.runtime().has_active_overlay_motions());
    assert!(!harness.runtime().has_active_animations());
    assert!(non_zero_slide_tys(harness.runtime()).is_empty());
    assert_eq!(harness.runtime_mut().tick(0.016), DirtyFlags::NONE);
}

#[test]
fn context_menu_sibling_submenu_switch_replays_new_and_clears_old() {
    let mut harness = HeadlessTestHarness::new(
        ContextMenuMotionApp::nested_three_level(OverlayMotionKind::None),
        800,
        600,
    );
    let _ = open_context_menu_harness(&mut harness);
    let _ = harness.step_frame(0.0);

    // 打开二级子菜单 A（第 0 行），推进 80ms 至动画中段。
    let row0_center = context_menu_row_center(harness.runtime(), MENU_KEY, 0, 0);
    let row1_center = context_menu_row_center(harness.runtime(), MENU_KEY, 0, 1);

    let _ = harness.runtime_mut().pointer_move(row0_center);
    let _ = harness.step_frame(0.0);
    let _ = harness.advance_ms(80);
    assert!(harness.runtime().has_active_overlay_motions());

    // 快速切换悬停至同级二级子菜单 B（第 1 行）：
    // 新键 B 必须从 t = 0 重播（满额位移），且旧键 A 当帧即刻清理。
    let _ = harness.runtime_mut().pointer_move(row1_center);
    let _ = harness.step_frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());
    let switch_tys = non_zero_slide_tys(harness.runtime());
    assert!(
        switch_tys.iter().any(|&ty| ty <= -11.5),
        "switching to sibling submenu B should start from t=0 full offset, got: {switch_tys:?}"
    );

    // 推进 100ms（距 A 起播已 180ms > 150ms，但距 B 起播仅 100ms < 150ms）-> B 必须仍处于活跃态。
    let _ = harness.advance_ms(100);
    assert!(
        harness.runtime().has_active_overlay_motions(),
        "submenu B should still be animating after 100ms"
    );

    // 再推进 60ms（累计 160ms > 150ms）-> 弹层滑出动效精确收敛。
    let _ = harness.advance_ms(60);
    assert!(!harness.runtime().has_active_overlay_motions());

    // 悬停行自带 M1 子菜单箭头图标微动效（40ms Intent 防抖 + 150ms PopupSlide 时长 = 190ms），
    // 继续推进 40ms（累计 200ms > 190ms）后整机所有动效彻底停表归 NONE。
    let _ = harness.advance_ms(40);
    assert!(!harness.runtime().has_active_animations());
    assert_eq!(harness.runtime_mut().tick(0.016), DirtyFlags::NONE);
}

#[test]
fn context_menu_root_with_explicit_popup_slide_animates_and_converges() {
    let mut harness = HeadlessTestHarness::new(
        ContextMenuMotionApp::nested_three_level(OverlayMotionKind::PopupSlide),
        800,
        600,
    );
    let _ = open_context_menu_harness(&mut harness);
    let _ = harness.step_frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());
    assert!(
        non_zero_slide_tys(harness.runtime())
            .iter()
            .any(|&ty| ty < -1.0),
        "root menu with explicit PopupSlide should slide from top"
    );

    let dirty_mid = harness.runtime_mut().tick(0.05);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let report_mid = harness.runtime_mut().frame(0.0);
    assert_eq!(report_mid.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);

    let _ = harness.advance_ms(120);
    assert!(!harness.runtime().has_active_overlay_motions());
    assert_eq!(harness.runtime_mut().tick(0.016), DirtyFlags::NONE);
}

struct FlyoutMotionApp {
    open: bool,
    motion: OverlayMotionKind,
    anchor_y: f32,
}

impl Application for FlyoutMotionApp {
    type State = bool;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        self.open
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        view.container(
            0xE200,
            RawNodeDesc::container().size(800.0, 320.0),
            |root| {
                root.add_with_layout(
                    ANCHOR_KEY,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(40.0, self.anchor_y, 120.0, 32.0),
                    ButtonDesc::label("Trigger"),
                );
            },
        );
        if *state {
            let desc = FlyoutDesc::anchored(ANCHOR_KEY, Placement::BottomStart)
                .with_sizing(FlyoutSizing::fixed(200.0, 120.0))
                .with_motion(self.motion);
            view.flyout_simple(FLYOUT_KEY, desc, |body| {
                body.text_primary(0xE110, "Flyout Item", 13.0, 400);
            });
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
}

#[test]
fn flyout_popup_slide_flips_from_bottom_and_exempts_fade_and_none() {
    // 1. 常规向下展开（anchor_y = 20）：SlideFromTop（负偏移），Tier 1 ZeroLayout，>= 150ms 收敛。
    let mut harness = HeadlessTestHarness::new(
        FlyoutMotionApp {
            open: true,
            motion: OverlayMotionKind::PopupSlide,
            anchor_y: 20.0,
        },
        800,
        320,
    );
    let _ = harness.step_frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());
    let top_tys = non_zero_slide_tys(harness.runtime());
    assert!(
        top_tys.iter().any(|&ty| ty < -1.0),
        "downward Flyout should use SlideFromTop (negative offset), got: {top_tys:?}"
    );
    let dirty_mid = harness.runtime_mut().tick(0.06);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let report_mid = harness.runtime_mut().frame(0.0);
    assert_eq!(report_mid.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);

    let _ = harness.advance_ms(110);
    assert!(!harness.runtime().has_active_overlay_motions());
    assert_eq!(harness.runtime_mut().tick(0.016), DirtyFlags::NONE);

    // 2. 贴底自适应翻转（anchor_y = 270 / 320）：翻转至 Placement::Top* -> SlideFromBottom（正偏移）。
    let mut flipped = HeadlessTestHarness::new(
        FlyoutMotionApp {
            open: true,
            motion: OverlayMotionKind::PopupSlide,
            anchor_y: 270.0,
        },
        800,
        320,
    );
    let _ = flipped.step_frame(0.0);
    assert!(flipped.runtime().has_active_overlay_motions());
    let bottom_tys = non_zero_slide_tys(flipped.runtime());
    assert!(
        bottom_tys.iter().any(|&ty| ty > 1.0),
        "bottom-flipped Flyout (Placement::Top*) should mirror to SlideFromBottom, got: {bottom_tys:?}"
    );

    // 3. Flyout(None / Fade) 严禁误触发滑出位移与裁剪。
    for exempt in [OverlayMotionKind::None, OverlayMotionKind::Fade] {
        let mut h_exempt = HeadlessTestHarness::new(
            FlyoutMotionApp {
                open: true,
                motion: exempt,
                anchor_y: 20.0,
            },
            800,
            320,
        );
        let _ = h_exempt.step_frame(0.0);
        assert!(!h_exempt.runtime().has_active_overlay_motions());
        assert!(non_zero_slide_tys(h_exempt.runtime()).is_empty());
    }
}

struct SelectPositionedApp {
    anchor_y: f32,
    last_selected_node: Option<u64>,
}

impl Application for SelectPositionedApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.container(
            0xE300,
            RawNodeDesc::container().size(800.0, 260.0),
            |root| {
                root.container(
                    0xE301,
                    RawNodeDesc::container()
                        .absolute()
                        .bounds(40.0, self.anchor_y, 200.0, 32.0),
                    |slot| {
                        let desc = SelectDesc::options(["Alpha", "Beta", "Gamma", "Delta"]);
                        slot.select(SELECT_KEY, desc);
                    },
                );
            },
        );
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            self.last_selected_node = Some(node);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn select_popup_slides_down_and_flips_from_bottom_near_viewport_bottom() {
    // 1. 常规顶置 Select -> 向下展开（SlideFromTop，负偏移）。
    let mut top_h = HeadlessTestHarness::new(
        SelectPositionedApp {
            anchor_y: 20.0,
            last_selected_node: None,
        },
        800,
        260,
    );
    let _ = top_h.step_frame(0.0);
    let rect = top_h
        .runtime()
        .widget_rect(SELECT_KEY)
        .expect("select rect");
    let _ = top_h
        .runtime_mut()
        .pointer_down(rect.center(), PointerButton::Left);
    let _ = top_h
        .runtime_mut()
        .pointer_up(rect.center(), PointerButton::Left);
    let _ = top_h.step_frame(0.0);
    assert!(top_h.runtime().has_active_overlay_motions());
    assert!(
        non_zero_slide_tys(top_h.runtime())
            .iter()
            .any(|&ty| ty < -1.0),
        "default Select should trigger SlideFromTop (negative offset)"
    );
    let dirty_mid = top_h.runtime_mut().tick(0.05);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let rep_mid = top_h.runtime_mut().frame(0.0);
    assert_eq!(rep_mid.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);

    // 2. 贴底 Select（anchor_y = 216 / 260）-> 自适应翻转至 Placement::TopStart -> SlideFromBottom（正偏移）。
    let mut bottom_h = HeadlessTestHarness::new(
        SelectPositionedApp {
            anchor_y: 216.0,
            last_selected_node: None,
        },
        800,
        260,
    );
    let _ = bottom_h.step_frame(0.0);
    let b_rect = bottom_h
        .runtime()
        .widget_rect(SELECT_KEY)
        .expect("bottom select rect");
    let _ = bottom_h
        .runtime_mut()
        .pointer_down(b_rect.center(), PointerButton::Left);
    let _ = bottom_h
        .runtime_mut()
        .pointer_up(b_rect.center(), PointerButton::Left);
    let _ = bottom_h.step_frame(0.0);
    assert!(bottom_h.runtime().has_active_overlay_motions());
    let bottom_tys = non_zero_slide_tys(bottom_h.runtime());
    assert!(
        bottom_tys.iter().any(|&ty| ty > 1.0),
        "bottom-flipped Select should mirror to SlideFromBottom, got: {bottom_tys:?}"
    );
}

struct ComboboxAndSearchApp {
    combo_items: Vec<ComboItem>,
    search_items: Vec<SearchItem>,
}

impl Application for ComboboxAndSearchApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.container(
            0xE400,
            RawNodeDesc::container()
                .column()
                .size(800.0, 480.0)
                .gap(16.0),
            |col| {
                col.combobox(
                    COMBO_KEY,
                    ComboboxDesc::new(Rect::new(0.0, 0.0, 260.0, 32.0), self.combo_items.clone()),
                );
                col.search_box(
                    SEARCH_KEY,
                    SearchBoxDesc::new(Rect::new(0.0, 0.0, 260.0, 32.0))
                        .with_placeholder("Search")
                        .with_items(self.search_items.clone()),
                );
            },
        );
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }
}

/// 包装 `InputDropdown` 供无头管线验证（涵盖常规向下与贴底翻转向上镜像）。
#[derive(Clone, Debug)]
struct InputDropdownWidget {
    anchor: Rect,
    viewport: Rect,
    items: Vec<InputDropdownItem>,
    open: bool,
}

impl UiWidget for InputDropdownWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::OverlayHost;

    fn intrinsic_size(&self, _text: &mut TextCtx<'_>) -> Vec2 {
        self.anchor.size
    }

    fn emit_laid_out(
        &self,
        key: u64,
        _rect: Rect,
        _state: ControlState,
        _widget_state: &Self::State,
        _text: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut dd_state = InputDropdownState::new();
        dd_state.open = self.open;
        let desc =
            InputDropdownDesc::new(self.anchor, self.viewport).with_items(self.items.clone());
        emit_input_dropdown(key, &desc, &mut dd_state)
    }
}

struct InputDropdownApp {
    anchor_y: f32,
    open: bool,
}

impl Application for InputDropdownApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        let viewport = view.viewport_rect();
        let anchor = Rect::new(40.0, self.anchor_y, 240.0, 32.0);
        let items = vec![
            InputDropdownItem::new("item_1", "Item One"),
            InputDropdownItem::new("item_2", "Item Two"),
            InputDropdownItem::new("item_3", "Item Three"),
            InputDropdownItem::new("item_4", "Item Four"),
        ];
        view.add_with_layout(
            INPUT_DD_KEY,
            RawNodeDesc::container().absolute().bounds(
                anchor.origin.x,
                anchor.origin.y,
                anchor.width(),
                anchor.height(),
            ),
            InputDropdownWidget {
                anchor,
                viewport,
                items,
                open: self.open,
            },
        );
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn combobox_search_box_and_input_dropdown_slide_and_flip_from_bottom() {
    // 1. Combobox 与 SearchBox 下拉管线滑出、Tier 1 ZeroLayout 与 Escape 瞬切关闭。
    let mut harness = HeadlessTestHarness::new(
        ComboboxAndSearchApp {
            combo_items: vec![
                ComboItem::new("a", "Alpha"),
                ComboItem::new("b", "Beta"),
                ComboItem::new("c", "Gamma"),
            ],
            search_items: vec![
                SearchItem::new("s1", "Rust"),
                SearchItem::new("s2", "Renderer"),
                SearchItem::new("s3", "Runtime"),
            ],
        },
        800,
        480,
    );
    let _ = harness.step_frame(0.0);
    assert!(!harness.runtime().has_active_overlay_motions());

    // 点击 Combobox 展开下拉 -> 激活滑出、中帧 Tier1ZeroLayout、>=150ms 收敛、Escape 瞬切。
    let combo_rect = harness
        .runtime()
        .widget_rect(COMBO_KEY)
        .expect("combobox rect");
    let _ = harness
        .runtime_mut()
        .pointer_down(combo_rect.center(), PointerButton::Left);
    let _ = harness
        .runtime_mut()
        .pointer_up(combo_rect.center(), PointerButton::Left);
    let _ = harness.step_frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());
    let dirty_mid = harness.runtime_mut().tick(0.05);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let rep_mid = harness.runtime_mut().frame(0.0);
    assert_eq!(rep_mid.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);
    let _ = harness.advance_ms(120);
    assert!(!harness.runtime().has_active_overlay_motions());
    let _ = harness
        .runtime_mut()
        .key(AppKey::Escape, true, Modifiers::default());
    let _ = harness.step_frame(0.0);
    assert!(!harness.runtime().has_active_overlay_motions());

    // 点击 SearchBox 并键入触发建议下拉 -> 激活滑出、收敛、Escape 瞬切。
    let search_rect = harness
        .runtime()
        .widget_rect(SEARCH_KEY)
        .expect("search box rect");
    let _ = harness
        .runtime_mut()
        .pointer_down(search_rect.center(), PointerButton::Left);
    let _ = harness
        .runtime_mut()
        .pointer_up(search_rect.center(), PointerButton::Left);
    let _ = harness.runtime_mut().text("R");
    let _ = harness.step_frame(0.0);
    assert!(
        harness.runtime().has_active_overlay_motions(),
        "SearchBox suggestions dropdown should activate PopupSlide"
    );
    let _ = harness.advance_ms(170);
    assert!(!harness.runtime().has_active_overlay_motions());
    let _ = harness
        .runtime_mut()
        .key(AppKey::Escape, true, Modifiers::default());
    let _ = harness.step_frame(0.0);
    assert!(!harness.runtime().has_active_overlay_motions());

    // 2. InputDropdown 常规向下与贴底翻转向上镜像（OverlaySurface 路径验证背板与滑出收敛）。
    let mut dd_down = HeadlessTestHarness::new(
        InputDropdownApp {
            anchor_y: 20.0,
            open: true,
        },
        800,
        260,
    );
    let _ = dd_down.step_frame(0.0);
    assert!(dd_down.runtime().has_active_overlay_motions());
    let _ = dd_down.advance_ms(170);
    assert!(!dd_down.runtime().has_active_overlay_motions());
    assert_eq!(dd_down.runtime_mut().tick(0.016), DirtyFlags::NONE);

    let mut dd_up = HeadlessTestHarness::new(
        InputDropdownApp {
            anchor_y: 216.0,
            open: true,
        },
        800,
        260,
    );
    let _ = dd_up.step_frame(0.0);
    assert!(dd_up.runtime().has_active_overlay_motions());
    let rep_up_mid = {
        let _ = dd_up.runtime_mut().tick(0.05);
        dd_up.runtime_mut().frame(0.0)
    };
    assert_eq!(rep_up_mid.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);
    assert!(
        rep_up_mid
            .backdrops
            .iter()
            .any(|b| b.opacity > 0.0 && b.opacity < 1.0),
        "bottom-flipped InputDropdown mid-frame backdrop should modulate opacity"
    );
    let _ = dd_up.advance_ms(120);
    assert!(!dd_up.runtime().has_active_overlay_motions());
}

struct BottomComboboxApp {
    items: Vec<ComboItem>,
}

impl Application for BottomComboboxApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.add_with_layout(
            COMBO_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(40.0, 216.0, 260.0, 32.0),
            ComboboxDesc::new(Rect::ZERO, self.items.clone()),
        );
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn combobox_near_bottom_flips_to_top_start_and_slides_from_bottom() {
    // 贴近 800x260 窗口底部的声明式 Combobox（不手动传入 viewport），
    // 必须由运行时透传真实视口尺寸，触发 Placement::TopStart 翻转与 SlideFromBottom 正向滑入。
    let mut harness = HeadlessTestHarness::new(
        BottomComboboxApp {
            items: vec![
                ComboItem::new("a", "Alpha"),
                ComboItem::new("b", "Beta"),
                ComboItem::new("c", "Gamma"),
                ComboItem::new("d", "Delta"),
            ],
        },
        800,
        260,
    );
    let _ = harness.step_frame(0.0);
    assert!(!harness.runtime().has_active_overlay_motions());

    let combo_rect = harness
        .runtime()
        .widget_rect(COMBO_KEY)
        .expect("bottom combobox rect");
    let _ = harness
        .runtime_mut()
        .pointer_down(combo_rect.center(), PointerButton::Left);
    let _ = harness
        .runtime_mut()
        .pointer_up(combo_rect.center(), PointerButton::Left);
    let _ = harness.step_frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());

    let dirty_mid = harness.runtime_mut().tick(0.05);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let rep_mid = harness.runtime_mut().frame(0.0);
    assert_eq!(rep_mid.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);
    let mid_backdrop = rep_mid
        .backdrops
        .iter()
        .find(|b| b.opacity > 0.0 && b.opacity < 1.0)
        .copied()
        .unwrap_or_else(|| {
            panic!(
                "bottom-flipped Combobox mid-frame backdrop should modulate opacity, got: {:?}",
                rep_mid.backdrops
            )
        });

    let _ = harness.advance_ms(120);
    assert!(!harness.runtime().has_active_overlay_motions());
    let rep_final = harness.runtime_mut().frame(0.0);
    let final_backdrop = rep_final
        .backdrops
        .iter()
        .find(|b| b.rect.max().y <= combo_rect.origin.y + 1.0)
        .copied()
        .unwrap_or_else(|| {
            panic!(
                "bottom-flipped Combobox should place above trigger (TopStart), trigger: {combo_rect:?}, backdrop: {:?}",
                rep_final.backdrops
            )
        });
    assert!(
        mid_backdrop.rect.origin.y > final_backdrop.rect.origin.y + 0.5,
        "bottom-flipped Combobox should mirror to SlideFromBottom, mid: {:?}, settled: {:?}",
        mid_backdrop.rect,
        final_backdrop.rect
    );
}

struct AddressBarMotionApp;

impl Application for AddressBarMotionApp {
    type State = AddressBarState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        AddressBarState::default()
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        let desc = AddressBarDesc::new(
            Rect::new(20.0, 20.0, 480.0, 32.0),
            vec!["Workspace".to_owned(), "Docs".to_owned()],
        )
        .with_history_paths(vec![
            "/workspace/docs".to_owned(),
            "/workspace/src".to_owned(),
            "/workspace/tests".to_owned(),
        ]);
        view.address_bar(ADDR_KEY, desc, state);
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn address_bar_dropdown_slides_and_converges_without_layout() {
    let mut harness = HeadlessTestHarness::new(AddressBarMotionApp, 800, 480);
    harness.runtime_mut().state_mut().dropdown_open = true;
    harness.runtime_mut().invalidate();
    let _ = harness.step_frame(0.0);
    assert!(
        harness.runtime().has_active_overlay_motions(),
        "AddressBar history dropdown should activate PopupSlide"
    );

    let dirty_mid = harness.runtime_mut().tick(0.05);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let report_mid = harness.runtime_mut().frame(0.0);
    assert_eq!(report_mid.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);

    let _ = harness.advance_ms(120);
    assert!(!harness.runtime().has_active_overlay_motions());
    assert_eq!(harness.runtime_mut().tick(0.016), DirtyFlags::NONE);

    // 关闭下拉 -> 0ms 瞬切清理。
    harness.runtime_mut().state_mut().dropdown_open = false;
    harness.runtime_mut().invalidate();
    let _ = harness.step_frame(0.0);
    assert!(!harness.runtime().has_active_overlay_motions());
}

struct OverflowAndWorkspaceApp {
    overflow_open: bool,
    overflow_anchor_y: f32,
    workspace_flyout_open: bool,
}

impl Application for OverflowAndWorkspaceApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        let viewport = view.viewport_rect();
        view.overflow_menu_trigger(OVERFLOW_TRIGGER_KEY, "More actions");
        if self.overflow_open {
            let anchor = Rect::new(680.0, self.overflow_anchor_y, 32.0, 32.0);
            let items = vec![
                MenuItem::action("Rename"),
                MenuItem::action("Duplicate"),
                MenuItem::action("Delete"),
            ];
            let _ = view.overflow_menu_popup(OVERFLOW_TRIGGER_KEY, anchor, viewport.size, &items);
        }
        if self.workspace_flyout_open {
            let state = TabActionsFlyoutState {
                open: true,
                ..Default::default()
            };
            let widget = TabActionsFlyoutWidget {
                base_key: WORKSPACE_FLYOUT_KEY,
                anchor_rect: Rect::new(12.0, 12.0, 28.0, 28.0),
                viewport,
                vertical_tabs: false,
                can_organize_tabs: false,
                state,
                open_tabs: vec![OpenTabFlyoutEntry {
                    group_id: 1,
                    slot_id: 1,
                    content_id: 1,
                    title: "Main Tab".to_owned(),
                    active: true,
                    pinned: false,
                    color_group: None,
                }],
                recently_closed: Vec::new(),
                external_space_tabs: Vec::new(),
            };
            view.add_with_layout(
                WORKSPACE_FLYOUT_KEY,
                RawNodeDesc::container().absolute().bounds(
                    0.0,
                    0.0,
                    viewport.width(),
                    viewport.height(),
                ),
                widget,
            );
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
}

#[test]
fn settings_overflow_menu_and_workspace_shell_flyout_slide() {
    // 1. settings::overflow_menu 常规向下滑出 + 收敛停表 + 关闭瞬切。
    let mut harness = HeadlessTestHarness::new(
        OverflowAndWorkspaceApp {
            overflow_open: true,
            overflow_anchor_y: 20.0,
            workspace_flyout_open: false,
        },
        800,
        260,
    );
    let _ = harness.step_frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());
    assert!(
        non_zero_slide_tys(harness.runtime())
            .iter()
            .any(|&ty| ty < -1.0),
        "settings::overflow_menu default expansion should use SlideFromTop"
    );
    assert!(
        harness
            .runtime()
            .widget_rect(overflow_menu_item_key(OVERFLOW_TRIGGER_KEY, 0))
            .is_some()
    );
    let _ = overflow_menu_popup_key(OVERFLOW_TRIGGER_KEY);
    let dirty_mid = harness.runtime_mut().tick(0.05);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let rep_mid = harness.runtime_mut().frame(0.0);
    assert_eq!(rep_mid.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);

    let _ = harness.advance_ms(120);
    assert!(!harness.runtime().has_active_overlay_motions());

    // 2. settings::overflow_menu 贴底翻转 -> SlideFromBottom（正偏移）。
    let mut flipped = HeadlessTestHarness::new(
        OverflowAndWorkspaceApp {
            overflow_open: true,
            overflow_anchor_y: 220.0,
            workspace_flyout_open: false,
        },
        800,
        260,
    );
    let _ = flipped.step_frame(0.0);
    assert!(flipped.runtime().has_active_overlay_motions());
    assert!(
        non_zero_slide_tys(flipped.runtime())
            .iter()
            .any(|&ty| ty > 1.0),
        "bottom-flipped settings::overflow_menu should mirror to SlideFromBottom"
    );

    // 3. WorkspaceShell 标签操作浮层（TabActionsFlyoutWidget）接入 PopupSlide 并收敛。
    let mut ws = HeadlessTestHarness::new(
        OverflowAndWorkspaceApp {
            overflow_open: false,
            overflow_anchor_y: 20.0,
            workspace_flyout_open: true,
        },
        800,
        480,
    );
    let _ = ws.step_frame(0.0);
    assert!(
        ws.runtime().has_active_overlay_motions(),
        "WorkspaceShell TabActionsFlyout expansion should activate PopupSlide"
    );
    let _ = ws.advance_ms(170);
    assert!(!ws.runtime().has_active_overlay_motions());
    assert_eq!(ws.runtime_mut().tick(0.016), DirtyFlags::NONE);
}

#[test]
fn live_filter_and_lazy_submenu_height_change_never_replays_animation() {
    // Part A：SearchBox 实时过滤导致列表高度变化（同 panel_key 连续帧）绝不重播动画。
    let mut harness = HeadlessTestHarness::new(
        ComboboxAndSearchApp {
            combo_items: vec![ComboItem::new("a", "Alpha")],
            search_items: vec![
                SearchItem::new("1", "Rust Core"),
                SearchItem::new("2", "Rust GPU"),
                SearchItem::new("3", "Rust Anim"),
                SearchItem::new("4", "Rust Widgets"),
                SearchItem::new("5", "Rust App"),
            ],
        },
        800,
        480,
    );
    let _ = harness.step_frame(0.0);
    let search_rect = harness
        .runtime()
        .widget_rect(SEARCH_KEY)
        .expect("search rect");
    let _ = harness
        .runtime_mut()
        .pointer_down(search_rect.center(), PointerButton::Left);
    let _ = harness
        .runtime_mut()
        .pointer_up(search_rect.center(), PointerButton::Left);
    let _ = harness.runtime_mut().text("Rust");
    let _ = harness.step_frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());

    // 收敛后，继续键入过滤关键字导致条目数从 5 骤减至 1（高度大幅变化）-> 严禁重播动画。
    let _ = harness.advance_ms(170);
    assert!(!harness.runtime().has_active_overlay_motions());
    let _ = harness.runtime_mut().text(" GPU");
    let _ = harness.step_frame(0.0);
    assert!(
        !harness.runtime().has_active_overlay_motions(),
        "live filtering panel height change must not replay entrance animation"
    );

    // Part B：懒加载右键二级子菜单从 `Loading...` 占位回填真实多行条目（同 panel_key）绝不重播动画。
    let lazy_items = vec![
        MenuItem::action("Lazy Folder")
            .with_id("lazy_folder")
            .with_lazy_submenu(true),
        MenuItem::action("Other"),
    ];
    let mut lazy_h = HeadlessTestHarness::new(
        ContextMenuMotionApp::new(OverlayMotionKind::None, lazy_items),
        800,
        600,
    );
    let lazy_token = open_context_menu_harness(&mut lazy_h);
    let _ = lazy_h.step_frame(0.0);
    let row0_center = context_menu_row_center(lazy_h.runtime(), MENU_KEY, 0, 0);
    let _ = lazy_h.runtime_mut().pointer_move(row0_center);
    let _ = lazy_h.step_frame(0.0);
    assert!(lazy_h.runtime().has_active_overlay_motions());

    // 收敛后回填真实 4 条子菜单项（高度从 1 行增至 4 行）-> 严禁重播动画。
    let _ = lazy_h.advance_ms(170);
    assert!(!lazy_h.runtime().has_active_overlay_motions());
    let patched = lazy_h.runtime_mut().state_mut().service.patch_submenu(
        lazy_token,
        &MenuItemId::from("lazy_folder"),
        vec![
            MenuItem::action("Loaded 1"),
            MenuItem::action("Loaded 2"),
            MenuItem::action("Loaded 3"),
            MenuItem::action("Loaded 4"),
        ],
    );
    assert!(
        patched,
        "patch_submenu should populate lazy-loaded submenu items"
    );
    lazy_h.runtime_mut().invalidate();
    let _ = lazy_h.step_frame(0.0);
    assert!(
        !lazy_h.runtime().has_active_overlay_motions(),
        "lazy submenu loading-to-items patch must not replay entrance animation"
    );
}

#[test]
fn mid_frame_hit_testing_targets_settled_rect_without_drift() {
    // 1. Select 下拉在首帧（视觉 offset.y == -12dp）时，最后一个选项的命中矩形必须恒定等于终态落位矩形，
    //    点击其底边内侧 3px（若发生 -12dp 命中漂移必将落空）必须精确命中并完成选择。
    let mut harness = HeadlessTestHarness::new(
        SelectPositionedApp {
            anchor_y: 20.0,
            last_selected_node: None,
        },
        800,
        260,
    );
    let _ = harness.step_frame(0.0);
    let trigger_rect = harness
        .runtime()
        .widget_rect(SELECT_KEY)
        .expect("select trigger rect");
    let _ = harness
        .runtime_mut()
        .pointer_down(trigger_rect.center(), PointerButton::Left);
    let _ = harness
        .runtime_mut()
        .pointer_up(trigger_rect.center(), PointerButton::Left);
    let _ = harness.step_frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());

    let last_opt_key = select_option_key(SELECT_KEY, 3);
    let frame0_opt_bounds = harness
        .runtime()
        .widget_rect(last_opt_key)
        .expect("first-frame last Select option rect should exist");
    assert!(
        non_zero_slide_tys(harness.runtime())
            .iter()
            .any(|&ty| ty <= -11.5),
        "first frame should be at full -12dp visual offset"
    );
    // 推进至中帧（视觉仍处于显著负向偏移），对比终态矩形恒定且真实点击底边内侧 3px 精准命中。
    let _ = harness.runtime_mut().tick(0.02);
    let _ = harness.runtime_mut().frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());
    let mid_tys = non_zero_slide_tys(harness.runtime());
    assert!(
        mid_tys.iter().any(|&ty| ty < -3.5),
        "mid-frame visual offset should remain >3.5px negative, got: {mid_tys:?}"
    );
    let mid_opt_bounds = harness
        .runtime()
        .widget_rect(last_opt_key)
        .expect("mid-frame last Select option rect should exist");
    assert_eq!(
        frame0_opt_bounds, mid_opt_bounds,
        "option layout rect must stay stationary during slide animation"
    );

    // 点击最后一项终态矩形底部内侧 3px 处：必须精准命中并 0ms 瞬切关闭弹层。
    let bottom_edge_click = Vec2::new(mid_opt_bounds.center().x, mid_opt_bounds.max().y - 3.0);
    let _ = harness
        .runtime_mut()
        .pointer_down(bottom_edge_click, PointerButton::Left);
    let _ = harness
        .runtime_mut()
        .pointer_up(bottom_edge_click, PointerButton::Left);
    let _ = harness.step_frame(0.0);
    assert_eq!(
        harness.runtime().app().last_selected_node,
        Some(last_opt_key),
        "mid-frame click near settled rect bottom edge must hit target option"
    );
    // 关闭当帧：命中区域立即释放，同时允许只读 Ghost 在 <= 120ms 内平滑退场并精确停表。
    assert!(
        harness.runtime().has_active_overlay_motions(),
        "closing Select with PopupSlide should play readonly exit ghost"
    );
    let _ = harness.advance_ms(140);
    assert!(
        !harness.runtime().has_active_overlay_motions(),
        "Select exit ghost should converge and stop cleanly"
    );
    assert_eq!(harness.runtime_mut().tick(0.016), DirtyFlags::NONE);
}

#[test]
fn dismiss_by_click_escape_and_light_dismiss_releases_hit_and_converges_ghost() {
    // 1. Escape 关闭当帧释放命中并触发退场 Ghost，<= 140ms 精确收敛停表。
    let mut h_esc = HeadlessTestHarness::new(
        SelectPositionedApp {
            anchor_y: 20.0,
            last_selected_node: None,
        },
        800,
        260,
    );
    let _ = h_esc.step_frame(0.0);
    let r = h_esc.runtime().widget_rect(SELECT_KEY).expect("rect");
    let _ = h_esc
        .runtime_mut()
        .pointer_down(r.center(), PointerButton::Left);
    let _ = h_esc
        .runtime_mut()
        .pointer_up(r.center(), PointerButton::Left);
    let _ = h_esc.step_frame(0.0);
    let _ = h_esc.advance_ms(50);
    assert!(h_esc.runtime().has_active_overlay_motions());

    let _ = h_esc
        .runtime_mut()
        .key(AppKey::Escape, true, Modifiers::default());
    let _ = h_esc.step_frame(0.0);
    assert!(
        h_esc
            .runtime()
            .widget_rect(select_option_key(SELECT_KEY, 0))
            .is_none(),
        "Escape must release Select option HitRegions immediately on close frame"
    );
    assert!(h_esc.runtime().has_active_overlay_motions());
    let _ = h_esc.advance_ms(140);
    assert!(!h_esc.runtime().has_active_overlay_motions());
    assert_eq!(h_esc.runtime_mut().tick(0.016), DirtyFlags::NONE);

    // 2. 外部轻关闭（Light-Dismiss）当帧释放命中并收敛停表。
    let mut h_light = HeadlessTestHarness::new(
        SelectPositionedApp {
            anchor_y: 20.0,
            last_selected_node: None,
        },
        800,
        260,
    );
    let _ = h_light.step_frame(0.0);
    let r2 = h_light.runtime().widget_rect(SELECT_KEY).expect("rect");
    let _ = h_light
        .runtime_mut()
        .pointer_down(r2.center(), PointerButton::Left);
    let _ = h_light
        .runtime_mut()
        .pointer_up(r2.center(), PointerButton::Left);
    let _ = h_light.step_frame(0.0);
    let _ = h_light.advance_ms(50);
    assert!(h_light.runtime().has_active_overlay_motions());

    let outside = Vec2::new(760.0, 240.0);
    let _ = h_light
        .runtime_mut()
        .pointer_down(outside, PointerButton::Left);
    let _ = h_light
        .runtime_mut()
        .pointer_up(outside, PointerButton::Left);
    let _ = h_light.step_frame(0.0);
    assert!(
        h_light
            .runtime()
            .widget_rect(select_option_key(SELECT_KEY, 0))
            .is_none(),
        "light-dismiss must release Select option HitRegions immediately on close frame"
    );
    assert!(h_light.runtime().has_active_overlay_motions());
    let _ = h_light.advance_ms(140);
    assert!(!h_light.runtime().has_active_overlay_motions());
    assert_eq!(h_light.runtime_mut().tick(0.016), DirtyFlags::NONE);

    // 3. 点击右键二级子菜单项当帧释放菜单并收敛停表。
    let mut h_menu = HeadlessTestHarness::new(
        ContextMenuMotionApp::nested_three_level(OverlayMotionKind::None),
        800,
        600,
    );
    let _ = open_context_menu_harness(&mut h_menu);
    let _ = h_menu.step_frame(0.0);
    let row0_center = context_menu_row_center(h_menu.runtime(), MENU_KEY, 0, 0);
    let _ = h_menu.runtime_mut().pointer_move(row0_center);
    let _ = h_menu.step_frame(0.0);
    let _ = h_menu.advance_ms(40);
    assert!(h_menu.runtime().has_active_overlay_motions());

    let target = context_menu_row_center(h_menu.runtime(), MENU_KEY, 1, 1);
    let _ = h_menu
        .runtime_mut()
        .pointer_down(target, PointerButton::Left);
    let _ = h_menu.runtime_mut().pointer_up(target, PointerButton::Left);
    let _ = h_menu.step_frame(0.0);
    assert_eq!(h_menu.runtime().state().clicked_paths, vec![vec![0, 1]]);
    assert!(h_menu.runtime().has_active_overlay_motions());
    let _ = h_menu.advance_ms(140);
    assert!(!h_menu.runtime().has_active_overlay_motions());
    assert_eq!(h_menu.runtime_mut().tick(0.016), DirtyFlags::NONE);
}

#[test]
fn motion_policy_snap_and_category_isolation_matrix() {
    let snap_policies = [
        ("reduced_motion", MotionPolicy::reduced()),
        ("master_disabled", MotionPolicy::disabled()),
        (
            "movement_and_fade_disabled",
            MotionPolicy::normal()
                .with_category(
                    MotionCategory::Movement,
                    CategoryMotionPolicy::new(false, 1.0),
                )
                .with_category(
                    MotionCategory::SurfaceFade,
                    CategoryMotionPolicy::new(false, 1.0),
                ),
        ),
    ];

    for (label, policy) in snap_policies {
        let mut harness = HeadlessTestHarness::new(
            FlyoutMotionApp {
                open: true,
                motion: OverlayMotionKind::PopupSlide,
                anchor_y: 20.0,
            },
            800,
            320,
        );
        harness.runtime_mut().set_motion_policy(policy);
        let _ = harness.step_frame(0.0);
        assert!(
            !harness.runtime().has_active_overlay_motions(),
            "policy {label} should snap in 0ms with zero active overlay motions"
        );
        assert!(
            !harness.runtime().has_active_animations(),
            "policy {label} must not keep animation loop active"
        );
        assert!(
            non_zero_slide_tys(harness.runtime()).is_empty(),
            "policy {label} must not inject slide transform"
        );
        *harness.runtime_mut().state_mut() = false;
        harness.runtime_mut().invalidate();
        let _ = harness.step_frame(0.0);
        assert!(
            !harness.runtime().has_active_overlay_motions(),
            "policy {label} must not play exit ghost on close"
        );
    }

    // 仅关闭 Movement、保留 SurfaceFade：正交退化位移与裁剪，但淡入仍活跃。
    let move_off_fade_on = MotionPolicy::normal().with_category(
        MotionCategory::Movement,
        CategoryMotionPolicy::new(false, 1.0),
    );
    let mut h_fade_only = HeadlessTestHarness::new(
        FlyoutMotionApp {
            open: true,
            motion: OverlayMotionKind::PopupSlide,
            anchor_y: 20.0,
        },
        800,
        320,
    );
    h_fade_only
        .runtime_mut()
        .set_motion_policy(move_off_fade_on);
    let _ = h_fade_only.step_frame(0.0);
    assert!(
        h_fade_only.runtime().has_active_overlay_motions(),
        "SurfaceFade should still animate when only Movement is disabled"
    );
    assert!(
        non_zero_slide_tys(h_fade_only.runtime()).is_empty(),
        "Movement disabled must not emit slide translation"
    );
    let _ = h_fade_only.advance_ms(170);
    assert!(!h_fade_only.runtime().has_active_overlay_motions());

    // SurfaceFade 关闭但 Movement 开启时，仍应正常滑出并收敛。
    let fade_off_move_on = MotionPolicy::normal().with_category(
        MotionCategory::SurfaceFade,
        CategoryMotionPolicy::new(false, 1.0),
    );
    let mut harness = HeadlessTestHarness::new(
        FlyoutMotionApp {
            open: true,
            motion: OverlayMotionKind::PopupSlide,
            anchor_y: 20.0,
        },
        800,
        320,
    );
    harness.runtime_mut().set_motion_policy(fade_off_move_on);
    let _ = harness.step_frame(0.0);
    assert!(
        harness.runtime().has_active_overlay_motions(),
        "PopupSlide (Movement) should still animate when only SurfaceFade is disabled"
    );
    assert!(
        non_zero_slide_tys(harness.runtime())
            .iter()
            .any(|&ty| ty < -1.0)
    );
    let _ = harness.advance_ms(170);
    assert!(!harness.runtime().has_active_overlay_motions());
    assert_eq!(harness.runtime_mut().tick(0.016), DirtyFlags::NONE);
}

#[test]
fn flyout_close_replays_exit_ghost_on_paint_only_tier1_zero_layout_and_converges() {
    let mut harness = HeadlessTestHarness::new(
        FlyoutMotionApp {
            open: true,
            motion: OverlayMotionKind::PopupSlide,
            anchor_y: 20.0,
        },
        800,
        320,
    );
    let _ = harness.step_frame(0.0);
    let _ = harness.advance_ms(170);
    assert!(!harness.runtime().has_active_overlay_motions());
    let settled_prims = harness.runtime().scene().primitives.len();
    let settled_backdrops = harness.runtime().scene().backdrops.len();

    // 关闭 Flyout：活体与 HitRegion 当帧释放，只读 Ghost 开始退场重放且零新增 backdrop。
    *harness.runtime_mut().state_mut() = false;
    harness.runtime_mut().invalidate();
    let close_rep = harness.step_frame(0.0);
    let close_backdrops = close_rep.backdrops.len();
    assert!(
        harness.runtime().has_active_overlay_motions(),
        "closing Flyout should activate readonly exit ghost"
    );
    assert!(
        harness.runtime().widget_rect(FLYOUT_KEY).is_none(),
        "closing Flyout must release live node/HitRegion immediately"
    );
    assert!(
        close_backdrops < settled_backdrops || close_backdrops == 0,
        "exit ghost must not keep/add live BackdropRequest tiers"
    );
    assert!(
        harness.runtime().scene().primitives.len() >= settled_prims.saturating_sub(2)
            || !non_zero_slide_tys(harness.runtime()).is_empty(),
        "close frame must replay readonly exit ghost primitives"
    );

    // 仅由 overlay_motion 活跃置位 DirtyFlags::PAINT 时，Paint 路径必须命中 Tier1ZeroLayout 并继续重放 Ghost。
    let dirty_mid = harness.runtime_mut().tick(0.05);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let mid_rep = harness.runtime_mut().frame(0.0);
    assert_eq!(mid_rep.cpu_redraw_tier, CpuRedrawTier::Tier1ZeroLayout);
    assert!(harness.runtime().has_active_overlay_motions());
    let mid_tys = non_zero_slide_tys(harness.runtime());
    assert!(
        mid_tys.iter().any(|&ty| ty < -0.5),
        "Paint-only Tier1ZeroLayout frame must actively replay moving exit ghost, got: {mid_tys:?}"
    );
    assert!(
        mid_rep.backdrops.len() <= unbound_gpu::MAX_BACKDROP_TIERS,
        "exit ghost must never exceed MAX_BACKDROP_TIERS"
    );

    // 推进至收敛 -> 停表为 DirtyFlags::NONE 且无残留 Ghost。
    let _ = harness.advance_ms(120);
    assert!(!harness.runtime().has_active_overlay_motions());
    assert!(!harness.runtime().has_active_animations());
    assert_eq!(harness.runtime_mut().tick(0.016), DirtyFlags::NONE);
    assert!(non_zero_slide_tys(harness.runtime()).is_empty());
}

#[test]
fn flyout_rapid_open_close_reopen_reverses_and_respects_backdrop_budget() {
    let mut harness = HeadlessTestHarness::new(
        FlyoutMotionApp {
            open: true,
            motion: OverlayMotionKind::PopupSlide,
            anchor_y: 20.0,
        },
        800,
        320,
    );
    // 连续快速开关 5 次（> MAX_BACKDROP_TIERS = 4），不得触发 tier 预算断言，且同键重开可平滑衔接。
    for _ in 0..5 {
        *harness.runtime_mut().state_mut() = true;
        harness.runtime_mut().invalidate();
        let rep_open = harness.step_frame(0.0);
        assert!(rep_open.backdrops.len() <= unbound_gpu::MAX_BACKDROP_TIERS);
        let _ = harness.advance_ms(40);

        *harness.runtime_mut().state_mut() = false;
        harness.runtime_mut().invalidate();
        let rep_close = harness.step_frame(0.0);
        assert!(rep_close.backdrops.len() <= unbound_gpu::MAX_BACKDROP_TIERS);
        let _ = harness.advance_ms(30);
    }
    *harness.runtime_mut().state_mut() = true;
    harness.runtime_mut().invalidate();
    let _ = harness.step_frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());
    let _ = harness.advance_ms(200);
    assert!(!harness.runtime().has_active_overlay_motions());
    assert_eq!(harness.runtime_mut().tick(0.016), DirtyFlags::NONE);
}

#[test]
fn submenu_close_exit_ghost_preserves_glyph_payload_uvs() {
    let mut harness = HeadlessTestHarness::new(
        ContextMenuMotionApp::nested_three_level(OverlayMotionKind::None),
        800,
        600,
    );
    let _ = open_context_menu_harness(&mut harness);
    let _ = harness.step_frame(0.0);

    // 悬停一级菜单第 0 行（Branch A）展开二级子菜单并推进至静息终态。
    let row0_center = context_menu_row_center(harness.runtime(), MENU_KEY, 0, 0);
    let row2_center = context_menu_row_center(harness.runtime(), MENU_KEY, 0, 2);
    let _ = harness.runtime_mut().pointer_move(row0_center);
    let _ = harness.step_frame(0.0);
    let _ = harness.advance_ms(170);
    assert!(!harness.runtime().has_active_overlay_motions());

    let level_rects = harness.runtime().context_menu_level_rects(MENU_KEY);
    assert_eq!(level_rects.len(), 2, "level-2 submenu must be open");
    let sub_rect = level_rects[1];

    // 记录二级子菜单在关闭前每个字形图元的精确位置与图集 UV 载荷。
    let mut expected_glyphs = Vec::new();
    {
        let scene = harness.runtime().scene();
        for prim in &scene.primitives {
            if matches!(
                prim.prim_type(),
                unbound_gpu::data::PrimType::Glyph | unbound_gpu::data::PrimType::GlyphColor
            ) && prim.local_pos[0] >= sub_rect.origin.x - 1.0
                && prim.local_pos[0] <= sub_rect.max().x + 1.0
                && prim.local_pos[1] >= sub_rect.origin.y - 1.0
                && prim.local_pos[1] <= sub_rect.max().y + 1.0
            {
                let payload = scene.payloads[prim.extra_payload_idx as usize];
                expected_glyphs.push((
                    prim.local_pos,
                    prim.size,
                    prim.border_token_or_tex,
                    payload,
                ));
            }
        }
    }
    assert!(
        !expected_glyphs.is_empty(),
        "open level-2 submenu must emit glyph primitives"
    );

    // 移至一级菜单无子菜单的普通行（第 2 行）触发二级子菜单退场 Ghost 动画。
    let _ = harness.runtime_mut().pointer_move(row2_center);
    let _ = harness.step_frame(0.0);
    let _ = harness.runtime_mut().tick(0.03);
    let _ = harness.runtime_mut().frame(0.0);
    assert!(
        harness.runtime().has_active_overlay_motions(),
        "closing submenu must activate exit ghost animation"
    );

    let scene = harness.runtime().scene();
    let mut replayed_glyphs = Vec::new();
    for prim in &scene.primitives {
        if matches!(
            prim.prim_type(),
            unbound_gpu::data::PrimType::Glyph | unbound_gpu::data::PrimType::GlyphColor
        ) && prim.local_pos[0] >= sub_rect.origin.x - 1.0
            && prim.local_pos[0] <= sub_rect.max().x + 1.0
            && prim.local_pos[1] >= sub_rect.origin.y - 1.0
            && prim.local_pos[1] <= sub_rect.max().y + 1.0
        {
            let idx = prim.extra_payload_idx as usize;
            assert!(
                idx < scene.payloads.len(),
                "replayed submenu glyph extra_payload_idx {idx} out of bounds (payloads len {})",
                scene.payloads.len()
            );
            replayed_glyphs.push((
                prim.local_pos,
                prim.size,
                prim.border_token_or_tex,
                scene.payloads[idx],
            ));
        }
    }
    assert_eq!(
        replayed_glyphs.len(),
        expected_glyphs.len(),
        "replayed exit ghost must preserve all submenu glyphs"
    );
    for (i, (got, want)) in replayed_glyphs
        .iter()
        .zip(expected_glyphs.iter())
        .enumerate()
    {
        assert_eq!(
            (got.0, got.1, got.2, got.3.p0, got.3.p1),
            (want.0, want.1, want.2, want.3.p0, want.3.p1),
            "replayed submenu glyph #{i} UV payload corrupted during exit ghost"
        );
    }
}

#[test]
fn flyout_dropdown_close_exit_ghost_preserves_glyph_payload_uvs() {
    let mut harness = HeadlessTestHarness::new(
        FlyoutMotionApp {
            open: true,
            motion: OverlayMotionKind::PopupSlide,
            anchor_y: 20.0,
        },
        800,
        320,
    );
    let _ = harness.step_frame(0.0);
    let _ = harness.advance_ms(170);
    assert!(!harness.runtime().has_active_overlay_motions());

    let flyout_rect = harness
        .runtime()
        .widget_rect(FLYOUT_KEY)
        .expect("open flyout must have laid-out rect");
    let mut expected_glyphs = Vec::new();
    {
        let scene = harness.runtime().scene();
        for prim in &scene.primitives {
            if matches!(
                prim.prim_type(),
                unbound_gpu::data::PrimType::Glyph | unbound_gpu::data::PrimType::GlyphColor
            ) && prim.local_pos[0] >= flyout_rect.origin.x - 1.0
                && prim.local_pos[0] <= flyout_rect.max().x + 1.0
                && prim.local_pos[1] >= flyout_rect.origin.y - 1.0
                && prim.local_pos[1] <= flyout_rect.max().y + 1.0
            {
                let payload = scene.payloads[prim.extra_payload_idx as usize];
                expected_glyphs.push((
                    prim.local_pos,
                    prim.size,
                    prim.border_token_or_tex,
                    payload,
                ));
            }
        }
    }
    assert!(
        !expected_glyphs.is_empty(),
        "open flyout dropdown must emit glyph primitives"
    );

    // 关闭 Flyout 触发退场 Ghost 动画。
    *harness.runtime_mut().state_mut() = false;
    harness.runtime_mut().invalidate();
    let _ = harness.step_frame(0.0);
    let _ = harness.runtime_mut().tick(0.03);
    let _ = harness.runtime_mut().frame(0.0);
    assert!(harness.runtime().has_active_overlay_motions());

    let scene = harness.runtime().scene();
    let mut replayed_glyphs = Vec::new();
    for prim in &scene.primitives {
        if matches!(
            prim.prim_type(),
            unbound_gpu::data::PrimType::Glyph | unbound_gpu::data::PrimType::GlyphColor
        ) && prim.local_pos[0] >= flyout_rect.origin.x - 1.0
            && prim.local_pos[0] <= flyout_rect.max().x + 1.0
            && prim.local_pos[1] >= flyout_rect.origin.y - 1.0
            && prim.local_pos[1] <= flyout_rect.max().y + 1.0
        {
            let idx = prim.extra_payload_idx as usize;
            assert!(
                idx < scene.payloads.len(),
                "replayed flyout glyph extra_payload_idx {idx} out of bounds (payloads len {})",
                scene.payloads.len()
            );
            replayed_glyphs.push((
                prim.local_pos,
                prim.size,
                prim.border_token_or_tex,
                scene.payloads[idx],
            ));
        }
    }
    assert_eq!(replayed_glyphs.len(), expected_glyphs.len());
    for (i, (got, want)) in replayed_glyphs
        .iter()
        .zip(expected_glyphs.iter())
        .enumerate()
    {
        assert_eq!(
            (got.0, got.1, got.2, got.3.p0, got.3.p1),
            (want.0, want.1, want.2, want.3.p0, want.3.p1),
            "replayed flyout glyph #{i} UV payload corrupted during exit ghost"
        );
    }
}
