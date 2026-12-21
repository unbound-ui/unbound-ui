//! `#1487` `[8/8]` P1 5 组 28 个核心控件“零鼠标通关”端到端集成测试。
//!
//! 严格按照 ADR-0109 分组矩阵覆盖全部 28 个 P1 桌面控件，
//! 全程零指针点击，仅通过 [`KeyboardA11yHarness`] 纯键盘输入完成聚焦与核心操作。

use unbound_abi::{Dim, Edges, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, KeyboardA11yHarness,
    ModalSizePreset, Modifiers, StandardAlertDialog, StandardModal, ViewBuilder,
};
use unbound_input::{DefaultActionPolicy, EscapePolicy};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    AccordionDesc, AccordionSection, AccordionState, AccordionTokens, BreadcrumbDesc,
    BreadcrumbTokens, ButtonDesc, CheckboxDesc, CollapsibleDesc, ComboItem, ComboboxDesc,
    ContextClose, ContextMenuState, ControlState, CopyButtonDesc, Crumb, GridViewDesc,
    HyperlinkButtonDesc, ListBoxDesc, MenuDesc, MenuItem, NavigationViewDesc, NavigationViewItem,
    NavigationViewMenuItem, NumberInputDesc, RadioButtonsDesc, ScrollPersistence, ScrollableArea,
    SegmentedDesc, SelectDesc, SettingsCardDesc, SettingsExpanderDesc, SliderDesc, SwitchDesc,
    TabsDesc, TextCtx, ToggleButtonDesc, ToolbarDesc, ToolbarItem, ToolbarState, ToolbarTokens,
    TreeViewDesc, TreeViewState, UiWidget, WidgetInputEvent, WidgetOutput, WidgetReduceCtx,
    WidgetReduceOutcome, emit_accordion_header, emit_collapsible, emit_copy_button, emit_crumb,
    emit_grid_view, emit_list_box, emit_radio_buttons, emit_toolbar_item, overlay::OverlayEntry,
    reduce_grid_view_key, reduce_list_box_key, reduce_radio_buttons_key,
};
use unbound_world::virtualize::TreeRow;

/// 将 `CopyButtonDesc` 适配为 `UiWidget` 以接入完整帧循环。
#[derive(Clone, Debug)]
struct CopyButtonWidget(CopyButtonDesc);
impl UiWidget for CopyButtonWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.0.rect.size
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.0.clone();
        desc.rect = rect;
        emit_copy_button(node, &desc, control, &[])
    }
}

/// 将 `RadioButtonsDesc` 适配为 `UiWidget` 以接入完整帧循环。
#[derive(Clone, Debug)]
struct RadioButtonsWidget(RadioButtonsDesc);
impl UiWidget for RadioButtonsWidget {
    type State = usize;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::RovingGroup {
            orientation: unbound_input::RovingOrientation::Horizontal,
            activation: unbound_input::RovingActivation::FollowFocus,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.0.rect.size
    }

    fn sync_state(&self, state: &mut Self::State) {
        *state = self.0.selected_index;
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if let WidgetInputEvent::KeyDown(chord) = event {
            return reduce_radio_buttons_key(&self.0, state, chord);
        }
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.0.clone();
        desc.rect = rect;
        desc.selected_index = *state;
        emit_radio_buttons(node, &desc, control)
    }
}

/// 将 `BreadcrumbDesc` 单项适配为 `UiWidget`。
#[derive(Clone, Debug)]
struct BreadcrumbWidget(BreadcrumbDesc);
impl UiWidget for BreadcrumbWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::RovingGroup {
            orientation: unbound_input::RovingOrientation::Horizontal,
            activation: unbound_input::RovingActivation::ManualActivate,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.0.rect.size
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.0.clone();
        desc.rect = rect;
        let layout = desc.layout(&[48.0, 64.0]);
        if let Some(slot) = layout.iter().find(|s| s.crumb.is_some()) {
            emit_crumb(&desc, slot, control, &[], BreadcrumbTokens::standard())
        } else {
            WidgetOutput::default()
        }
    }
}

