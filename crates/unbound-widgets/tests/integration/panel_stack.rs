//! `PanelStack` 控件层综合集成契约测试（#2094 / ADR-0141）。
//!
//! 验证：
//! 1. `PointerModifiers` 经 `WidgetReduceCtx.modifiers` 透传而不破坏 `PointerDown` 签名；
//! 2. `PanelStackState` 常规折叠、`Alt + Left Click` 双态 Solo/严格反转、锚定面板排除、
//!    `exclusive_mode` 双向联动、`4.0dp` 拖拽防误触、`Esc` 零脏标取消与无损调和；
//! 3. `PanelStackHeaderWidget` 24 态图元数恒定、M2 chevron (`StateMorph` + `Quarter90`)、
//!    M1 抓手、独立 `FocusNode` 与 `REORDERABLE_ITEM` 键盘命令无头行为；
//! 4. `PanelStackLabels` 7 语种全覆盖与覆写、`build_panel_stack_context_menu` 固定分区与
//!    `MenuItem::switch` (`keep_open = true`) 契约。

use unbound_anim::{
    IconMotionOverride, IconMotionProfile, IconMotionSpec, IconMotionTier, MotionPolicy,
    RotationDirection, RotationExemption,
};
use unbound_icons::{DuotonePreset, FluentIcon, IconSource};
use unbound_input::commands::{builtin_commands, builtin_contexts};
use unbound_input::{CommandId, KeyChord, KeyName, PointerButton, TriggerPhase};
use unbound_math::{Rect, Vec2};
use unbound_theme::Locale;
use unbound_widgets::canonical::{ControlClass, OverflowStrategy, ParityCoverage};
use unbound_widgets::{
    ChevronVisibility, ControlState, DragHandleVisibility, DragUpdate, FocusEmit,
    LinearOrderOverlay, MenuItem,
    PANEL_STACK_CHEVRON_SIZE, PANEL_STACK_CORNER_RADIUS, PANEL_STACK_HEADER_BALANCED,
    PANEL_STACK_ICON_SIZE, PANEL_STACK_MENU_COLLAPSE_ALL, PANEL_STACK_MENU_EXCLUSIVE,
    PANEL_STACK_MENU_EXPAND_ALL, PANEL_STACK_MENU_RESET_ORDER, PanelSizing, PanelStackDensity,
    PanelStackHeaderAction, PanelStackHeaderState, PanelStackHeaderWidget, PanelStackItem,
    PanelStackLabels, PanelStackMenuAction, PanelStackPointerOutcome, PanelStackState,
    PanelStackVariant, PointerModifiers, PointerPhase, ReorderMoveDirection, UiWidget,
    WidgetCatalogId, WidgetIcon, WidgetInputEvent, WidgetIntent, WidgetReduceCtx,
    build_panel_stack_context_menu, emit_panel_stack_header,
};

fn demo_items() -> Vec<PanelStackItem> {
    vec![
        PanelStackItem::new("scene", "Scene Tree").with_sizing(PanelSizing::flex()),
        PanelStackItem::new("inspector", "Inspector"),
        PanelStackItem::new("materials", "Materials").with_default_expanded(false),
        PanelStackItem::new("status", "Status Bar")
            .with_collapsible(false)
            .with_draggable(false),
    ]
}

#[test]
fn catalog_and_capabilities_contract_for_panel_stack() {
    assert_eq!(WidgetCatalogId::PanelStack.winui3_name(), "PanelStack");
    assert_eq!(WidgetCatalogId::PanelStack.class(), ControlClass::Exclusive);
    assert_eq!(
        WidgetCatalogId::PanelStack.parity_coverage(),
        ParityCoverage::ExclusiveNative
    );
    let caps = WidgetCatalogId::PanelStack.capabilities();
    assert_eq!(caps.overflow, OverflowStrategy::ExternalScrollView);
    assert!(caps.text_elidable);
    assert!(caps.animates_geometry);
}