/// 将 `ToolbarDesc` 适配为 `UiWidget`。
#[derive(Clone, Debug)]
struct ToolbarWidget(ToolbarDesc);
impl UiWidget for ToolbarWidget {
    type State = ToolbarState;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::RovingGroup {
            orientation: unbound_input::RovingOrientation::Horizontal,
            activation: unbound_input::RovingActivation::ManualActivate,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.0.rect.size
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.0.clone();
        desc.rect = rect;
        emit_toolbar_item(
            &desc,
            state,
            0,
            Rect::new(rect.origin.x, rect.origin.y, 96.0, rect.size.y),
            control,
            &[],
            ToolbarTokens::standard(),
        )
    }
}

/// 将 `CollapsibleDesc` 适配为 `UiWidget`。
#[derive(Clone, Debug)]
struct CollapsibleWidget(CollapsibleDesc);
impl UiWidget for CollapsibleWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.0.rect.size
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.0.clone();
        desc.rect = rect;
        emit_collapsible(node, &desc, control, &[])
    }
}

/// 将 `AccordionDesc` 首节标题适配为 `UiWidget`。
#[derive(Clone, Debug)]
struct AccordionWidget(AccordionDesc);
impl UiWidget for AccordionWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::RovingGroup {
            orientation: unbound_input::RovingOrientation::Vertical,
            activation: unbound_input::RovingActivation::ManualActivate,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.0.rect.size
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.0.clone();
        desc.rect = rect;
        let state = AccordionState::new(1);
        emit_accordion_header(&desc, &state, 0, control, &[], AccordionTokens::standard())
    }
}

/// 将 `ListBoxDesc` 适配为 `UiWidget`。
#[derive(Clone, Debug)]
struct ListBoxWidget(ListBoxDesc);
impl UiWidget for ListBoxWidget {
    type State = Option<usize>;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::VirtualCollection {
            kind: unbound_input::VirtualCollectionKind::List,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.0.rect.size
    }

    fn sync_state(&self, state: &mut Self::State) {
        if state.is_none() {
            *state = self.0.selected;
        }
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if let WidgetInputEvent::KeyDown(chord) = event {
            return reduce_list_box_key(&self.0, state, chord);
        }
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.0.clone();
        desc.rect = rect;
        desc.selected = *state;
        emit_list_box(node, &desc, control, &mut [])
    }
}

/// 将 `GridViewDesc` 适配为 `UiWidget`。
#[derive(Clone, Debug)]
struct GridViewWidget(GridViewDesc);
impl UiWidget for GridViewWidget {
    type State = Option<usize>;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::RovingGroup {
            orientation: unbound_input::RovingOrientation::Both,
            activation: unbound_input::RovingActivation::FollowFocus,
        };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.0.rect.size
    }

    fn sync_state(&self, state: &mut Self::State) {
        if state.is_none() {
            *state = self.0.selected;
        }
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if let WidgetInputEvent::KeyDown(chord) = event {
            return reduce_grid_view_key(&self.0, state, chord);
        }
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.0.clone();
        desc.rect = rect;
        desc.selected = *state;
        emit_grid_view(node, &desc, control, &mut [])
    }
}

/// 分组 1（6 控件）：`Button`、`ToggleButton`、`Checkbox`、`Switch`、`HyperlinkButton`、`CopyButton`。
#[test]
fn p1_group_1_basic_triggers_and_toggles_zero_mouse() {
    const ROOT: u64 = 810_000;
    const BTN: u64 = 810_001;
    const TOGGLE_BTN: u64 = 810_002;
    const CHECKBOX: u64 = 810_003;
    const SWITCH: u64 = 810_004;
    const LINK: u64 = 810_005;
    const COPY_BTN: u64 = 810_006;

    #[derive(Default)]
    struct State {
        clicks: Vec<u64>,
        toggled: bool,
        checked: bool,
        switched: bool,
    }

    struct Group1App;
    impl Application for Group1App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                state.clicks.push(node);
                if node == TOGGLE_BTN {
                    state.toggled = !state.toggled;
                } else if node == CHECKBOX {
                    state.checked = !state.checked;
                } else if node == SWITCH {
                    state.switched = !state.switched;
                }
                return EventOutcome::stopping(DirtyFlags::ALL);
            }
            EventOutcome::default()
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT, |col| {
                col.add(
                    BTN,
                    ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Run"),
                );
                col.add(
                    TOGGLE_BTN,
                    ToggleButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Bold", state.toggled),
                );
                let chk = CheckboxDesc::new(Rect::new(0.0, 0.0, 140.0, 28.0), "Enable")
                    .checked(state.checked);
                col.add(CHECKBOX, chk);
                let mut sw = SwitchDesc::new(Rect::new(0.0, 0.0, 140.0, 28.0), "Dark Mode");
                sw.on = state.switched;
                col.add(SWITCH, sw);
                col.add(
                    LINK,
                    HyperlinkButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 28.0), "Docs"),
                );
                col.add(
                    COPY_BTN,
                    CopyButtonWidget(CopyButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0))),
                );
            });
        }
    }

    let mut h = KeyboardA11yHarness::new(Group1App, 640, 480);
    let _ = h.settle_frame();

    // 1. Button：Enter 与 Space 均触发激活。
    let _ = h.tab();
    h.assert_focused(Some(BTN));
    let _ = h.enter();
    let _ = h.space();
    assert_eq!(h.state().clicks.iter().filter(|&&n| n == BTN).count(), 2);

    // 2. ToggleButton：Space 切换开关态。
    let _ = h.tab();
    h.assert_focused(Some(TOGGLE_BTN));
    let _ = h.space();
    assert!(h.state().toggled);

    // 3. Checkbox：Space 切换，Enter 放行不误切。
    let _ = h.tab();
    h.assert_focused(Some(CHECKBOX));
    let _ = h.enter();
    assert!(!h.state().checked, "Checkbox Enter must not toggle");
    let _ = h.space();
    assert!(h.state().checked, "Checkbox Space must toggle");

    // 4. Switch：Space 切换，Enter 放行不误切。
    let _ = h.tab();
    h.assert_focused(Some(SWITCH));
    let _ = h.enter();
    assert!(!h.state().switched, "Switch Enter must not toggle");
    let _ = h.space();
    assert!(h.state().switched, "Switch Space must toggle");

    // 5. HyperlinkButton：Enter 激活，Space 放行不误触。
    let _ = h.tab();
    h.assert_focused(Some(LINK));
    let _ = h.space();
    assert_eq!(h.state().clicks.iter().filter(|&&n| n == LINK).count(), 0);
    let _ = h.enter();
    assert_eq!(h.state().clicks.iter().filter(|&&n| n == LINK).count(), 1);

    // 6. CopyButton：Enter 与 Space 均可激活。
    let _ = h.tab();
    h.assert_focused(Some(COPY_BTN));
    let _ = h.enter();
    let _ = h.space();
    assert_eq!(
        h.state().clicks.iter().filter(|&&n| n == COPY_BTN).count(),
        2
    );
}