#[test]
fn pointer_modifiers_route_alt_left_click_through_reduce_ctx() {
    let header = PanelStackHeaderWidget::new("scene", "Scene Tree", true);
    let mut state = PanelStackHeaderState::default();
    let rect = Rect::new(0.0, 0.0, 260.0, 32.0);
    let alt_ctx = WidgetReduceCtx::new(101).with_modifiers(PointerModifiers {
        alt: true,
        ..PointerModifiers::NONE
    });

    assert!(header.accepts_pointer_button(PointerButton::Left));
    assert!(header.accepts_pointer_button(PointerButton::Right));

    let down = WidgetInputEvent::PointerDown {
        pos: Vec2::new(24.0, 16.0),
        button: PointerButton::Left,
        click_count: 1,
        shift: false,
    };
    assert!(
        header
            .reduce(&mut state, rect, &down, &alt_ctx)
            .is_consumed()
    );

    let up = WidgetInputEvent::PointerUp {
        pos: Vec2::new(24.0, 16.0),
        button: PointerButton::Left,
    };
    let out = header.reduce(&mut state, rect, &up, &alt_ctx);
    assert!(out.is_consumed());
    assert_eq!(out.intent, Some(WidgetIntent::Expanded(false)));
    assert_eq!(
        state.take_action(),
        Some(PanelStackHeaderAction::SoloOrInvert)
    );
}

#[test]
fn panel_stack_state_lossless_reconcile_and_keyboard_reorder_live_region() {
    let items = demo_items();
    // 模拟旧持久化快照包含已移除面板 "legacy" 与自定义顺序
    let persisted_order = LinearOrderOverlay::from_item_ids(["materials", "legacy", "scene"]);
    let mut state = PanelStackState::from_persisted(persisted_order, Default::default(), false);
    assert!(!state.is_dirty());

    let visible = state.sync_items(&items);
    // 渲染投影跳过已移除的 "legacy"，并按源码顺序自动追加新增面板
    assert_eq!(visible, vec!["materials", "scene", "inspector", "status"]);
    assert!(state.has_custom_order(&items));

    // 键盘 REORDER_MOVE_UP 将 "scene" 从第 2 位上移至第 1 位，生成 LiveRegion 播报
    let labels = PanelStackLabels::for_locale(Locale::ZhCn);
    assert!(state.reorder_keyboard("scene", ReorderMoveDirection::Up, true, &items, &labels));
    assert_eq!(
        state.ordered_ids(&items),
        vec!["scene", "materials", "inspector", "status"]
    );
    let announcement = state
        .take_live_announcement()
        .expect("keyboard reorder must emit live announcement");
    assert!(announcement.contains("Scene Tree"));
    assert!(announcement.contains('1'));
    assert!(state.is_dirty());

    // 不可拖拽的锚定面板拒绝键盘重排
    assert!(!state.reorder_keyboard("status", ReorderMoveDirection::Up, true, &items, &labels));

    // Reset Panel Order 恢复源码默认顺序
    assert!(state.apply_menu_action(PanelStackMenuAction::ResetOrder, "scene", &items));
    assert_eq!(
        state.ordered_ids(&items),
        vec!["scene", "inspector", "materials", "status"]
    );
    assert!(!state.has_custom_order(&items));
}

#[test]
fn context_menu_composition_switch_keep_open_and_seven_locales() {
    let items = demo_items();
    let mut state = PanelStackState::new();
    state.sync_items(&items);

    // 1. 7 语种全覆盖 + 覆写能力
    for locale in Locale::ALL {
        let labels = PanelStackLabels::for_locale(locale);
        assert!(!labels.expand_all.is_empty());
        assert!(!labels.collapse_all.is_empty());
        assert!(!labels.single_expand_mode.is_empty());
        assert!(!labels.reset_order.is_empty());
        assert!(!labels.shortcut_drag_reorder.is_empty());
    }

    // 2. 含宿主追加项时的固定分区与开关胶囊契约
    let ctx = state.menu_context("scene", true, &items);
    let mut custom_labels = PanelStackLabels::for_locale(Locale::EnUs);
    custom_labels.expand_all = "Open All Sections".to_owned();
    let host_items = vec![MenuItem::action("Focus Selection").with_id("host.focus_selection")];

    let menu = build_panel_stack_context_menu(&ctx, &custom_labels, host_items);
    // 期望结构：[host.focus_selection, sep, expand_all, collapse_all, sep, exclusive(switch), reset(disabled)]
    assert_eq!(menu.len(), 7);
    assert_eq!(
        menu[0].id.as_ref().map(|id| id.as_str()),
        Some("host.focus_selection")
    );
    assert!(menu[1].separator);
    assert_eq!(menu[2].label, "Open All Sections");
    assert_eq!(
        menu[2].id.as_ref().map(|id| id.as_str()),
        Some(PANEL_STACK_MENU_EXPAND_ALL)
    );
    assert_eq!(
        menu[3].id.as_ref().map(|id| id.as_str()),
        Some(PANEL_STACK_MENU_COLLAPSE_ALL)
    );
    assert!(menu[4].separator);
    assert_eq!(
        menu[5].id.as_ref().map(|id| id.as_str()),
        Some(PANEL_STACK_MENU_EXCLUSIVE)
    );
    assert!(menu[5].is_switch);
    assert!(menu[5].keep_open);
    assert_eq!(menu[5].checked, Some(false));
    assert_eq!(
        menu[6].id.as_ref().map(|id| id.as_str()),
        Some(PANEL_STACK_MENU_RESET_ORDER)
    );
    assert!(menu[6].disabled); // 无自定义排序时禁用

    // 3. 无宿主项且 allow_reorder=false 时，无首部分隔符且隐藏 Reset Panel Order
    let ctx_no_reorder = state.menu_context("scene", false, &items);
    let menu_no_reorder = build_panel_stack_context_menu(&ctx_no_reorder, &custom_labels, vec![]);
    assert!(!menu_no_reorder[0].separator);
    assert_eq!(menu_no_reorder.len(), 4);
    assert!(
        menu_no_reorder.iter().all(|it| {
            it.id.as_ref().map(|id| id.as_str()) != Some(PANEL_STACK_MENU_RESET_ORDER)
        })
    );
}