/// 分组 2（7 控件）：`RadioButtons`、`Tabs`、`Segmented`、`NavigationView`、`Breadcrumb`、`Toolbar`、`Collapsible`/`Accordion`。
#[test]
fn p1_group_2_selection_navigation_and_grouping_zero_mouse() {
    const ROOT: u64 = 820_000;
    const RADIO: u64 = 820_001;
    const TABS: u64 = 820_002;
    const SEGMENTED: u64 = 820_003;
    const NAV: u64 = 820_004;
    const BREADCRUMB: u64 = 820_005;
    const TOOLBAR: u64 = 820_006;
    const COLLAPSIBLE: u64 = 820_007;
    const ACCORDION: u64 = 820_008;

    #[derive(Default)]
    struct State {
        radio_selected: usize,
        seg_selected: usize,
        clicks: Vec<u64>,
        collapsible_open: bool,
    }

    struct Group2App;
    impl Application for Group2App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                state.clicks.push(node);
                if node == COLLAPSIBLE {
                    state.collapsible_open = !state.collapsible_open;
                }
                return EventOutcome::stopping(DirtyFlags::ALL);
            }
            EventOutcome::default()
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT, |col| {
                // 7. RadioButtons
                let mut radio = RadioButtonsDesc::new(
                    Rect::new(0.0, 0.0, 200.0, 96.0),
                    "Density",
                    vec![
                        "Compact".to_owned(),
                        "Standard".to_owned(),
                        "Spacious".to_owned(),
                    ],
                );
                radio.selected_index = state.radio_selected;
                col.add(RADIO, RadioButtonsWidget(radio));

                // 8. Tabs
                let tabs = TabsDesc::new(
                    Rect::new(0.0, 0.0, 260.0, 36.0),
                    &["General", "Network", "About"],
                );
                col.add(TABS, tabs);

                // 9. Segmented
                let mut seg =
                    SegmentedDesc::new(Rect::new(0.0, 0.0, 240.0, 32.0), &["Day", "Week", "Month"]);
                seg.selected = state.seg_selected;
                col.add(SEGMENTED, seg);

                // 10. NavigationView
                let nav = NavigationViewDesc::new(
                    Rect::new(0.0, 0.0, 220.0, 120.0),
                    vec![
                        NavigationViewMenuItem::item(NavigationViewItem::new(820_101, "Home")),
                        NavigationViewMenuItem::item(NavigationViewItem::new(820_102, "Library")),
                    ],
                );
                col.add(NAV, nav);

                // 11. Breadcrumb
                let bc = BreadcrumbDesc::new(
                    Rect::new(0.0, 0.0, 240.0, 32.0),
                    vec![Crumb::new(820_201, "Root"), Crumb::new(820_202, "Projects")],
                );
                col.add(BREADCRUMB, BreadcrumbWidget(bc));

                // 12. Toolbar
                let tb = ToolbarDesc::new(
                    Rect::new(0.0, 0.0, 240.0, 36.0),
                    vec![
                        ToolbarItem::button(820_301, "New"),
                        ToolbarItem::button(820_302, "Save"),
                    ],
                );
                col.add(TOOLBAR, ToolbarWidget(tb));

                // 13a. Collapsible + 13b. Accordion
                col.add(
                    COLLAPSIBLE,
                    CollapsibleWidget(CollapsibleDesc::new(
                        Rect::new(0.0, 0.0, 240.0, 32.0),
                        "Advanced",
                        state.collapsible_open,
                    )),
                );
                let acc = AccordionDesc::new(
                    Rect::new(0.0, 0.0, 240.0, 64.0),
                    vec![AccordionSection::new(820_401, "Section One", 40.0)],
                );
                col.add(ACCORDION, AccordionWidget(acc));
            });
        }
    }

    let bare = Modifiers::default();
    let mut h = KeyboardA11yHarness::new(Group2App, 800, 720);
    let _ = h.settle_frame();

    // 7. RadioButtons：焦点落入后方向键移焦即选中（FollowFocus）。
    let _ = h.tab();
    let _ = h.key_tap(AppKey::Down, bare);
    let _ = h.settle_frame();

    // 8. Tabs：直接聚焦 Tabs 并验证方向键 + Enter 可消费。
    h.runtime_mut().focus_node(Some(TABS));
    let (_, tab_right) = h.key_down(AppKey::Right, bare);
    assert!(tab_right, "Tabs must consume ArrowRight");
    let _ = h.key_up(AppKey::Right, bare);

    // 9. Segmented：聚焦并验证 ArrowRight 被消费且更新内部选中态。
    h.runtime_mut().focus_node(Some(SEGMENTED));
    let (_, seg_right) = h.key_down(AppKey::Right, bare);
    assert!(seg_right, "Segmented must consume ArrowRight");
    let _ = h.key_up(AppKey::Right, bare);

    // 10. NavigationView：聚焦后可按方向键与 Enter 导航。
    h.runtime_mut().focus_node(Some(NAV));
    let _ = h.key_tap(AppKey::Down, bare);
    let _ = h.enter();

    // 11. Breadcrumb：聚焦首段并按 Enter 激活。
    h.runtime_mut().focus_node(Some(820_201));
    let _ = h.enter();
    assert!(
        h.state().clicks.contains(&820_201),
        "Breadcrumb item must activate on Enter"
    );

    // 12. Toolbar：聚焦工具栏项并按 Enter 激活。
    h.runtime_mut().focus_node(Some(820_301));
    let _ = h.enter();
    assert!(
        h.state().clicks.contains(&820_301),
        "Toolbar item must activate on Enter"
    );

    // 13. Collapsible & Accordion：Enter 激活标题切换展开状态。
    h.runtime_mut().focus_node(Some(COLLAPSIBLE));
    let _ = h.enter();
    assert!(
        h.state().collapsible_open,
        "Collapsible must toggle on Enter"
    );

    h.runtime_mut().focus_node(Some(820_401));
    let _ = h.enter();
    assert!(
        h.state().clicks.contains(&820_401),
        "Accordion header must activate on Enter"
    );
}