#[test]
fn header_widget_icon_motion_tiers_and_focus_context() {
    let rect = Rect::new(0.0, 0.0, 240.0, PanelStackDensity::Compact.header_height());
    let header = PanelStackHeaderWidget::new("scene", "Scene Tree", true)
        .with_density(PanelStackDensity::Compact)
        .with_variant(PanelStackVariant::Card)
        .with_drag_handle_visibility(DragHandleVisibility::OnHover)
        .with_position_in_set(1, 3);

    // 正常启用态：chevron 走 M2 StateMorph + Quarter90，且标题栏不再渲染 6 点拖拽抓手图标
    let out = emit_panel_stack_header(77, &header, rect, ControlState::default(), &[]);
    assert_eq!(out.icons.len(), 1);
    assert!(
        out.icons
            .iter()
            .all(|icon| icon.source != IconSource::fluent(FluentIcon::DragHandle)),
        "PanelStack header must not render the 6-dot DragHandle grip icon"
    );

    let chevron = &out.icons[0];
    assert_eq!(chevron.source, IconSource::fluent(FluentIcon::ChevronRight));
    assert_eq!(chevron.transform_idx, 0);
    let chevron_binding = chevron.motion_slot.expect("chevron must bind M2 motion");
    assert_eq!(chevron_binding.max_tier(), IconMotionTier::M2);
    assert!(matches!(
        chevron_binding.spec,
        IconMotionSpec::StateMorph { .. }
    ));
    assert_eq!(chevron_binding.state_target, Some(1.0));
    assert_eq!(
        chevron_binding.override_mode,
        IconMotionOverride::Profile(IconMotionProfile::QuarterTurn {
            direction: RotationDirection::Clockwise,
        })
    );
    assert_eq!(
        IconMotionProfile::QuarterTurn {
            direction: RotationDirection::Clockwise,
        }
        .rotation_exemption(),
        RotationExemption::Quarter90
    );

    // 悬停态与 DragHandleVisibility::Always 均不渲染抓手图标；with_surface_bg(false) 保持图元数恒定
    let hovered_out = emit_panel_stack_header(
        77,
        &header
            .clone()
            .with_drag_handle_visibility(DragHandleVisibility::Always)
            .with_surface_bg(false),
        rect,
        ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        },
        &[],
    );
    assert_eq!(hovered_out.icons.len(), 1);
    assert_eq!(hovered_out.primitives.len(), out.primitives.len());

    // 禁用态全部图标动效降级为 M0
    let disabled_out = emit_panel_stack_header(
        77,
        &header,
        rect,
        ControlState {
            disabled: true,
            ..ControlState::default()
        },
        &[],
    );
    assert_eq!(disabled_out.icons.len(), 1);
    assert_eq!(
        disabled_out.icons[0].motion_slot.expect("slot").max_tier(),
        IconMotionTier::M0
    );

    // FocusNode 激活 REORDERABLE_ITEM 上下文
    assert!(out.focus_emits.iter().any(|emit| {
        matches!(
            emit,
            FocusEmit::Node(n) if n.shortcut_context == Some(builtin_contexts::REORDERABLE_ITEM)
        )
    }));

    // 键盘命令路由：REORDER_MOVE_TOP 与 Esc 取消
    let mut h_state = PanelStackHeaderState::default();
    let ctx = WidgetReduceCtx::new(77);
    let top_cmd = WidgetInputEvent::Command {
        id: CommandId::new(builtin_commands::REORDER_MOVE_TOP),
        phase: TriggerPhase::Press,
    };
    assert!(
        header
            .reduce(&mut h_state, rect, &top_cmd, &ctx)
            .is_consumed()
    );
    assert_eq!(
        h_state.take_action(),
        Some(PanelStackHeaderAction::Reorder(ReorderMoveDirection::Top))
    );

    let esc = WidgetInputEvent::KeyDown(KeyChord {
        key: KeyName::Named("Escape"),
        ctrl: false,
        shift: false,
        alt: false,
        meta: false,
    });
    assert!(header.reduce(&mut h_state, rect, &esc, &ctx).is_consumed());
    assert_eq!(
        h_state.take_action(),
        Some(PanelStackHeaderAction::CancelDrag)
    );
}

#[test]
fn pointer_drag_versus_click_and_motion_policy_convergence() {
    let items = demo_items();
    let mut state = PanelStackState::new();
    state.sync_items(&items);

    // 位移小于 4.0dp 释放 -> 触发 Alt+Left Click Solo
    assert!(state.begin_header_press(
        "inspector",
        Vec2::new(12.0, 12.0),
        PointerModifiers {
            alt: true,
            ..PointerModifiers::NONE
        },
        true,
        &items,
    ));
    let rects = vec![
        ("scene".to_owned(), Rect::new(0.0, 0.0, 240.0, 80.0)),
        ("inspector".to_owned(), Rect::new(0.0, 80.0, 240.0, 80.0)),
        ("materials".to_owned(), Rect::new(0.0, 160.0, 240.0, 80.0)),
    ];
    assert_eq!(
        state.update_header_drag(Vec2::new(12.0, 14.0), &rects),
        DragUpdate::Pending
    );
    let outcome = state.finish_header_pointer_up(&items);
    assert_eq!(
        outcome,
        PanelStackPointerOutcome::SoloOrInverted {
            panel_id: "inspector".to_owned(),
        }
    );
    assert!(!state.is_expanded(&items[0]));
    assert!(state.is_expanded(&items[1]));
    assert!(!state.is_expanded(&items[2]));

    // 正常动效策略逐步收敛后进入 0-FPS 休眠
    let normal = MotionPolicy::normal();
    let mut steps = 0usize;
    while state.tick_with_policy(0.016, normal, &items).keep_animating {
        steps += 1;
        assert!(steps < 200, "animation must converge within bounded frames");
    }
    assert_eq!(state.progress(&items[0]), 0.0);
    assert!(!state.should_build_body(&items[0]));
}

#[test]
fn header_widget_leading_icon_is_16px_centered_m0_and_preserves_balanced_chrome() {
    assert_eq!(PANEL_STACK_ICON_SIZE, 16.0);
    assert_eq!(PANEL_STACK_CHEVRON_SIZE, 12.0);
    assert_eq!(PANEL_STACK_HEADER_BALANCED, 32.0);
    assert_eq!(PANEL_STACK_CORNER_RADIUS, 4.0);

    let rect = Rect::new(0.0, 0.0, 260.0, PanelStackDensity::Balanced.header_height());
    assert_eq!(rect.height(), 32.0);

    let header = PanelStackHeaderWidget::new("favorites", "Favorites", true)
        .with_density(PanelStackDensity::Balanced)
        .with_variant(PanelStackVariant::Sidebar)
        .with_icon(WidgetIcon::duotone_source(DuotonePreset::Star));

    let out = emit_panel_stack_header(88, &header, rect, ControlState::default(), &[]);
    assert_eq!(out.icons.len(), 2);

    // 第 0 个为 12px 折叠 chevron（M2 Quarter90）
    let chevron = &out.icons[0];
    assert_eq!(chevron.source, IconSource::fluent(FluentIcon::ChevronRight));
    assert_eq!(chevron.options.size, Some(12.0));
    assert_eq!(chevron.rect.height(), 12.0);
    assert_eq!(chevron.rect.origin.y, 10.0);
    assert_eq!(
        chevron.motion_slot.expect("chevron motion slot").max_tier(),
        IconMotionTier::M2
    );

    // 第 1 个为 16px 前置业务图标（DuotonePreset::Star），垂直居中且严格 M0 静默
    let leading = &out.icons[1];
    assert_eq!(leading.source, IconSource::duotone(DuotonePreset::Star));
    assert_eq!(leading.options.size, Some(16.0));
    assert_eq!(leading.rect.width(), 16.0);
    assert_eq!(leading.rect.height(), 16.0);
    assert_eq!(leading.rect.origin.y, (32.0 - 16.0) * 0.5);
    assert_eq!(leading.rect.origin.x, chevron.rect.max().x + 6.0);
    assert_eq!(
        leading
            .motion_slot
            .expect("leading icon motion slot")
            .max_tier(),
        IconMotionTier::M0
    );
}