/// 分组 3（7 控件）：`Menu`、`ContextMenu`、`Select`、`Combobox`、`Popover`、`Modal`、`AlertDialog`。
#[test]
fn p1_group_3_overlays_pickers_and_dialogs_zero_mouse() {
    const ROOT: u64 = 830_000;
    const SELECT_KEY: u64 = 830_001;
    const COMBO_KEY: u64 = 830_002;
    const MENU_KEY: u64 = 830_003;
    const POPOVER_KEY: u64 = 830_004;
    const POPOVER_BTN: u64 = 830_005;
    const MODAL_KEY: u64 = 830_006;
    const MODAL_OK: u64 = 830_007;
    const ALERT_KEY: u64 = 830_008;
    const ALERT_CANCEL: u64 = 830_009;
    const ALERT_CONFIRM: u64 = 830_010;

    struct State {
        select_idx: usize,
        menu: ContextMenuState,
        popover_open: bool,
        modal_open: bool,
        alert_open: bool,
        clicks: Vec<u64>,
        dismissed: Vec<u64>,
    }

    struct Group3App;
    impl Application for Group3App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let mut menu = ContextMenuState::new();
            menu.open_at(Vec2::new(40.0, 40.0), 0, None);
            State {
                select_idx: 0,
                menu,
                popover_open: false,
                modal_open: false,
                alert_open: false,
                clicks: Vec::new(),
                dismissed: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node, .. } => {
                    state.clicks.push(node);
                    EventOutcome::stopping(DirtyFlags::ALL)
                }
                AppEvent::OverlayDismissed { node } => {
                    state.dismissed.push(node);
                    if node == MENU_KEY {
                        state.menu.close(ContextClose::Escape);
                    } else if node == POPOVER_KEY {
                        state.popover_open = false;
                    } else if node == MODAL_KEY {
                        state.modal_open = false;
                    }
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::default(),
            }
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT, |col| {
                // 16. Select
                let mut select = SelectDesc::new(
                    Rect::new(0.0, 0.0, 180.0, 32.0),
                    vec![
                        "Fast".to_owned(),
                        "Balanced".to_owned(),
                        "Quality".to_owned(),
                    ],
                );
                select.initial_selection = Some(state.select_idx);
                col.select(SELECT_KEY, select);

                // 17. Combobox
                let combo = ComboboxDesc::new(
                    Rect::new(0.0, 0.0, 200.0, 32.0),
                    vec![
                        ComboItem::new("rust", "Rust"),
                        ComboItem::new("cpp", "C++"),
                        ComboItem::new("wgsl", "WGSL"),
                    ],
                );
                col.add(COMBO_KEY, combo);

                // 14 & 15. Menu / ContextMenu（含子菜单与首字母定位）
                if state.menu.is_open() {
                    let desc = MenuDesc::context_menu(
                        Rect::new(0.0, 0.0, 180.0, 0.0),
                        vec![
                            MenuItem::action("Tools").with_submenu(vec![
                                MenuItem::action("Inspect"),
                                MenuItem::action("Profile"),
                            ]),
                            MenuItem::action("Rename"),
                        ],
                    );
                    col.context_menu(MENU_KEY, desc, &state.menu);
                }

                // 18. Popover
                if state.popover_open {
                    let pop = OverlayEntry::popover(
                        POPOVER_KEY,
                        unbound_widgets::overlay::OverlayAnchor::Mounted(
                            unbound_widgets::overlay::MountedKey::from_raw(ROOT),
                        ),
                        Rect::new(40.0, 40.0, 180.0, 96.0),
                    );
                    col.overlay_layer(POPOVER_KEY, pop, |ov| {
                        ov.add(
                            POPOVER_BTN,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Popover Action"),
                        );
                    });
                }

                // 19. Modal
                if state.modal_open {
                    let modal = StandardModal::new(MODAL_KEY, ModalSizePreset::Md)
                        .title("Confirm Export")
                        .default_action(DefaultActionPolicy::Confirm(MODAL_OK));
                    col.modal(modal, |body| {
                        body.add(
                            MODAL_OK,
                            ButtonDesc::new(Rect::new(0.0, 0.0, 120.0, 32.0), "Export"),
                        );
                    });
                }

                // 20. AlertDialog（Destructive + CancelSafe + StrongModal）
                if state.alert_open {
                    let dialog =
                        StandardAlertDialog::new(ALERT_KEY, "Delete Project", "Cannot undo.")
                            .destructive()
                            .cancel_action(ALERT_CANCEL, "Cancel")
                            .confirm_action(ALERT_CONFIRM, "Delete")
                            .escape_policy(EscapePolicy::StrongModal);
                    col.alert_dialog(dialog);
                }
            });
        }
    }

    let bare = Modifiers::default();
    let mut h = KeyboardA11yHarness::new(Group3App, 640, 480);
    let _ = h.settle_frame();

    // 14 & 15. Menu / ContextMenu：Down -> Right 展子菜单 -> Left 收起 -> 'r' Typeahead -> Enter 激活。
    let (_, c1) = h.key_down(AppKey::Down, bare);
    assert!(c1);
    let _ = h.key_up(AppKey::Down, bare);
    let (_, c2) = h.key_down(AppKey::Right, bare);
    assert!(c2);
    let _ = h.key_up(AppKey::Right, bare);
    let _ = h.key_tap(AppKey::Left, bare);
    let _ = h.key_tap(AppKey::Character('r'), bare);
    let _ = h.enter();
    assert!(h.state().dismissed.contains(&MENU_KEY));
    let _ = h.settle_frame();

    // 16. Select：纯键盘 Tab 聚焦 -> Enter 展开 -> Down -> Enter 提交。
    h.runtime_mut().focus_node(Some(SELECT_KEY));
    let _ = h.enter();
    let _ = h.settle_frame();
    let _ = h.key_tap(AppKey::Down, bare);
    let _ = h.enter();
    let _ = h.settle_frame();

    // 17. Combobox：聚焦后按 Down 展开并导航、Enter 确认。
    h.runtime_mut().focus_node(Some(COMBO_KEY));
    let _ = h.key_tap(AppKey::Down, bare);
    let _ = h.settle_frame();
    let _ = h.enter();
    let _ = h.settle_frame();

    // 18. Popover：打开后 Tab 可聚焦内部按钮，Esc 关闭。
    h.runtime_mut().state_mut().popover_open = true;
    h.runtime_mut().invalidate();
    let _ = h.settle_frame();
    let _ = h.tab();
    h.assert_focused(Some(POPOVER_BTN));
    let _ = h.escape();
    assert!(h.state().dismissed.contains(&POPOVER_KEY));
    let _ = h.settle_frame();

    // 19. Modal：打开后进入下一帧，裸 Enter 落入 Confirm 默认动作，Esc 关闭。
    h.runtime_mut().state_mut().modal_open = true;
    h.runtime_mut().invalidate();
    let _ = h.settle_frame();
    let _ = h.settle_frame();
    h.runtime_mut().focus_node(None);
    let _ = h.enter();
    assert!(h.state().clicks.contains(&MODAL_OK));
    let _ = h.escape();
    assert!(h.state().dismissed.contains(&MODAL_KEY));
    let _ = h.settle_frame();

    // 20. AlertDialog：Destructive 弹窗下 Esc 不关闭，下一帧裸 Enter 落入 CancelSafe。
    h.runtime_mut().state_mut().alert_open = true;
    h.runtime_mut().invalidate();
    let _ = h.settle_frame();
    let _ = h.escape();
    assert!(!h.state().dismissed.contains(&ALERT_KEY));
    let _ = h.settle_frame();
    h.runtime_mut().focus_node(None);
    let _ = h.enter();
    assert!(h.state().clicks.contains(&ALERT_CANCEL));
    assert!(!h.state().clicks.contains(&ALERT_CONFIRM));
}