#[test]
fn header_chevron_visibility_policies_preserve_stable_shape() {
    let rect = Rect::new(0.0, 0.0, 260.0, PanelStackDensity::Balanced.header_height());

    // 默认策略必须为 Always
    let default_header = PanelStackHeaderWidget::new("outline", "Outline", true);
    assert_eq!(default_header.chevron_visibility, ChevronVisibility::Always);
    assert_eq!(ChevronVisibility::default(), ChevronVisibility::Always);

    // !collapsible 时两种策略箭头透明度均为 0.0
    for policy in [
        ChevronVisibility::Always,
        ChevronVisibility::OnHoverWhenExpanded,
    ] {
        let non_collapsible = PanelStackHeaderWidget::new("anchor", "Anchor", true)
            .with_collapsible(false)
            .with_chevron_visibility(policy);
        let out = emit_panel_stack_header(90, &non_collapsible, rect, ControlState::default(), &[]);
        assert_eq!(out.icons.len(), 1);
        assert_eq!(out.icons[0].options.opacity, 0.0);
    }

    // Always 策略下可折叠面板在展开/折叠与各交互态下均为 1.0
    for expanded in [false, true] {
        for (phase, dragging) in [
            (PointerPhase::Idle, false),
            (PointerPhase::Hovered, false),
            (PointerPhase::Pressed, false),
            (PointerPhase::Idle, true),
        ] {
            let header = PanelStackHeaderWidget::new("outline", "Outline", expanded)
                .with_chevron_visibility(ChevronVisibility::Always)
                .with_dragging(dragging);
            let out = emit_panel_stack_header(
                91,
                &header,
                rect,
                ControlState {
                    phase,
                    ..ControlState::default()
                },
                &[],
            );
            assert_eq!(out.icons[0].options.opacity, 1.0);
        }
    }

    // OnHoverWhenExpanded：展开静息 0.0；展开悬停/按下/拖拽及折叠静息 1.0
    let on_hover_expanded_idle = emit_panel_stack_header(
        92,
        &PanelStackHeaderWidget::new("outline", "Outline", true)
            .with_chevron_visibility(ChevronVisibility::OnHoverWhenExpanded),
        rect,
        ControlState::default(),
        &[],
    );
    assert_eq!(on_hover_expanded_idle.icons[0].options.opacity, 0.0);

    let on_hover_expanded_hovered = emit_panel_stack_header(
        92,
        &PanelStackHeaderWidget::new("outline", "Outline", true)
            .with_chevron_visibility(ChevronVisibility::OnHoverWhenExpanded),
        rect,
        ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        },
        &[],
    );
    assert_eq!(on_hover_expanded_hovered.icons[0].options.opacity, 1.0);

    let on_hover_expanded_pressed = emit_panel_stack_header(
        92,
        &PanelStackHeaderWidget::new("outline", "Outline", true)
            .with_chevron_visibility(ChevronVisibility::OnHoverWhenExpanded),
        rect,
        ControlState {
            phase: PointerPhase::Pressed,
            ..ControlState::default()
        },
        &[],
    );
    assert_eq!(on_hover_expanded_pressed.icons[0].options.opacity, 1.0);

    let on_hover_expanded_dragging = emit_panel_stack_header(
        92,
        &PanelStackHeaderWidget::new("outline", "Outline", true)
            .with_chevron_visibility(ChevronVisibility::OnHoverWhenExpanded)
            .with_dragging(true),
        rect,
        ControlState::default(),
        &[],
    );
    assert_eq!(on_hover_expanded_dragging.icons[0].options.opacity, 1.0);

    let on_hover_collapsed_idle = emit_panel_stack_header(
        92,
        &PanelStackHeaderWidget::new("outline", "Outline", false)
            .with_chevron_visibility(ChevronVisibility::OnHoverWhenExpanded),
        rect,
        ControlState::default(),
        &[],
    );
    assert_eq!(on_hover_collapsed_idle.icons[0].options.opacity, 1.0);

    // 24 态 Stable Shape 图元数恒定（expanded × phase × disabled × selected = 24，覆盖两种策略）
    let expected_prims = on_hover_expanded_idle.primitives.len();
    let expected_icons = on_hover_expanded_idle.icons.len();
    let mut states_checked = 0usize;
    for expanded in [false, true] {
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for disabled in [false, true] {
                for selected in [false, true] {
                    states_checked += 1;
                    for policy in [
                        ChevronVisibility::Always,
                        ChevronVisibility::OnHoverWhenExpanded,
                    ] {
                        let header = PanelStackHeaderWidget::new("outline", "Outline", expanded)
                            .with_chevron_visibility(policy);
                        let out = emit_panel_stack_header(
                            93,
                            &header,
                            rect,
                            ControlState {
                                phase,
                                disabled,
                                selected,
                                ..ControlState::default()
                            },
                            &[],
                        );
                        assert_eq!(out.primitives.len(), expected_prims);
                        assert_eq!(out.icons.len(), expected_icons);
                    }
                }
            }
        }
    }
    assert_eq!(states_checked, 24);
}