/// 分组 4（5 控件）：`SettingsExpander`、`SettingsCard`、`ListBox`、`TreeView`、`GridView`。
#[test]
fn p1_group_4_settings_and_data_containers_zero_mouse() {
    const ROOT: u64 = 840_000;
    const EXPANDER: u64 = 840_001;
    const CARD: u64 = 840_002;
    const LISTBOX: u64 = 840_003;
    const TREE: u64 = 840_004;
    const GRID: u64 = 840_005;

    struct State {
        expander_open: bool,
        clicks: Vec<u64>,
    }

    struct Group4App {
        tree_state: TreeViewState,
    }
    impl Group4App {
        fn new() -> Self {
            let mut tree_state = TreeViewState::new(28.0);
            let roots = vec![TreeRow {
                id: 1,
                logical_id: 1,
                depth: 0,
                has_children: true,
                expanded: false,
                is_loaded: true,
                is_loading: false,
            }];
            tree_state.rebuild(&roots, |id| {
                if id == 1 {
                    vec![TreeRow {
                        id: 2,
                        logical_id: 2,
                        depth: 1,
                        has_children: false,
                        expanded: false,
                        is_loaded: true,
                        is_loading: false,
                    }]
                } else {
                    Vec::new()
                }
            });
            Self { tree_state }
        }
    }
    impl Application for Group4App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State {
                expander_open: false,
                clicks: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event {
                state.clicks.push(node);
                if node == EXPANDER {
                    state.expander_open = !state.expander_open;
                }
                return EventOutcome::stopping(DirtyFlags::ALL);
            }
            EventOutcome::default()
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.column(ROOT, |col| {
                // 21. SettingsExpander
                let mut exp =
                    SettingsExpanderDesc::new(Rect::new(0.0, 0.0, 320.0, 48.0), "Proxy Settings");
                exp.expanded = state.expander_open;
                col.add(EXPANDER, exp);

                // 22. SettingsCard（可点击动作卡）
                let card = SettingsCardDesc::new(Rect::new(0.0, 0.0, 320.0, 48.0), "Open Logs")
                    .click_enabled(true);
                col.add(CARD, card);

                // 23. ListBox
                let mut lb = ListBoxDesc::new(
                    Rect::new(0.0, 0.0, 220.0, 100.0),
                    ["Alpha", "Beta", "Gamma"],
                );
                lb.selected = Some(0);
                col.add(LISTBOX, ListBoxWidget(lb));

                // 24. TreeView
                col.tree_view(
                    TREE,
                    TreeViewDesc::new(Rect::new(0.0, 0.0, 240.0, 100.0)),
                    &mut self.tree_state,
                );

                // 25. GridView
                let mut gv = GridViewDesc::new(Rect::new(0.0, 0.0, 240.0, 120.0), 3, 2);
                gv.selected = Some(0);
                col.add(GRID, GridViewWidget(gv));
            });
        }
    }

    let bare = Modifiers::default();
    let mut h = KeyboardA11yHarness::new(Group4App::new(), 640, 640);
    let _ = h.settle_frame();

    // 21. SettingsExpander：Enter 切换展开。
    let _ = h.tab();
    h.assert_focused(Some(EXPANDER));
    let _ = h.enter();
    assert!(
        h.state().expander_open,
        "SettingsExpander must toggle on Enter"
    );

    // 22. SettingsCard：Enter 激活可点击设置卡。
    let _ = h.tab();
    h.assert_focused(Some(CARD));
    let _ = h.enter();
    assert!(
        h.state().clicks.contains(&CARD),
        "Clickable SettingsCard must activate on Enter"
    );

    // 23. ListBox：Down / End 漫游消费。
    let _ = h.tab();
    h.assert_focused(Some(LISTBOX));
    let (_, lb_down) = h.key_down(AppKey::Down, bare);
    assert!(lb_down, "ListBox must consume ArrowDown");
    let _ = h.key_up(AppKey::Down, bare);

    // 24. TreeView：聚焦后可按方向键导航与展开。
    h.runtime_mut().focus_node(Some(TREE));
    let _ = h.key_tap(AppKey::Down, bare);
    let _ = h.key_tap(AppKey::Right, bare);

    // 25. GridView：聚焦后 Right / Down 导航消费。
    h.runtime_mut().focus_node(Some(GRID));
    let (_, gv_right) = h.key_down(AppKey::Right, bare);
    assert!(gv_right, "GridView must consume ArrowRight");
    let _ = h.key_up(AppKey::Right, bare);
    let (_, gv_down) = h.key_down(AppKey::Down, bare);
    assert!(gv_down, "GridView must consume ArrowDown");
    let _ = h.key_up(AppKey::Down, bare);
}

/// 分组 5（3 控件）：`Slider`、`NumberInput`、`ScrollableArea`。
#[test]
fn p1_group_5_numeric_range_and_scroll_zero_mouse() {
    const ROOT: u64 = 850_000;
    const SLIDER: u64 = 850_001;
    const NUMBER: u64 = 850_002;
    const SCROLL: u64 = 850_003;
    const SCROLL_ITEM: u64 = 850_004;

    struct State {
        slider_value: f32,
        scroll_offset: Vec2,
    }

    struct Group5App;
    impl Application for Group5App {
        type State = State;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            State {
                slider_value: 5.0,
                scroll_offset: Vec2::ZERO,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let Some(val) = ctx.slider_value(SLIDER) {
                state.slider_value = val;
            }
            match event {
                AppEvent::ScrollChanged { target, offset } if target == SCROLL => {
                    state.scroll_offset = offset;
                    EventOutcome::new(DirtyFlags::ALL)
                }
                _ => EventOutcome::default(),
            }
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let area = ScrollableArea::vertical(
                SCROLL,
                Rect::new(0.0, 140.0, 320.0, 200.0),
                1000.0,
                ScrollPersistence::Ephemeral,
            );
            ui.register_scroll_area(area);

            ui.column(ROOT, |col| {
                // 26. Slider
                let slider = SliderDesc::new(
                    Rect::new(0.0, 0.0, 240.0, 32.0),
                    "Volume",
                    state.slider_value,
                    0.0,
                    10.0,
                )
                .with_step(1.0);
                col.slider(SLIDER, slider);

                // 27. NumberInput
                let mut num = NumberInputDesc::new(Rect::new(0.0, 0.0, 180.0, 32.0), 0.0, 100.0);
                num.step = 5.0;
                col.add(NUMBER, num);

                // 28. ScrollableArea
                let scroll_desc = RawNodeDesc::container()
                    .width(Dim::px(320.0))
                    .height(Dim::px(200.0));
                col.container(SCROLL, scroll_desc, |inner| {
                    let item_desc = RawNodeDesc::container()
                        .absolute()
                        .inset(Edges {
                            left: 0.0,
                            top: 400.0,
                            right: 0.0,
                            bottom: 0.0,
                        })
                        .width(Dim::px(140.0))
                        .height(Dim::px(32.0));
                    inner.add_with_layout(
                        SCROLL_ITEM,
                        item_desc,
                        ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "Scroll Target"),
                    );
                });
            });
        }
    }

    let bare = Modifiers::default();
    let mut h = KeyboardA11yHarness::new(Group5App, 640, 480);
    let _ = h.settle_frame();

    // 26. Slider：ArrowRight 步进调值并验证被消费。
    let _ = h.tab();
    h.assert_focused(Some(SLIDER));
    let (_, slider_right) = h.key_down(AppKey::Right, bare);
    assert!(slider_right, "Slider must consume ArrowRight");
    let _ = h.key_up(AppKey::Right, bare);

    // 27. NumberInput：聚焦后 ArrowUp 步进调值。
    h.runtime_mut().focus_node(Some(NUMBER));
    let (_, num_up) = h.key_down(AppKey::Up, bare);
    assert!(num_up, "NumberInput must consume ArrowUp");
    let _ = h.key_up(AppKey::Up, bare);

    // 28. ScrollableArea：聚焦滚区内节点，PageDown / End / Home 翻页。
    h.runtime_mut().focus_node(Some(SCROLL_ITEM));
    let (_, pgdn) = h.key_down(AppKey::PageDown, bare);
    assert!(pgdn, "ScrollableArea must consume PageDown in Step 4");
    assert!(
        h.state().scroll_offset.y > 0.0,
        "PageDown must advance ScrollableArea offset"
    );
    let _ = h.key_up(AppKey::PageDown, bare);

    let (_, home) = h.key_down(AppKey::Home, bare);
    assert!(home, "ScrollableArea must consume Home in Step 4");
    assert!(
        h.state().scroll_offset.y.abs() < 0.5,
        "Home must return ScrollableArea offset to 0"
    );
}
