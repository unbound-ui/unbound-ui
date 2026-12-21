//! 布局与传送门（Portals）：弹性布局沙盒、浮层与拖拽排序。
//! lang-allow: bilingual showcase page copy; Chinese is the zh-CN half

use crate::demo_i18n::DemoLocaleExt as _;
use accesskit::Role;
use unbound_abi::{Align, Justify, RawNodeDesc};
use unbound_app::{
    AxisDesiredSize, DEFAULT_RESIZE_CORNER_SIZE_DP, DEFAULT_RESIZE_EDGE_THICKNESS_DP,
    PopupMaxSizePolicy, ResizableSpec, ResizeEdges, ResizeHandle, ResolvedResizeBounds,
    UiStateScope, compute_handle_rects,
};
use unbound_layout::LayoutEngine;
use unbound_math::{Rect, Vec2};
use unbound_widgets::PersistKey;
use unbound_widgets::overlay::Placement;
use unbound_widgets::tooltip::TooltipDesc;
use unbound_widgets::{workspace_space_color_label, workspace_space_swatch_token};
use unbound_world::UiWorld;

use super::{DemoCtx, DemoKind, ExampleDef, KnobSpec, PageInfo};
use crate::canvas::{AlignX, AlignY};
use crate::widgets::{self, ButtonVariant, Icon};

pub const FLEX_INFO: PageInfo = PageInfo {
    title: "Flex & box sandbox",
    short: "Flex layout",
    description: "A real flex solver behind the stage: change direction, gap and alignment and the boxes are re-solved before the frame is built.",
    crates: &["unbound-layout", "unbound-world"],
    keywords: "flex box layout gap align direction padding margin taffy",
};

pub const OVERLAYS_INFO: PageInfo = PageInfo {
    title: "Portals & overlays",
    short: "Portals",
    description: "Menus, dialogs, tooltips and resizable popups paint above the page on portal layers. Anchored flyouts auto-enable free edges while centered modals resize symmetrically with four-tier UiStateScope.",
    crates: &[
        "unbound-widgets/src/tooltip.rs",
        "unbound-widgets/src/overlay.rs",
        "unbound-app/src/resizable_popup.rs",
        "unbound-app/src/ui_state_scope.rs",
    ],
    keywords: "portal overlay modal dialog dropdown menu tooltip popup flyout resizable scope desired effective z order auto flip clamp",
};

pub const DRAG_INFO: PageInfo = PageInfo {
    title: "Drag & drop",
    short: "Drag & drop",
    description: "Pointer capture, threshold slop and drop-zone resolution. Release commits a reorder into the application state.",
    crates: &["unbound-input/src/dnd.rs", "unbound-input/src/router.rs"],
    keywords: "drag drop dnd reorder pointer capture drop zone",
};

pub const FLEX_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Flex sandbox",
        "Four items in a live flex container. The dashed outline is the solved content box; gap and alignment are read back from the solver.",
        &["unbound-layout"],
        r#"FlexBox::new()
    .direction(Axis::Row)
    .gap(gap)
    .align(Align::Center)
    .children(items)"#,
        "A layout group whose accessible description reports direction, gap and alignment.",
        &[
            KnobSpec::segmented("Direction", &["Row", "Column"], 0),
            KnobSpec::slider("Gap", 0.0, 32.0, 1.0, 12.0, "px"),
            KnobSpec::segmented("Align", &["Start", "Center", "End"], 1),
        ],
        DemoKind::Flex { box_model: false },
    )
    .with_height(290.0),
    ExampleDef::new(
        "Box model",
        "Margin, border, padding and content are painted as four nested surfaces. The values come from the same resolved layout node the renderer consumes.",
        &["unbound-layout"],
        r#"let node = LayoutNode::new(Size::px(180.0, 96.0))
    .padding(Padding::all(padding))
    .border(Border::all(1.0));"#,
        "A labelled box-model diagram; each band is described by its role.",
        &[
            KnobSpec::slider("Padding", 0.0, 32.0, 1.0, 16.0, "px"),
            KnobSpec::slider("Margin", 0.0, 24.0, 1.0, 8.0, "px"),
            KnobSpec::check("Show labels", true),
        ],
        DemoKind::Flex { box_model: true },
    )
    .with_height(250.0),
];

pub const OVERLAY_EXAMPLES: &[ExampleDef] = &[
    ExampleDef::new(
        "Menus and dialogs",
        "Both surfaces are portals: they paint on layer 2 and receive hits before the page. The scrim blocks input to the content below.",
        &["unbound-input", "unbound-graph"],
        r#"Portal::new(menu)
    .layer(2)
    .anchor(button_rect)
    .dismiss_on_outside(true);"#,
        "A menu with three items and a modal dialog with Cancel / Delete actions.",
        &[
            KnobSpec::segmented("Anchor", &["Left", "Center", "Right"], 0),
            KnobSpec::toggle("Dark scrim", true),
        ],
        DemoKind::Overlays { tooltips: false },
    )
    .with_height(300.0),
    ExampleDef::new(
        "Tooltips (In-Window Auto-Positioning)",
        "Hover any button — including buttons pinned to the top, bottom, left, and right edges. TooltipDesc automatically flips across axes and clamps within the window bounds.",
        &["unbound-widgets/src/tooltip.rs", "unbound-widgets/src/overlay.rs"],
        r#"let tip = TooltipDesc::labeled(anchor, viewport, "Open command palette")
    .with_placement(Placement::Top)
    .with_viewport_margin(8.0);
let placed = tip.placed();"#,
        "Five trigger buttons (including edge/corner triggers) exposing auto-flipping in-window tooltips.",
        &[
            KnobSpec::segmented("Preferred", &["Top", "Bottom", "Left", "Right"], 0),
            KnobSpec::toggle("Show shortcut hints", true),
        ],
        DemoKind::Overlays { tooltips: true },
    )
    .with_height(260.0),
    ExampleDef::new(
        "Resizable Flyout & StandardModal",
        "Drag the anchored Flyout's free edges/corner (TopEnd: Left, Top, TopLeft) without anchor drift, or drag any of the 8 handles on the centered StandardModal for symmetric scaling. Double-click any handle to reset; switch UiStateScope to inspect lifecycle & dirty tracking.",
        &[
            "unbound-app/src/resizable_popup.rs",
            "unbound-app/src/ui_state_scope.rs",
            "unbound-app/src/persistence.rs",
        ],
        r#"let flyout_spec = ResizableSpec::new(UiStateScope::persistent(PersistKey::new(
    "showcase/overlays/anchored_flyout",
)))
.with_edges(ResizeEdges::AutoFromPlacement)
.with_min_size(Vec2::new(172.0, 108.0))
.with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(360.0, 232.0)));
let modal_spec = ResizableSpec::new(UiStateScope::session("showcase/overlays/standard_modal"))
    .with_edges(ResizeEdges::AutoFromPlacement);"#,
        "Interactive anchored resizable Flyout (TopEnd 3-way) and centered symmetric StandardModal (8-way) with live desired/effective size, UiStateScope selector, and double-click reset feedback.",
        &[
            KnobSpec::segmented("Scope", &["Ephemeral", "Scoped", "Session", "Persistent"], 3),
            KnobSpec::segmented("Target", &["Anchored Flyout", "StandardModal", "Split Compare"], 2),
            KnobSpec::toggle("Show handles", true),
        ],
        DemoKind::ResizablePopups,
    )
    .with_height(380.0),
];

pub const DRAG_EXAMPLES: &[ExampleDef] = &[ExampleDef::new(
    "Sortable cards",
    "Press and drag a card; the drop target is resolved against four slots. Reordering is committed on release, not during the drag.",
    &["unbound-input/src/dnd.rs"],
    r#"DragSource::new(index)
    .payload(Payload::Card(index))
    .drop_zone(DropZone::Slot(slot));"#,
    "Four draggable list items; position and drop target are announced during the drag.",
    &[
        KnobSpec::segmented("Density", &["Comfortable", "Compact"], 0),
        KnobSpec::toggle("Show drop zones", true),
    ],
    DemoKind::DragDrop,
)
.with_height(260.0),
ExampleDef::new(
    "Vertical tabs, color groups & workspace spaces",
    "Toggle horizontal/vertical tab strip, inspect Fluent 2 tab color groups, open the top-left tab search or workspace switcher flyout, and see single-active hot switching.",
    &["unbound-workspace/src/spaces.rs", "unbound-widgets/src/workspace_spaces_flyout.rs"],
    r#"let mut mgr = WorkspaceSpaceManager::new(WindowId::new(1), &ws);
let design = mgr.create_space_with_default_tab(
    "Design",
    WorkspaceSpaceIcon::Sparkles,
    TabGroupColor::Purple,
    ContentId::new(200),
    &WorkspacePolicy::default(),
)?;
let outcome = mgr.switch_space_in_place(&ws, &history, snaps, design)?;"#,
    "Interactive workspace preview with vertical/horizontal tab strip, color groups, context menu, and workspace switcher flyout.",
    &[
        KnobSpec::segmented("Tab strip", &["Horizontal", "Vertical"], 1),
        KnobSpec::segmented("Active space", &["Default", "Design", "Backend"], 0),
        KnobSpec::toggle("Show flyout", true),
    ],
    DemoKind::WorkspaceSpaces,
)
.with_height(320.0),
ExampleDef::new(
    "Vertical collapsible & reorderable PanelStack",
    "Mixed Intrinsic property panel and Flex scrollable list panels, isolated header_trailing count badge and + action, right-click context menu with host items and keep-open Single-Expand switch, Alt+Left Click solo/invert, drag reorder overlays, and live Sidebar/Card + density switching.",
    &[
        "unbound-widgets/src/panel_stack.rs",
        "unbound-app/src/panel_stack.rs",
    ],
    r#"view.panel_stack(
    ui_key!("inspector.panels"),
    PanelStackConfig::new(
        UiStateScope::persistent(PersistKey::new("inspector/stack")),
        ScrollPersistence::Persist(PersistKey::new("inspector/stack/scroll")),
    )
    .with_variant(PanelStackVariant::Sidebar)
    .with_density(PanelStackDensity::Balanced),
    |stack| {
        stack.panel(PanelStackItem::new("properties", "Properties"), |v| { ... });
        stack.panel_with_trailing(
            PanelStackItem::new("layers", "Scene Layers").with_sizing(PanelSizing::flex()),
            trailing_badge_and_add,
            layers_list,
        );
    },
);"#,
    "Interactive Fluent 2 PanelStack supporting click collapse, Alt+Click solo/invert, right-click menu with Single-Expand switch, >4dp drag reorder, and isolated header_trailing actions.",
    &[
        KnobSpec::segmented("Variant", &["Sidebar", "Card"], 0),
        KnobSpec::segmented("Density", &["Compact", "Balanced", "Spacious"], 1),
        KnobSpec::toggle("Single-Expand", false),
    ],
    DemoKind::PanelStack,
)
.with_height(480.0)];

/// 弹性布局或盒模型。
pub fn flex(ctx: &mut DemoCtx<'_, '_>, box_model: bool) {
    if box_model {
        box_model_page(ctx);
        return;
    }
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let row = ctx.knob(0) < 0.5;
    let gap = ctx.knob(1);
    let alignment = ctx.knob(2) as usize;
    let inner = rect.inflate(-18.0);
    ctx.canvas
        .rect(inner, 8.0, palette.stage_bg, palette.stage_grid, 1.0, 0.0);
    let item = 62.0;
    let count = 4;

    let mut world = UiWorld::new();
    let root = world.root();
    let loc = std::panic::Location::caller();
    let justify = match alignment {
        1 => Justify::Center,
        2 => Justify::FlexEnd,
        _ => Justify::FlexStart,
    };
    let container_desc = if row {
        RawNodeDesc::container().row()
    } else {
        RawNodeDesc::container().column()
    }
    .size(inner.size.x, inner.size.y)
    .gap(gap)
    .align(Align::Center)
    .justify(justify);
    let container = world.insert(root, container_desc, loc);
    let mut children = Vec::with_capacity(count);
    for _ in 0..count {
        children.push(world.insert(container, RawNodeDesc::container().size(item, item), loc));
    }
    let mut engine = LayoutEngine::new();
    engine.solve(&mut world, container, inner.size);

    let colors = [
        palette.primary_soft,
        palette.success_soft,
        palette.warning_soft,
        palette.secondary_soft,
    ];
    let inks = [
        palette.primary,
        palette.success,
        palette.warning,
        palette.secondary,
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (index, &child) in children.iter().enumerate() {
        let solved = engine
            .rect(child)
            .unwrap_or(Rect::new(0.0, 0.0, item, item));
        let cell = Rect::new(
            inner.origin.x + solved.origin.x,
            inner.origin.y + solved.origin.y,
            solved.size.x,
            solved.size.y,
        );
        min_x = min_x.min(cell.origin.x);
        min_y = min_y.min(cell.origin.y);
        max_x = max_x.max(cell.max().x);
        max_y = max_y.max(cell.max().y);
        ctx.canvas.rect(cell, 8.0, colors[index], 0, 0.0, 0.0);
        ctx.canvas.text(
            &format!("{}", index + 1),
            cell,
            18.0,
            inks[index],
            AlignX::Center,
            AlignY::Center,
        );
    }
    let outline = if row {
        Rect::new(
            min_x,
            inner.origin.y,
            (max_x - min_x).clamp(0.0, inner.size.x),
            inner.size.y,
        )
    } else {
        Rect::new(
            inner.origin.x,
            min_y,
            inner.size.x,
            (max_y - min_y).clamp(0.0, inner.size.y),
        )
    };
    ctx.canvas.stroke(outline, 6.0, palette.grid_dot, 1.0);
    ctx.canvas.text(
        ctx.state.locale.demo_pick(
            "content box · solved by unbound-layout",
            "内容盒 · 由 unbound-layout 实时求解",
        ),
        Rect::new(
            outline.origin.x + 4.0,
            inner.max().y - 22.0,
            (inner.size.x - 8.0).min(260.0),
            16.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );
}

fn box_model_page(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let padding = ctx.knob(0);
    let margin = ctx.knob(1);
    let labels = ctx.knob_on(2);
    let outer = Rect::new(
        rect.origin.x + 30.0,
        rect.origin.y + 18.0,
        (rect.size.x - 60.0).min(420.0),
        rect.size.y - 36.0,
    );
    ctx.canvas
        .rect(outer, 8.0, palette.warning_soft, palette.warning, 1.0, 0.0);
    let border = outer.inflate(-margin);
    ctx.canvas.rect(
        border,
        8.0,
        palette.secondary_soft,
        palette.secondary,
        2.0,
        0.0,
    );
    let inner = border.inflate(-padding);
    ctx.canvas
        .rect(inner, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);
    let locale = ctx.state.locale;
    if labels {
        for (label, area, color) in [
            (
                locale.demo_pick("margin", "外边距 (margin)"),
                outer,
                palette.warning,
            ),
            (
                locale.demo_pick("border", "边框 (border)"),
                border,
                palette.secondary,
            ),
            (
                locale.demo_pick("padding", "内边距 (padding)"),
                inner,
                palette.primary,
            ),
        ] {
            ctx.canvas.text(
                label,
                Rect::new(
                    area.origin.x + 10.0,
                    area.origin.y + 8.0,
                    area.size.x - 20.0,
                    16.0,
                ),
                12.0,
                color,
                AlignX::Start,
                AlignY::Top,
            );
        }
    }
    ctx.canvas.text(
        locale.demo_pick("content", "内容区"),
        inner,
        16.0,
        palette.text,
        AlignX::Center,
        AlignY::Center,
    );
    ctx.canvas.text(
        &if locale.is_zh() {
            format!("外边距 {margin:.0} · 内边距 {padding:.0}")
        } else {
            format!("margin {margin:.0} · padding {padding:.0}")
        },
        Rect::new(outer.origin.x, outer.max().y + 8.0, outer.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );
}

/// 打开菜单与模态框，或悬停提示框。
pub fn overlays(ctx: &mut DemoCtx<'_, '_>, tooltips: bool) {
    if tooltips {
        tooltip_page(ctx);
        return;
    }
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let anchor = ctx.knob(0) as usize;
    let scrim = ctx.knob_on(1);
    // 背景页面内容。
    for index in 0..3 {
        let card = Rect::new(
            rect.origin.x + 16.0 + index as f32 * 106.0,
            rect.origin.y + 20.0,
            96.0,
            76.0,
        );
        ctx.canvas
            .rect(card, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);
        ctx.canvas.rect(
            Rect::new(card.origin.x + 10.0, card.origin.y + 10.0, 48.0, 8.0),
            4.0,
            palette.stage_grid,
            0,
            0.0,
            0.0,
        );
    }
    let menu_button = Rect::new(rect.origin.x + 22.0, rect.max().y - 54.0, 132.0, 34.0);
    let dialog_button = Rect::new(
        menu_button.max().x + 10.0,
        menu_button.origin.y,
        132.0,
        34.0,
    );
    let locale = ctx.state.locale;
    widgets::button(
        ctx.canvas,
        ctx.part(1),
        menu_button,
        locale.demo_pick("Open menu", "打开菜单"),
        ButtonVariant::Secondary,
        true,
    );
    widgets::button(
        ctx.canvas,
        ctx.part(2),
        dialog_button,
        locale.demo_pick("Show dialog", "打开对话框"),
        ButtonVariant::Subtle,
        true,
    );
    ctx.canvas.text(
        locale.demo_pick(
            "portal layer 2 · z-sorted above content",
            "Portal 第 2 层 · 位于页面内容之上按 Z 序绘制",
        ),
        Rect::new(
            dialog_button.max().x + 12.0,
            menu_button.origin.y,
            rect.size.x - dialog_button.max().x + rect.origin.x - 24.0,
            34.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    if ctx.state.demo.dropdown_open {
        let menu_w = 178.0;
        let menu_h = 3.0 * widgets::MENU_ROW_HEIGHT + 8.0;
        let x = match anchor {
            0 => menu_button.origin.x,
            2 => menu_button.max().x - menu_w,
            _ => menu_button.center().x - menu_w * 0.5,
        };
        let menu = Rect::new(x, menu_button.origin.y - menu_h - 6.0, menu_w, menu_h);
        let page_idx = ctx.page.index() as u8;
        let card_idx = ctx.card as u8;
        let options = [
            (
                locale.demo_pick("Rename", "重命名"),
                crate::target::Target::Demo(page_idx, card_idx, 10),
            ),
            (
                locale.demo_pick("Duplicate", "创建副本"),
                crate::target::Target::Demo(page_idx, card_idx, 11),
            ),
            (
                locale.demo_pick("Delete", "删除"),
                crate::target::Target::Demo(page_idx, card_idx, 12),
            ),
        ];
        // 通过官方 `MenuFlyout` 原语渲染（8dp 外框 / 4dp 菜单项 / `OverlayElevationTier::Menu` / `LayerTier::TransientPopup`）。
        widgets::dropdown_menu(ctx.canvas, menu, &options, usize::MAX);
    }

    if ctx.state.demo.modal_open {
        let dialog = Rect::new(
            rect.center().x - 170.0,
            rect.center().y - 82.0,
            340.0,
            164.0,
        );
        let title_label = locale.demo_pick("Delete this item?", "确认删除该条目？");
        let cancel_label = locale.demo_pick("Cancel", "取消");
        let delete_label = locale.demo_pick("Delete", "删除");
        let modal_node = ctx.part(19);
        let cancel_node = ctx.part(20);
        let delete_node = ctx.part(21);
        // 通过官方 `ModalDesc` / `emit_modal`（8dp 圆角 + `SurfaceChrome::dialog` + `OverlayElevationTier::Modal` 40dp 阴影 + `LayerTier::ModalStack`）渲染。
        let modal_desc = unbound_widgets::modal::ModalDesc::new(dialog)
            .with_label(title_label)
            .with_footer(48.0);
        let mut modal_out = unbound_widgets::modal::emit_modal(
            modal_node,
            rect,
            &modal_desc,
            unbound_input::ScopeId::new(unbound_input::FocusId(modal_node)),
            unbound_widgets::ControlState::default(),
        );
        if !scrim && !modal_out.output.primitives.is_empty() {
            modal_out.output.primitives.remove(0);
        }
        // 外壳自身管理示例卡片内按钮命中路由，避免模态底板容器热区吞掉操作按钮点击。
        modal_out.output.hit = None;
        let footer = modal_desc.footer_rect().unwrap_or(Rect::new(
            dialog.origin.x,
            dialog.max().y - 48.0,
            dialog.size.x,
            48.0,
        ));
        let cancel = Rect::new(dialog.origin.x + 18.0, footer.origin.y + 8.0, 92.0, 32.0);
        let delete = Rect::new(dialog.max().x - 112.0, cancel.origin.y, 94.0, 32.0);
        ctx.canvas
            .with_z_floor(unbound_abi::LayerTier::MODAL_STACK_BASE, |canvas| {
                canvas.widget_output(
                    unbound_widgets::WidgetCatalogId::ContentDialog,
                    modal_node,
                    &modal_out.output,
                );
                canvas.text(
                    title_label,
                    Rect::new(
                        dialog.origin.x + 18.0,
                        dialog.origin.y + 16.0,
                        dialog.size.x - 36.0,
                        26.0,
                    ),
                    17.0,
                    palette.text,
                    AlignX::Start,
                    AlignY::Top,
                );
                canvas.text_wrapped(
                    locale.demo_pick(
                        "The action can be undone from the history timeline. The portal captures focus until dismissed.",
                        "此操作可在历史时间线中撤销。关闭前 Portal 会捕获键盘焦点。",
                    ),
                    Rect::new(
                        dialog.origin.x + 18.0,
                        dialog.origin.y + 50.0,
                        dialog.size.x - 36.0,
                        50.0,
                    ),
                    12.0,
                    palette.text_muted,
                );
                widgets::button(
                    canvas,
                    cancel_node,
                    cancel,
                    cancel_label,
                    ButtonVariant::Secondary,
                    true,
                );
                widgets::button(
                    canvas,
                    delete_node,
                    delete,
                    delete_label,
                    ButtonVariant::Primary,
                    true,
                );
                // 在传送门层上重新注册对话框动作。
                for (node, btn_rect, role, label) in [
                    (cancel_node, cancel, Role::Button, cancel_label),
                    (delete_node, delete, Role::Button, delete_label),
                ] {
                    canvas.control_on_layer(
                        node,
                        btn_rect,
                        role,
                        label,
                        unbound_input::CursorKind::Pointer,
                        false,
                        false,
                        unbound_input::HitLayer::ModalStack,
                    );
                }
            });
    }
}

/// 将 [`Placement`] 方位翻译为当前语言环境文案（替代裸 `{chosen:?}`）。
fn localized_placement(state: &crate::state::GalleryState, placement: Placement) -> &str {
    let key = match placement {
        Placement::Top => "tooltip.placement.top",
        Placement::TopStart => "tooltip.placement.top_start",
        Placement::TopEnd => "tooltip.placement.top_end",
        Placement::Bottom => "tooltip.placement.bottom",
        Placement::BottomStart => "tooltip.placement.bottom_start",
        Placement::BottomEnd => "tooltip.placement.bottom_end",
        Placement::Left => "tooltip.placement.left",
        Placement::LeftStart => "tooltip.placement.left_start",
        Placement::LeftEnd => "tooltip.placement.left_end",
        Placement::Right => "tooltip.placement.right",
        Placement::RightStart => "tooltip.placement.right_start",
        Placement::RightEnd => "tooltip.placement.right_end",
    };
    state.t(key)
}

/// Tooltip 演示页气泡模式：纯文本 Win11 样式或富内容组合样式。
#[derive(Copy, Clone)]
enum TooltipDemoKind {
    Plain {
        text_key: &'static str,
    },
    Rich {
        title_key: &'static str,
        desc_key: &'static str,
    },
}

fn tooltip_page(ctx: &mut DemoCtx<'_, '_>) {
    use unbound_theme::Token;
    use unbound_widgets::kbd::{KbdSize, KbdVariant};
    use unbound_widgets::primitive::{glyphs as emit_glyphs, surface};
    use unbound_widgets::shortcut_hint::{
        OverflowPolicy, ShortcutHintDesc, emit_shortcut_hint_with_shaper,
    };
    use unbound_widgets::tooltip::{TOOLTIP_FONT_SIZE, TOOLTIP_MAX_WIDTH, TOOLTIP_PADDING};
    use unbound_widgets::{ControlState, WidgetOutput};

    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let preferred = match ctx.knob(0) as usize {
        1 => Placement::Bottom,
        2 => Placement::Left,
        3 => Placement::Right,
        _ => Placement::Top,
    };
    let show_hints = ctx.knob_on(1);

    let btn_w = 104.0_f32.min((rect.size.x - 24.0) * 0.3);
    let btn_h = 34.0;
    let triggers: [(Rect, TooltipDemoKind, Icon, &[&str]); 5] = [
        (
            Rect::new(rect.origin.x + 6.0, rect.origin.y + 6.0, btn_w, btn_h),
            TooltipDemoKind::Rich {
                title_key: "tooltip.demo.tl.title",
                desc_key: "tooltip.demo.tl.desc",
            },
            Icon::Search,
            &["Ctrl", "K"],
        ),
        (
            Rect::new(
                rect.max().x - btn_w - 6.0,
                rect.origin.y + 6.0,
                btn_w,
                btn_h,
            ),
            TooltipDemoKind::Plain {
                text_key: "tooltip.demo.tr.plain",
            },
            Icon::Moon,
            &["T"],
        ),
        (
            Rect::new(
                rect.center().x - btn_w * 0.5,
                rect.center().y - btn_h * 0.5,
                btn_w,
                btn_h,
            ),
            TooltipDemoKind::Rich {
                title_key: "tooltip.demo.center.title",
                desc_key: "tooltip.demo.center.desc",
            },
            Icon::Layers,
            &["Space"],
        ),
        (
            Rect::new(
                rect.origin.x + 6.0,
                rect.max().y - btn_h - 26.0,
                btn_w,
                btn_h,
            ),
            TooltipDemoKind::Plain {
                text_key: "tooltip.demo.bl.plain",
            },
            Icon::Chart,
            &["F12"],
        ),
        (
            Rect::new(
                rect.max().x - btn_w - 6.0,
                rect.max().y - btn_h - 26.0,
                btn_w,
                btn_h,
            ),
            TooltipDemoKind::Rich {
                title_key: "tooltip.demo.br.title",
                desc_key: "tooltip.demo.br.desc",
            },
            Icon::Snap,
            &["Ctrl", "N"],
        ),
    ];

    let mut active: Option<(u64, Rect, TooltipDemoKind, &[&str])> = None;

    for (index, (button, kind, icon, shortcut_keys)) in triggers.iter().enumerate() {
        let node = ctx.part(30 + index as u16);
        let visual = widgets::button(
            ctx.canvas,
            node,
            *button,
            "",
            ButtonVariant::Secondary,
            true,
        );
        widgets::icon(ctx.canvas, *icon, *button, palette.text, palette.card_bg);
        if show_hints {
            let mode_tag = match kind {
                TooltipDemoKind::Plain { .. } => ctx.state.t("tooltip.demo.kind.plain"),
                TooltipDemoKind::Rich { .. } => ctx.state.t("tooltip.demo.kind.rich"),
            };
            ctx.canvas.text(
                mode_tag,
                Rect::new(
                    button.origin.x + 6.0,
                    button.origin.y + 2.0,
                    button.size.x - 12.0,
                    12.0,
                ),
                12.0,
                palette.text_muted,
                AlignX::Start,
                AlignY::Top,
            );
            let shortcut_label = shortcut_keys.join("+");
            ctx.canvas.text(
                &shortcut_label,
                Rect::new(
                    button.origin.x + 6.0,
                    button.origin.y + 2.0,
                    button.size.x - 12.0,
                    12.0,
                ),
                12.0,
                palette.text_muted,
                AlignX::End,
                AlignY::Top,
            );
        }
        if visual.is_hovered() {
            active = Some((node, *button, *kind, *shortcut_keys));
        }
    }

    if let Some((anchor_node, anchor, kind, shortcut_keys)) = active {
        let tip_node = ctx.part(40);
        match kind {
            TooltipDemoKind::Plain { text_key } => {
                let base = ctx.state.t(text_key);
                let probe = TooltipDesc::labeled(anchor, rect, base)
                    .with_placement(preferred)
                    .with_gap(6.0)
                    .with_viewport_margin(6.0);
                let placement_label = localized_placement(ctx.state, probe.chosen_placement());
                let full_text = format!("{base} ({placement_label})");
                ctx.canvas.emit_tooltip_plain(
                    tip_node,
                    anchor_node,
                    anchor,
                    rect,
                    &full_text,
                    preferred,
                );
            }
            TooltipDemoKind::Rich {
                title_key,
                desc_key,
            } => {
                let title = ctx.state.t(title_key);
                let desc_text = ctx.state.t(desc_key);
                let icon_size = 18.0;
                let icon_gap = 8.0;
                let kbd_gap = 8.0;
                let raw_shortcut = shortcut_keys.join("+");
                let probe_hint = ShortcutHintDesc::parse(Rect::ZERO, &raw_shortcut)
                    .unwrap_or_else(|_| ShortcutHintDesc::default_parity(Rect::ZERO))
                    .with_size(KbdSize::Xs)
                    .with_variant(KbdVariant::Plain);
                let hint_bounds = probe_hint.compute_layout(None).bounds;
                let title_w = ctx.canvas.labels.measure(title, TOOLTIP_FONT_SIZE).x;
                let row1_w = icon_size + icon_gap + title_w + kbd_gap + hint_bounds.width();
                let row1_h = hint_bounds.height().max(16.0);
                let row2_h = 15.0;
                let content_h = row1_h + 4.0 + row2_h;
                let probe =
                    TooltipDesc::rich(anchor, rect, Vec2::new(row1_w.max(180.0), content_h))
                        .with_placement(preferred)
                        .with_gap(6.0)
                        .with_viewport_margin(6.0);
                let placement_label = localized_placement(ctx.state, probe.chosen_placement());
                let body_line = format!("{desc_text} · {placement_label}");
                let body_w = ctx.canvas.labels.measure(&body_line, 12.0).x;
                let max_content_w = (TOOLTIP_MAX_WIDTH - TOOLTIP_PADDING.horizontal()).max(1.0);
                let content_w = row1_w
                    .max(icon_size + icon_gap + body_w)
                    .clamp(160.0, max_content_w);
                let a11y_label = format!(
                    "{title} — {body_line} ({})",
                    probe_hint.spec.plain_text(probe_hint.dialect)
                );
                let desc = TooltipDesc::rich(anchor, rect, Vec2::new(content_w, content_h))
                    .with_label(a11y_label)
                    .with_placement(preferred)
                    .with_gap(6.0)
                    .with_viewport_margin(6.0);

                ctx.canvas.emit_tooltip_rich(
                    tip_node,
                    anchor_node,
                    &desc,
                    |canvas, content_rect, content_z| {
                        let mut child = WidgetOutput::default();
                        // 左侧图标徽章（纯展示圆角底板 + 中心强调点）。
                        let badge_r = Rect::new(
                            content_rect.origin.x,
                            content_rect.origin.y + (row1_h - icon_size) * 0.5,
                            icon_size,
                            icon_size,
                        );
                        child
                            .primitives
                            .push(surface(badge_r, 4.0, Token::ACCENT_SOFT, content_z));
                        let inner_dot =
                            Rect::new(badge_r.origin.x + 5.0, badge_r.origin.y + 5.0, 8.0, 8.0);
                        child.primitives.push(surface(
                            inner_dot,
                            4.0,
                            Token::ACCENT,
                            content_z.saturating_add(1),
                        ));

                        // 第一行：标题与右侧 ShortcutHint 快捷键提示。
                        let text_x = content_rect.origin.x + icon_size + icon_gap;
                        let title_w_avail =
                            (content_rect.max().x - text_x - hint_bounds.width() - kbd_gap)
                                .max(0.0);
                        let title_r =
                            Rect::new(text_x, content_rect.origin.y, title_w_avail, row1_h);
                        let (title_quads, _) = canvas.layout_text(
                            title,
                            title_r,
                            TOOLTIP_FONT_SIZE,
                            AlignX::Start,
                            AlignY::Center,
                        );
                        emit_glyphs(
                            &title_quads,
                            Token::TEXT_PRIMARY,
                            content_z,
                            &mut child.primitives,
                            &mut child.payloads,
                        );

                        let kbd_x = (content_rect.max().x - hint_bounds.width()).max(text_x);
                        let kbd_y = content_rect.origin.y + (row1_h - hint_bounds.height()) * 0.5;
                        let hint_desc = ShortcutHintDesc::from_spec(
                            Rect::new(kbd_x, kbd_y, hint_bounds.width(), hint_bounds.height()),
                            probe_hint.spec.clone(),
                        )
                        .with_size(KbdSize::Xs)
                        .with_variant(KbdVariant::Plain)
                        .with_available_width(Some((content_rect.max().x - text_x).max(0.0)))
                        .with_overflow_policy(OverflowPolicy::Hide)
                        .with_z(content_z);
                        let hint_out = emit_shortcut_hint_with_shaper(
                            0,
                            &hint_desc,
                            ControlState::default(),
                            |t, o, sz| canvas.shape(t, o, sz),
                        );
                        child.append_child_primitives(hint_out);

                        // 第二行：正文说明与本地化放置方位标签。
                        let body_r = Rect::new(
                            text_x,
                            content_rect.origin.y + row1_h + 4.0,
                            (content_rect.max().x - text_x).max(0.0),
                            row2_h,
                        );
                        let (body_quads, _) = canvas.layout_text(
                            &body_line,
                            body_r,
                            11.0,
                            AlignX::Start,
                            AlignY::Center,
                        );
                        emit_glyphs(
                            &body_quads,
                            Token::TEXT_SECONDARY,
                            content_z,
                            &mut child.primitives,
                            &mut child.payloads,
                        );

                        child
                    },
                );
            }
        }
    }

    ctx.canvas.text(
        ctx.state.t("tooltip.demo.hint"),
        Rect::new(rect.origin.x, rect.max().y - 20.0, rect.size.x, 16.0),
        12.0,
        palette.text_muted,
        AlignX::Center,
        AlignY::Center,
    );
}

/// 可排序卡片行。
pub fn drag_drop(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let compact = ctx.knob(0) > 0.5;
    let show_zones = ctx.knob_on(1);
    let gap = 12.0;
    let card_w = ((rect.size.x - 36.0 - gap * 3.0) / 4.0).max(84.0);
    let card_h = if compact { 64.0 } else { 84.0 };
    let top = rect.origin.y + (rect.size.y - card_h) * 0.5;
    let locale = ctx.state.locale;
    let card_titles = [
        locale.demo_pick("Hero", "首屏横幅"),
        locale.demo_pick("Sidebar", "侧边栏"),
        locale.demo_pick("Grid", "内容网格"),
        locale.demo_pick("Footer", "页脚栏"),
    ];
    let order = ctx.state.demo.drag_order.clone();
    for (slot, index) in order.iter().copied().enumerate() {
        let cell = Rect::new(
            rect.origin.x + 18.0 + slot as f32 * (card_w + gap),
            top,
            card_w,
            card_h,
        );
        if show_zones {
            ctx.canvas.stroke(cell, 9.0, palette.grid_dot, 1.0);
        }
        let drag_index = ctx.state.demo.drag_active;
        if drag_index == Some(index) {
            ctx.canvas.rect(cell, 8.0, palette.stage_bg, 0, 0.0, 0.0);
            ctx.canvas.text(
                locale.demo_pick("drop here", "放置于此"),
                cell,
                12.0,
                palette.text_muted,
                AlignX::Center,
                AlignY::Center,
            );
            ctx.control(
                1 + index as u16,
                cell,
                Role::ListItem,
                &format!("{} {}", locale.demo_pick("Card", "卡片"), index + 1),
                false,
            );
            continue;
        }
        let card = Rect::new(cell.origin.x, cell.origin.y, card_w, card_h);
        let hover = ctx.canvas.visual(ctx.part(1 + index as u16), false);
        ctx.canvas.rect(
            card,
            8.0,
            if hover.is_hovered() {
                palette.primary_soft
            } else {
                palette.card_bg
            },
            palette.card_border,
            1.0,
            6.0,
        );
        ctx.canvas.rect(
            Rect::new(card.origin.x + 10.0, card.origin.y + 10.0, 24.0, 24.0),
            4.0,
            palette.primary,
            0,
            0.0,
            0.0,
        );
        ctx.canvas.text(
            &format!("{}", index + 1),
            Rect::new(card.origin.x + 10.0, card.origin.y + 10.0, 24.0, 24.0),
            12.0,
            palette.on_primary,
            AlignX::Center,
            AlignY::Center,
        );
        ctx.canvas.text(
            card_titles[index],
            Rect::new(
                card.origin.x + 42.0,
                card.origin.y + 12.0,
                card.size.x - 50.0,
                14.0,
            ),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Top,
        );
        ctx.canvas.text(
            if compact {
                locale.demo_pick("card", "卡片")
            } else {
                locale.demo_pick("drag to reorder", "拖拽以排序")
            },
            Rect::new(
                card.origin.x + 10.0,
                card.max().y - 20.0,
                card.size.x - 20.0,
                14.0,
            ),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.control(
            1 + index as u16,
            card,
            Role::ListItem,
            &format!("{} {}", locale.demo_pick("Card", "卡片"), index + 1),
            false,
        );
    }
    if let (Some(index), Some(position)) =
        (ctx.state.demo.drag_active, ctx.state.demo.drag_position)
    {
        let card = Rect::new(
            position.x - card_w * 0.5,
            position.y - card_h * 0.5,
            card_w,
            card_h,
        );
        ctx.canvas.rect(card, 8.0, palette.primary, 0, 0.0, 22.0);
        ctx.canvas.text(
            card_titles[index],
            Rect::new(
                card.origin.x + 12.0,
                card.origin.y,
                card.size.x - 24.0,
                card.size.y,
            ),
            13.0,
            palette.on_primary,
            AlignX::Start,
            AlignY::Center,
        );
    }
}

/// `workspace_spaces` 演示交互部件 ID：切换垂直/水平标签栏。
pub const WS_PART_TOGGLE_ORIENTATION: u16 = 1;
/// `workspace_spaces` 演示交互部件 ID：点击 `+` 在当前空间新建标签。
pub const WS_PART_ADD_TAB: u16 = 2;
/// `workspace_spaces` 演示交互部件 ID：打开真实独立工作台演示窗口。
pub const WS_PART_LAUNCH_WORKBENCH: u16 = 3;
/// `workspace_spaces` 演示交互部件 ID 基准：点击切换标签（`10..30`）。
pub const WS_PART_TAB_BASE: u16 = 10;
/// `workspace_spaces` 演示交互部件 ID 基准：点击切换工作空间（`30..40`）。
pub const WS_PART_SPACE_BASE: u16 = 30;

/// 垂直标签栏、标签色彩组、右键菜单与命名工作空间单活切换演示。
pub fn workspace_spaces(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let show_flyout = ctx.knob_on(2);
    let locale = ctx.state.locale;

    let ws_demo = &ctx.state.demo.workspace_spaces;
    let vertical_tabs = ws_demo.vertical_tabs;
    let spaces = ws_demo.manager.spaces();
    let active_space_idx = ws_demo.active_space.min(spaces.len().saturating_sub(1));
    let active_space = &spaces[active_space_idx];
    let tabs = ws_demo.current_tabs();
    let active_tab_idx = ws_demo.current_active_tab();

    let frame = rect.inflate(-8.0);
    ctx.canvas
        .rect(frame, 8.0, palette.stage_bg, palette.card_border, 1.0, 6.0);

    // 1. 标签栏（垂直或水平）+ 色彩组着色徽标 + 方向切换与 `+` 新建标签按钮。
    let (strip_r, content_r) = if vertical_tabs {
        let strip_w = 186.0_f32.min(frame.size.x * 0.34);
        (
            Rect::new(
                frame.origin.x + 6.0,
                frame.origin.y + 6.0,
                strip_w,
                frame.size.y - 12.0,
            ),
            Rect::new(
                frame.origin.x + strip_w + 14.0,
                frame.origin.y + 6.0,
                (frame.size.x - strip_w - 20.0).max(120.0),
                frame.size.y - 12.0,
            ),
        )
    } else {
        (
            Rect::new(
                frame.origin.x + 6.0,
                frame.origin.y + 6.0,
                frame.size.x - 12.0,
                40.0,
            ),
            Rect::new(
                frame.origin.x + 6.0,
                frame.origin.y + 52.0,
                frame.size.x - 12.0,
                (frame.size.y - 58.0).max(100.0),
            ),
        )
    };

    ctx.canvas
        .rect(strip_r, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);

    // 顶部/左侧控制按钮：垂直/水平切换 + 新建标签 `+`。
    let (orient_r, add_r) = if vertical_tabs {
        let btn_h = 24.0;
        let add_w = 28.0;
        let orient_w = (strip_r.size.x - 18.0 - add_w).max(64.0);
        (
            Rect::new(
                strip_r.origin.x + 6.0,
                strip_r.origin.y + 6.0,
                orient_w,
                btn_h,
            ),
            Rect::new(
                strip_r.origin.x + 6.0 + orient_w + 6.0,
                strip_r.origin.y + 6.0,
                add_w,
                btn_h,
            ),
        )
    } else {
        (
            Rect::new(strip_r.origin.x + 6.0, strip_r.origin.y + 7.0, 62.0, 26.0),
            Rect::new(strip_r.max().x - 34.0, strip_r.origin.y + 7.0, 28.0, 26.0),
        )
    };
    let orient_label = if vertical_tabs {
        locale.demo_pick("Vert", "垂直")
    } else {
        locale.demo_pick("Horiz", "水平")
    };
    let orient_node = ctx.part(WS_PART_TOGGLE_ORIENTATION);
    widgets::button(
        ctx.canvas,
        orient_node,
        orient_r,
        orient_label,
        ButtonVariant::Secondary,
        true,
    );
    let add_node = ctx.part(WS_PART_ADD_TAB);
    widgets::button(
        ctx.canvas,
        add_node,
        add_r,
        "+",
        ButtonVariant::Secondary,
        true,
    );

    // 绘制当前空间下的持久化标签列表，并按真实 `TabGroupColor` 着色显示色彩组条/徽章。
    let visible_tabs = if vertical_tabs {
        ((strip_r.size.y - 42.0) / 30.0).floor().max(1.0) as usize
    } else {
        ((strip_r.size.x - 116.0) / 106.0).floor().max(1.0) as usize
    };
    for (idx, tab) in tabs.iter().take(visible_tabs).enumerate() {
        let item_r = if vertical_tabs {
            Rect::new(
                strip_r.origin.x + 6.0,
                strip_r.origin.y + 36.0 + idx as f32 * 30.0,
                strip_r.size.x - 12.0,
                26.0,
            )
        } else {
            Rect::new(
                strip_r.origin.x + 74.0 + idx as f32 * 106.0,
                strip_r.origin.y + 6.0,
                100.0,
                28.0,
            )
        };
        let is_active = idx == active_tab_idx;
        let group_token = workspace_space_swatch_token(tab.group_color).raw();
        ctx.canvas.rect(
            item_r,
            4.0,
            if is_active {
                palette.primary_soft
            } else {
                palette.stage_bg
            },
            if is_active {
                group_token
            } else {
                palette.card_border
            },
            if is_active { 1.4 } else { 0.6 },
            0.0,
        );
        // 真实标签色彩组顶条（水平）或左侧竖条（垂直）。
        let badge_r = if vertical_tabs {
            Rect::new(item_r.origin.x + 5.0, item_r.origin.y + 5.0, 4.0, 16.0)
        } else {
            Rect::new(
                item_r.origin.x + 8.0,
                item_r.origin.y + 2.0,
                item_r.size.x - 16.0,
                3.0,
            )
        };
        ctx.canvas.rect(badge_r, 2.0, group_token, 0, 0.0, 0.0);
        ctx.canvas.text(
            &tab.title,
            Rect::new(
                item_r.origin.x + if vertical_tabs { 15.0 } else { 8.0 },
                item_r.origin.y + if vertical_tabs { 0.0 } else { 3.0 },
                (item_r.size.x - if vertical_tabs { 20.0 } else { 14.0 }).max(20.0),
                item_r.size.y - if vertical_tabs { 0.0 } else { 3.0 },
            ),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.control(
            WS_PART_TAB_BASE + idx as u16,
            item_r,
            Role::Tab,
            &format!("Tab {}", tab.title),
            is_active,
        );
    }

    // 2. 主内容区：当前空间摘要、活动标签色彩组详情与独立工作台窗口入口按钮。
    ctx.canvas.rect(
        content_r,
        8.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        0.0,
    );
    let active_tab_title = tabs
        .get(active_tab_idx)
        .map(|t| t.title.as_str())
        .unwrap_or("Empty");
    let active_tab_color = tabs
        .get(active_tab_idx)
        .map(|t| workspace_space_color_label(t.group_color))
        .unwrap_or("Blue");
    let summary = format!(
        "{}: {} ({} tabs) · {}: {} [{}]",
        locale.demo_pick("Space", "工作空间"),
        active_space.name,
        tabs.len(),
        locale.demo_pick("Tab", "标签"),
        active_tab_title,
        active_tab_color,
    );
    ctx.canvas.text(
        &summary,
        Rect::new(
            content_r.origin.x + 12.0,
            content_r.origin.y + 10.0,
            (content_r.size.x - 24.0).max(80.0),
            22.0,
        ),
        12.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );

    let feedback = format!(
        "{}: {}",
        locale.demo_pick("Last action", "最近动作"),
        ws_demo.last_action
    );
    ctx.canvas.text(
        &feedback,
        Rect::new(
            content_r.origin.x + 12.0,
            content_r.origin.y + 32.0,
            (content_r.size.x - 24.0).max(80.0),
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    // 底部醒目直达按钮：启动真实独立工作台演示窗口（StandaloneDemoKind::Workbench）。
    let launch_w = 232.0_f32.min((content_r.size.x - 24.0).max(120.0));
    let launch_h = 30.0;
    let launch_r = Rect::new(
        content_r.origin.x + 12.0,
        content_r.max().y - launch_h - 10.0,
        launch_w,
        launch_h,
    );
    let launch_node = ctx.part(WS_PART_LAUNCH_WORKBENCH);
    widgets::button(
        ctx.canvas,
        launch_node,
        launch_r,
        locale.demo_pick("Launch Workbench Window", "打开独立工作台窗口"),
        ButtonVariant::Primary,
        true,
    );

    // 3. 可选工作空间单活切换浮层列表（每个空间圆点使用真实 `accent_color` 着色）。
    if show_flyout {
        let flyout_top = content_r.origin.y + 54.0;
        let max_flyout_h = (launch_r.origin.y - flyout_top - 8.0).max(40.0);
        let flyout_r = Rect::new(
            content_r.origin.x + 12.0,
            flyout_top,
            220.0_f32.min((content_r.size.x - 24.0).max(100.0)),
            (spaces.len() as f32 * 30.0 + 16.0).min(max_flyout_h),
        );
        ctx.canvas
            .rect(flyout_r, 8.0, palette.stage_bg, palette.primary, 1.2, 8.0);
        for (idx, sp) in spaces.iter().enumerate() {
            let row_y = flyout_r.origin.y + 8.0 + idx as f32 * 30.0;
            if row_y + 24.0 > flyout_r.max().y {
                break;
            }
            let row_r = Rect::new(flyout_r.origin.x + 8.0, row_y, flyout_r.size.x - 16.0, 26.0);
            let is_cur = sp.id == active_space.id;
            if is_cur {
                ctx.canvas
                    .rect(row_r, 4.0, palette.primary_soft, 0, 0.0, 0.0);
            }
            let swatch_token = workspace_space_swatch_token(sp.accent_color).raw();
            ctx.canvas.rect(
                Rect::new(row_r.origin.x + 6.0, row_r.origin.y + 9.0, 8.0, 8.0),
                4.0,
                swatch_token,
                0,
                0.0,
                0.0,
            );
            let count_for_space = ws_demo.space_tabs.get(idx).map_or(sp.tab_count(), Vec::len);
            let row_text = format!("{} ({count_for_space})", sp.name);
            ctx.canvas.text(
                &row_text,
                Rect::new(
                    row_r.origin.x + 20.0,
                    row_r.origin.y,
                    (row_r.size.x - 26.0).max(20.0),
                    26.0,
                ),
                12.0,
                palette.text,
                AlignX::Start,
                AlignY::Center,
            );
            ctx.control(
                WS_PART_SPACE_BASE + idx as u16,
                row_r,
                Role::MenuItem,
                &format!("Workspace {}", sp.name),
                is_cur,
            );
        }
    }
}
/// Overlays 页中可缩放弹窗演示卡片的索引。
pub const RESIZABLE_POPUPS_CARD: u8 = 2;

/// 可缩放锚定 `Flyout` 演示节点键。
pub const RESIZABLE_FLYOUT_KEY: u64 = 0x5250_0001;

/// 可缩放居中 `StandardModal` 演示节点键。
pub const RESIZABLE_MODAL_KEY: u64 = 0x5250_0002;

/// `UiStateScope::Scoped` 演示使用的作用域标识。
pub const RESIZABLE_DEMO_SCOPE_ID: u64 = 1;

/// 锚定 `Flyout` 默认逻辑尺寸（dp）。
pub const RESIZABLE_FLYOUT_DEFAULT_SIZE: Vec2 = Vec2::new(236.0, 148.0);

/// 居中 `StandardModal` 默认逻辑尺寸（dp）。
pub const RESIZABLE_MODAL_DEFAULT_SIZE: Vec2 = Vec2::new(248.0, 152.0);

/// 复位锚定 `Flyout` 按钮部件 ID。
pub const RESIZABLE_RESET_FLYOUT_PART: u16 = 1;

/// 复位居中 `StandardModal` 按钮部件 ID。
pub const RESIZABLE_RESET_MODAL_PART: u16 = 2;

/// 触发 `release_scope` 清理 `Scoped` 条目按钮部件 ID。
pub const RESIZABLE_RELEASE_SCOPED_PART: u16 = 3;

/// 锚定 `Flyout` 缩放热区起始部件 ID（`100..=107`）。
pub const RESIZABLE_FLYOUT_HANDLE_BASE: u16 = 100;

/// 居中 `StandardModal` 缩放热区起始部件 ID（`110..=117`）。
pub const RESIZABLE_MODAL_HANDLE_BASE: u16 = 110;

/// 演示 `Flyout` 持久化/作用域逻辑键。
pub const RESIZABLE_FLYOUT_STATE_KEY: &str = "showcase/overlays/anchored_flyout";

/// 演示 `StandardModal` 持久化/作用域逻辑键。
pub const RESIZABLE_MODAL_STATE_KEY: &str = "showcase/overlays/standard_modal";

/// 根据旋钮下标构造四级 [`UiStateScope`]。
#[must_use]
pub fn resizable_demo_scope(scope_idx: usize, key: &str) -> UiStateScope {
    match scope_idx {
        0 => UiStateScope::Ephemeral,
        1 => UiStateScope::scoped(RESIZABLE_DEMO_SCOPE_ID, key),
        2 => UiStateScope::session(key),
        _ => UiStateScope::persistent(PersistKey::new(key)),
    }
}

/// 返回四级 [`UiStateScope`] 的可读短名称。
#[must_use]
pub const fn resizable_scope_label(scope_idx: usize) -> &'static str {
    match scope_idx {
        0 => "Ephemeral",
        1 => "Scoped(#1)",
        2 => "Session",
        _ => "Persistent",
    }
}

/// 构造锚定 `Flyout` 的 [`ResizableSpec`]（`AutoFromPlacement`，右下角锚定 `TopEnd` 仅开放 3 向）。
#[must_use]
pub fn resizable_flyout_spec(scope_idx: usize) -> ResizableSpec {
    ResizableSpec::new(resizable_demo_scope(scope_idx, RESIZABLE_FLYOUT_STATE_KEY))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(172.0, 108.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(360.0, 232.0)))
        .with_double_click_reset(true)
}

/// 构造居中 `StandardModal` 的 [`ResizableSpec`]（`AutoFromPlacement`，8 向对称缩放）。
#[must_use]
pub fn resizable_modal_spec(scope_idx: usize) -> ResizableSpec {
    ResizableSpec::new(resizable_demo_scope(scope_idx, RESIZABLE_MODAL_STATE_KEY))
        .with_edges(ResizeEdges::AutoFromPlacement)
        .with_min_size(Vec2::new(176.0, 112.0))
        .with_max_size_policy(PopupMaxSizePolicy::Fixed(Vec2::new(380.0, 236.0)))
        .with_double_click_reset(true)
}

/// 将 [`ResizeHandle`] 编码为对应弹窗的唯一热区部件 ID。
#[must_use]
pub const fn encode_resizable_handle_part(is_modal: bool, handle: ResizeHandle) -> u16 {
    let base = if is_modal {
        RESIZABLE_MODAL_HANDLE_BASE
    } else {
        RESIZABLE_FLYOUT_HANDLE_BASE
    };
    base + (handle.discriminant_u64() as u16 - 1)
}

/// 将热区部件 ID 反解为 `(is_modal, ResizeHandle)`。
#[must_use]
pub const fn decode_resizable_handle_part(part: u16) -> Option<(bool, ResizeHandle)> {
    let (is_modal, offset) =
        if part >= RESIZABLE_MODAL_HANDLE_BASE && part < RESIZABLE_MODAL_HANDLE_BASE + 8 {
            (true, part - RESIZABLE_MODAL_HANDLE_BASE)
        } else if part >= RESIZABLE_FLYOUT_HANDLE_BASE && part < RESIZABLE_FLYOUT_HANDLE_BASE + 8 {
            (false, part - RESIZABLE_FLYOUT_HANDLE_BASE)
        } else {
            return None;
        };
    let handle = match offset {
        0 => ResizeHandle::Top,
        1 => ResizeHandle::Bottom,
        2 => ResizeHandle::Left,
        3 => ResizeHandle::Right,
        4 => ResizeHandle::TopLeft,
        5 => ResizeHandle::TopRight,
        6 => ResizeHandle::BottomLeft,
        7 => ResizeHandle::BottomRight,
        _ => return None,
    };
    Some((is_modal, handle))
}

/// 绘制单个可缩放弹窗的边/角拖拽热区并注册到 Portal 命中层。
fn draw_and_register_resize_handles(
    ctx: &mut DemoCtx<'_, '_>,
    popup_rect: Rect,
    mask: u8,
    is_modal: bool,
    show_handles: bool,
    active_handle: Option<ResizeHandle>,
) {
    let palette = *ctx.canvas.palette;
    let handles = compute_handle_rects(
        popup_rect,
        mask,
        DEFAULT_RESIZE_EDGE_THICKNESS_DP,
        DEFAULT_RESIZE_CORNER_SIZE_DP,
    );
    for (handle, h_rect) in handles {
        let part = encode_resizable_handle_part(is_modal, handle);
        let visual = ctx.canvas.visual(ctx.part(part), false);
        let is_active = active_handle == Some(handle);
        if show_handles || visual.is_hovered() || is_active {
            let fill = if is_active {
                palette.primary
            } else if visual.is_hovered() {
                palette.primary_hover
            } else if handle.is_corner() {
                palette.primary
            } else {
                palette.primary_soft
            };
            let radius = if handle.is_corner() { 3.0 } else { 2.0 };
            let draw_r = if handle.is_corner() {
                Rect::new(
                    h_rect.origin.x + 2.0,
                    h_rect.origin.y + 2.0,
                    (h_rect.width() - 4.0).max(4.0),
                    (h_rect.height() - 4.0).max(4.0),
                )
            } else {
                h_rect
            };
            ctx.canvas.rect(draw_r, radius, fill, 0, 0.0, 0.0);
        }
        let label = if is_modal {
            match handle {
                ResizeHandle::Top => "Resize modal top edge",
                ResizeHandle::Bottom => "Resize modal bottom edge",
                ResizeHandle::Left => "Resize modal left edge",
                ResizeHandle::Right => "Resize modal right edge",
                ResizeHandle::TopLeft => "Resize modal top-left corner",
                ResizeHandle::TopRight => "Resize modal top-right corner",
                ResizeHandle::BottomLeft => "Resize modal bottom-left corner",
                ResizeHandle::BottomRight => "Resize modal bottom-right corner",
            }
        } else {
            match handle {
                ResizeHandle::Top => "Resize flyout top edge",
                ResizeHandle::Bottom => "Resize flyout bottom edge",
                ResizeHandle::Left => "Resize flyout left edge",
                ResizeHandle::Right => "Resize flyout right edge",
                ResizeHandle::TopLeft => "Resize flyout top-left corner",
                ResizeHandle::TopRight => "Resize flyout top-right corner",
                ResizeHandle::BottomLeft => "Resize flyout bottom-left corner",
                ResizeHandle::BottomRight => "Resize flyout bottom-right corner",
            }
        };
        ctx.canvas.control_on_layer(
            ctx.part(part),
            h_rect,
            Role::Slider,
            label,
            handle.cursor(),
            false,
            false,
            if is_modal {
                unbound_input::HitLayer::ModalStack
            } else {
                unbound_input::HitLayer::TransientPopup
            },
        );
    }
}

/// 可缩放锚定 `Flyout`（右下角 `TopEnd` 3 向自由扩展）与居中对称 `StandardModal`（8 向对称）演示。
pub fn resizable_popups(ctx: &mut DemoCtx<'_, '_>) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let locale = ctx.state.locale;
    let scope_idx = ctx.knob(0) as usize;
    let target_mode = ctx.knob(1) as usize;
    let show_handles = ctx.knob_on(2);

    let flyout_spec = resizable_flyout_spec(scope_idx);
    let modal_spec = resizable_modal_spec(scope_idx);

    let rp = &ctx.state.demo.resizable_popups;
    let dirty = rp.store.is_persistent_dirty();
    let revision = rp.store.persistent_revision();
    let reset_count = rp.reset_count;
    let scope_releases = rp.scope_release_count;
    let feedback_text = rp.last_feedback.clone();

    let flyout_dragging = rp.session.is_dragging_popup(RESIZABLE_FLYOUT_KEY);
    let modal_dragging = rp.session.is_dragging_popup(RESIZABLE_MODAL_KEY);
    let active_handle = rp.session.active().map(|drag| drag.handle);

    let flyout_desired_axes = rp
        .session
        .resolve_desired_size(RESIZABLE_FLYOUT_KEY, &flyout_spec, &rp.store)
        .unwrap_or(AxisDesiredSize::NONE);
    let flyout_desired = flyout_desired_axes.resolve_with_fallback(RESIZABLE_FLYOUT_DEFAULT_SIZE);
    let modal_desired_axes = rp
        .session
        .resolve_desired_size(RESIZABLE_MODAL_KEY, &modal_spec, &rp.store)
        .unwrap_or(AxisDesiredSize::NONE);
    let modal_desired = modal_desired_axes.resolve_with_fallback(RESIZABLE_MODAL_DEFAULT_SIZE);

    // 顶部状态与快捷控制栏。
    let bar = Rect::new(
        rect.origin.x + 12.0,
        rect.origin.y + 8.0,
        rect.width() - 24.0,
        30.0,
    );
    ctx.canvas
        .rect(bar, 8.0, palette.card_bg, palette.card_border, 1.0, 0.0);

    let scope_badge = Rect::new(bar.origin.x + 6.0, bar.origin.y + 4.0, 148.0, 22.0);
    ctx.canvas.rect(
        scope_badge,
        4.0,
        if dirty {
            palette.warning_soft
        } else {
            palette.primary_soft
        },
        0,
        0.0,
        0.0,
    );
    let scope_text = format!(
        "{} · rev {}{}",
        resizable_scope_label(scope_idx),
        revision,
        if dirty { " *" } else { "" }
    );
    ctx.canvas.text(
        &scope_text,
        scope_badge,
        12.0,
        if dirty {
            palette.warning
        } else {
            palette.primary
        },
        AlignX::Center,
        AlignY::Center,
    );

    let btn_w = 88.0;
    let release_w = 104.0;
    let release_btn = Rect::new(
        bar.max().x - release_w - 6.0,
        bar.origin.y + 3.0,
        release_w,
        24.0,
    );
    let reset_modal_btn = Rect::new(
        release_btn.origin.x - btn_w - 6.0,
        bar.origin.y + 3.0,
        btn_w,
        24.0,
    );
    let reset_flyout_btn = Rect::new(
        reset_modal_btn.origin.x - btn_w - 6.0,
        bar.origin.y + 3.0,
        btn_w,
        24.0,
    );

    widgets::button(
        ctx.canvas,
        ctx.part(RESIZABLE_RESET_FLYOUT_PART),
        reset_flyout_btn,
        locale.demo_pick("Reset Flyout", "复位浮层"),
        ButtonVariant::Subtle,
        true,
    );
    widgets::button(
        ctx.canvas,
        ctx.part(RESIZABLE_RESET_MODAL_PART),
        reset_modal_btn,
        locale.demo_pick("Reset Modal", "复位模态"),
        ButtonVariant::Subtle,
        true,
    );
    widgets::button(
        ctx.canvas,
        ctx.part(RESIZABLE_RELEASE_SCOPED_PART),
        release_btn,
        locale.demo_pick("Release Scoped", "释放作用域"),
        ButtonVariant::Secondary,
        true,
    );

    let feedback_r = Rect::new(
        scope_badge.max().x + 8.0,
        bar.origin.y,
        (reset_flyout_btn.origin.x - scope_badge.max().x - 16.0).max(40.0),
        bar.height(),
    );
    let status_line = format!("{feedback_text} (resets: {reset_count}, gc: {scope_releases})");
    ctx.canvas.text(
        &status_line,
        feedback_r,
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Center,
    );

    // 主演示舞台区。
    let stage = Rect::new(
        rect.origin.x + 12.0,
        bar.max().y + 8.0,
        rect.width() - 24.0,
        (rect.max().y - bar.max().y - 18.0).max(160.0),
    );

    let show_modal = target_mode == 1 || target_mode == 2;
    let show_flyout = target_mode == 0 || target_mode == 2;

    let (modal_stage, flyout_stage) = if target_mode == 2 {
        let gap = 12.0;
        let half_w = ((stage.width() - gap) * 0.5).max(180.0);
        (
            Rect::new(stage.origin.x, stage.origin.y, half_w, stage.height()),
            Rect::new(
                stage.origin.x + half_w + gap,
                stage.origin.y,
                (stage.width() - half_w - gap).max(180.0),
                stage.height(),
            ),
        )
    } else {
        (stage, stage)
    };

    // 1) 居中对称 StandardModal 演示舞台（8 向对称缩放保居中）。
    if show_modal {
        ctx.canvas.rect(
            modal_stage,
            8.0,
            palette.stage_bg,
            palette.stage_grid,
            1.0,
            0.0,
        );
        ctx.canvas
            .rect(modal_stage, 8.0, palette.overlay_scrim, 0, 0.0, 0.0);
        // 舞台顶栏标题。
        ctx.canvas.text(
            locale.demo_pick(
                "StandardModal · Centered 8-way Symmetric (2× delta)",
                "StandardModal · 居中 8 向对称缩放（2× 位移保居中）",
            ),
            Rect::new(
                modal_stage.origin.x + 10.0,
                modal_stage.origin.y + 6.0,
                modal_stage.width() - 20.0,
                18.0,
            ),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );

        let safe_box = Vec2::new(
            (modal_stage.width() - 24.0).max(120.0),
            (modal_stage.height() - 42.0).max(90.0),
        );
        let modal_bounds = ResolvedResizeBounds::from_viewport(
            &modal_spec,
            RESIZABLE_MODAL_DEFAULT_SIZE,
            safe_box,
            4.0,
        );
        let modal_eff = modal_bounds.resolve_effective_size(modal_desired_axes);
        let center_y = modal_stage.origin.y + 26.0 + (modal_stage.height() - 32.0) * 0.5;
        let modal_rect = Rect::new(
            modal_stage.center().x - modal_eff.x * 0.5,
            center_y - modal_eff.y * 0.5,
            modal_eff.x,
            modal_eff.y,
        );

        // 中心十字辅助线，直观呈现对称缩放保居中。
        ctx.canvas.rect(
            Rect::new(
                modal_stage.center().x - 0.5,
                modal_stage.origin.y + 26.0,
                1.0,
                modal_stage.height() - 34.0,
            ),
            0.0,
            palette.stage_grid,
            0,
            0.0,
            0.0,
        );
        ctx.canvas.rect(
            Rect::new(
                modal_stage.origin.x + 8.0,
                center_y - 0.5,
                modal_stage.width() - 16.0,
                1.0,
            ),
            0.0,
            palette.stage_grid,
            0,
            0.0,
            0.0,
        );

        ctx.canvas.rect(
            modal_rect,
            8.0,
            palette.overlay_bg,
            if modal_dragging {
                palette.primary
            } else {
                palette.card_border
            },
            if modal_dragging { 1.6 } else { 1.0 },
            22.0,
        );

        ctx.canvas.text(
            locale.demo_pick("Diagnostics Modal", "诊断配置模态弹窗"),
            Rect::new(
                modal_rect.origin.x + 14.0,
                modal_rect.origin.y + 12.0,
                (modal_rect.width() - 28.0).max(40.0),
                20.0,
            ),
            12.5,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        let mode_tag = if modal_dragging {
            locale.demo_pick("Preview (Translucent)", "拖拽预览（材质降级）")
        } else {
            locale.demo_pick(
                "Committed · Double-click edge to reset",
                "已提交 · 双击热区复位",
            )
        };
        ctx.canvas.text(
            mode_tag,
            Rect::new(
                modal_rect.origin.x + 14.0,
                modal_rect.origin.y + 34.0,
                (modal_rect.width() - 28.0).max(40.0),
                16.0,
            ),
            12.0,
            if modal_dragging {
                palette.primary
            } else {
                palette.text_muted
            },
            AlignX::Start,
            AlignY::Center,
        );
        let size_line = format!(
            "desired {:.0}×{:.0} · eff {:.0}×{:.0} dp",
            modal_desired.x, modal_desired.y, modal_eff.x, modal_eff.y
        );
        ctx.canvas.text(
            &size_line,
            Rect::new(
                modal_rect.origin.x + 14.0,
                modal_rect.origin.y + 56.0,
                (modal_rect.width() - 28.0).max(40.0),
                18.0,
            ),
            12.0,
            palette.primary,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            locale.demo_pick(
                "8 handles enabled · center locked",
                "8 向热区全开 · 中心坐标锁定",
            ),
            Rect::new(
                modal_rect.origin.x + 14.0,
                modal_rect.max().y - 26.0,
                (modal_rect.width() - 28.0).max(40.0),
                16.0,
            ),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );

        let modal_mask = modal_spec.edges.resolve_mask_for_centered_modal();
        draw_and_register_resize_handles(
            ctx,
            modal_rect,
            modal_mask,
            true,
            show_handles,
            if modal_dragging { active_handle } else { None },
        );
    }

    // 2) 右下角锚定 Flyout 演示舞台（Placement::TopEnd + AutoFromPlacement -> Left/Top/TopLeft 3 向）。
    if show_flyout {
        ctx.canvas.rect(
            flyout_stage,
            8.0,
            palette.stage_bg,
            palette.stage_grid,
            1.0,
            0.0,
        );
        ctx.canvas.text(
            locale.demo_pick(
                "Anchored Flyout · TopEnd AutoFromPlacement (Left / Top / TopLeft)",
                "锚定 Flyout · 右下角 TopEnd 自动仅开左/上/左上 3 向",
            ),
            Rect::new(
                flyout_stage.origin.x + 10.0,
                flyout_stage.origin.y + 6.0,
                flyout_stage.width() - 20.0,
                18.0,
            ),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );

        // 右下角固定锚点按钮（拖拽期间绝不漂移）。
        let anchor_btn = Rect::new(
            flyout_stage.max().x - 118.0,
            flyout_stage.max().y - 38.0,
            104.0,
            28.0,
        );
        ctx.canvas.rect(
            anchor_btn,
            4.0,
            palette.primary_soft,
            palette.primary,
            1.2,
            0.0,
        );
        ctx.canvas.text(
            locale.demo_pick("Shortcuts ?", "快捷键 ?"),
            anchor_btn,
            12.0,
            palette.primary,
            AlignX::Center,
            AlignY::Center,
        );

        let avail_w = (anchor_btn.max().x - flyout_stage.origin.x - 16.0).max(120.0);
        let avail_h = (anchor_btn.origin.y - flyout_stage.origin.y - 34.0).max(88.0);
        let flyout_bounds = ResolvedResizeBounds::from_viewport(
            &flyout_spec,
            RESIZABLE_FLYOUT_DEFAULT_SIZE,
            Vec2::new(avail_w, avail_h),
            0.0,
        );
        let flyout_eff = flyout_bounds.resolve_effective_size(flyout_desired_axes);

        // 右下角对齐锚点上方：向左与向上扩展，右下角贴齐 anchor_btn 右缘与上缘。
        let flyout_rect = Rect::new(
            (anchor_btn.max().x - flyout_eff.x).max(flyout_stage.origin.x + 10.0),
            (anchor_btn.origin.y - 8.0 - flyout_eff.y).max(flyout_stage.origin.y + 26.0),
            flyout_eff.x,
            flyout_eff.y,
        );

        ctx.canvas.rect(
            flyout_rect,
            8.0,
            palette.overlay_bg,
            if flyout_dragging {
                palette.primary
            } else {
                palette.card_border
            },
            if flyout_dragging { 1.6 } else { 1.0 },
            18.0,
        );

        // 锚点锁定小标记（右下角固定点）。
        let pin_r = Rect::new(
            flyout_rect.max().x - 10.0,
            flyout_rect.max().y - 10.0,
            6.0,
            6.0,
        );
        ctx.canvas.rect(pin_r, 3.0, palette.success, 0, 0.0, 0.0);

        ctx.canvas.text(
            locale.demo_pick("Shortcuts Cheat Sheet", "快捷键速查浮层"),
            Rect::new(
                flyout_rect.origin.x + 14.0,
                flyout_rect.origin.y + 12.0,
                (flyout_rect.width() - 28.0).max(40.0),
                20.0,
            ),
            12.5,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        let f_mode = if flyout_dragging {
            locale.demo_pick(
                "Preview (SyncNativePopup locked)",
                "拖拽预览（原生窗切换锁定）",
            )
        } else {
            locale.demo_pick(
                "Anchor locked · Light-Dismiss safe",
                "锚点锁定 · 轻触保护子树",
            )
        };
        ctx.canvas.text(
            f_mode,
            Rect::new(
                flyout_rect.origin.x + 14.0,
                flyout_rect.origin.y + 34.0,
                (flyout_rect.width() - 28.0).max(40.0),
                16.0,
            ),
            12.0,
            if flyout_dragging {
                palette.primary
            } else {
                palette.text_muted
            },
            AlignX::Start,
            AlignY::Center,
        );
        let f_size_line = format!(
            "desired {:.0}×{:.0} · eff {:.0}×{:.0} dp",
            flyout_desired.x, flyout_desired.y, flyout_eff.x, flyout_eff.y
        );
        ctx.canvas.text(
            &f_size_line,
            Rect::new(
                flyout_rect.origin.x + 14.0,
                flyout_rect.origin.y + 56.0,
                (flyout_rect.width() - 28.0).max(40.0),
                18.0,
            ),
            12.0,
            palette.primary,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text(
            locale.demo_pick(
                "3 free handles (L / T / TL) · double-click reset",
                "3 向自由热区（左/上/左上）· 双击复位",
            ),
            Rect::new(
                flyout_rect.origin.x + 14.0,
                flyout_rect.max().y - 26.0,
                (flyout_rect.width() - 28.0).max(40.0),
                16.0,
            ),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );

        let flyout_mask = flyout_spec
            .edges
            .resolve_mask_for_anchored(Placement::TopEnd);
        draw_and_register_resize_handles(
            ctx,
            flyout_rect,
            flyout_mask,
            false,
            show_handles,
            if flyout_dragging { active_handle } else { None },
        );
    }
}

/// `DragDrop` 页卡 2（`panel_stack`）索引常量。
pub const PANEL_STACK_CARD: u8 = 2;

/// `panel_stack` 演示交互部件 ID 基准：面板标题栏左侧主热区（`10..20`）。
pub const PANEL_STACK_HEADER_BASE: u16 = 10;

/// `panel_stack` 演示交互部件 ID 基准：面板标题栏右侧 `header_trailing` `+` 按钮（`30..40`）。
pub const PANEL_STACK_TRAILING_ADD_BASE: u16 = 30;

/// `panel_stack` 演示宿主追加右键菜单项标识：新增图层。
pub const PANEL_STACK_HOST_ADD_LAYER: &str = "showcase.panel_stack.add_layer";

/// `panel_stack` 演示宿主追加右键菜单项标识：检视当前面板。
pub const PANEL_STACK_HOST_INSPECT: &str = "showcase.panel_stack.inspect";

/// 垂直可折叠、可排序面板栈交互演示（`DemoKind::PanelStack`）。
pub fn panel_stack(ctx: &mut DemoCtx<'_, '_>) {
    use unbound_app::{PanelBodySlotHeight, PanelLayoutInput, compute_panel_stack_layout};
    use unbound_theme::Token;
    use unbound_widgets::panel_stack::{
        PANEL_STACK_CARD_GAP, PanelStackHeaderWidget, PanelStackVariant, emit_panel_stack_header,
    };
    use unbound_widgets::reorder::DropPlacement;

    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let locale = ctx.state.locale;
    let demo = &ctx.state.demo.panel_stack;
    let variant = demo.variant;
    let density = demo.density;
    let ordered = demo.ordered_items();

    // 顶部提示与实时状态条（含 Alt+Left Click 与右键提示）。
    let bar = Rect::new(
        rect.origin.x + 12.0,
        rect.origin.y + 8.0,
        rect.width() - 24.0,
        28.0,
    );
    ctx.canvas
        .rect(bar, 4.0, palette.stage_bg, palette.card_border, 1.0, 0.0);
    let hint_text = locale.demo_pick(
        "Alt+Click: Solo · Right-click: Menu · Drag: Reorder",
        "Alt+点击：独奏 · 右键：菜单 · 拖拽：排序",
    );
    ctx.canvas.text_elided(
        hint_text,
        Rect::new(
            bar.origin.x + 10.0,
            bar.origin.y,
            bar.width() * 0.54 - 14.0,
            bar.height(),
        ),
        12.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );
    ctx.canvas.text_elided(
        &demo.last_action,
        Rect::new(
            bar.origin.x + bar.width() * 0.54 + 4.0,
            bar.origin.y,
            bar.width() * 0.46 - 14.0,
            bar.height(),
        ),
        12.0,
        palette.primary,
        AlignX::End,
        AlignY::Center,
    );

    // 主演示容器（居中模拟侧栏检视器容器）。
    let stage = Rect::new(
        rect.origin.x + 12.0,
        bar.max().y + 8.0,
        rect.width() - 24.0,
        (rect.max().y - bar.max().y - 16.0).max(200.0),
    );
    ctx.canvas
        .rect(stage, 4.0, palette.stage_bg, palette.stage_grid, 1.0, 0.0);

    let stack_w = (stage.width() - 28.0).min(460.0);
    let stack_x = stage.origin.x + (stage.width() - stack_w) * 0.5;
    let stack_top = stage.origin.y + 10.0;
    let stack_h = (stage.height() - 20.0).max(160.0);
    let stack_bounds = Rect::new(stack_x, stack_top, stack_w, stack_h);
    if variant == PanelStackVariant::Sidebar {
        ctx.canvas.rect(
            stack_bounds,
            4.0,
            palette.card_bg,
            palette.card_border,
            1.0,
            0.0,
        );
    }

    let header_h = density.header_height();
    let gap = if variant == PanelStackVariant::Card {
        PANEL_STACK_CARD_GAP
    } else {
        0.0
    };

    // 使用真实混合高度求解器分配 Intrinsic + Flex 内容体高度。
    let layout_inputs: Vec<PanelLayoutInput> = ordered
        .iter()
        .map(|item| {
            let expanded = demo.stack.is_expanded(item);
            let measured = match item.id.as_str() {
                "properties" => Some(82.0),
                "pinned" => Some(44.0),
                _ => None,
            };
            PanelLayoutInput {
                id: item.id.clone(),
                sizing: item.sizing,
                progress: if expanded { 1.0 } else { 0.0 },
                should_build_body: expanded || !item.collapsible,
                measured_body_height: measured,
            }
        })
        .collect();
    let plan = compute_panel_stack_layout(stack_h, header_h, gap, &layout_inputs);

    let mut rects_out: Vec<(String, Rect)> = Vec::with_capacity(ordered.len());
    let mut cursor_y = stack_top;
    let dragging_source = demo.stack.drag.source_id().map(str::to_owned);
    let active_drop = demo.stack.drag.drop_target().cloned();

    for (idx, item) in ordered.iter().enumerate() {
        let expanded = demo.stack.is_expanded(item);
        let body_h = match plan.body_heights.get(idx).copied() {
            Some(PanelBodySlotHeight::Fixed { slot_height, .. }) => slot_height,
            Some(PanelBodySlotHeight::Auto { min_height, .. }) => min_height.unwrap_or(44.0),
            Some(PanelBodySlotHeight::Skipped) | None => 0.0,
        };
        let panel_h = (header_h + body_h).min((stack_bounds.max().y - cursor_y).max(0.0));
        if panel_h < 8.0 {
            break;
        }
        let panel_rect = Rect::new(stack_x, cursor_y, stack_w, panel_h);
        rects_out.push((item.id.clone(), panel_rect));

        // Card 变体由面板外层统一绘制整卡底色与 1px 外描边，消除分槽竖线与双层边框。
        if variant == PanelStackVariant::Card {
            ctx.canvas.rect(
                panel_rect,
                4.0,
                palette.card_bg,
                palette.card_border,
                1.0,
                0.0,
            );
        }

        // 标题栏物理分槽：整行底板完整包住左侧主热区与右侧计数徽章 / `+` 按钮。
        let trailing_count = demo.trailing_count(&item.id);
        let trailing_w = if trailing_count.is_some() { 64.0 } else { 0.0 };
        let hdr_row_r = Rect::new(stack_x, cursor_y, stack_w, header_h);
        let hdr_main_r = Rect::new(
            stack_x,
            cursor_y,
            (stack_w - trailing_w).max(80.0),
            header_h,
        );
        let hdr_node = ctx.part(PANEL_STACK_HEADER_BASE + idx as u16);
        let add_node = ctx.part(PANEL_STACK_TRAILING_ADD_BASE + idx as u16);
        let hdr_state = ctx.canvas.control_state(hdr_node, false, expanded);
        let add_state = ctx.canvas.control_state(add_node, false, false);
        let is_dragging_this =
            dragging_source.as_deref() == Some(item.id.as_str()) && demo.stack.drag.is_dragging();
        let row_pressed =
            is_dragging_this || matches!(hdr_state.phase, unbound_widgets::PointerPhase::Pressed);
        let row_hovered = matches!(hdr_state.phase, unbound_widgets::PointerPhase::Hovered)
            || (trailing_count.is_some()
                && matches!(
                    add_state.phase,
                    unbound_widgets::PointerPhase::Hovered | unbound_widgets::PointerPhase::Pressed
                ));
        if row_pressed || row_hovered {
            let fill = if row_pressed {
                palette.nav_selected
            } else {
                palette.nav_hover
            };
            let border = if is_dragging_this { palette.primary } else { 0 };
            ctx.canvas.rect(
                hdr_row_r,
                unbound_widgets::PANEL_STACK_CORNER_RADIUS,
                fill,
                border,
                if is_dragging_this { 1.0 } else { 0.0 },
                0.0,
            );
        }
        let desc = PanelStackHeaderWidget::from_item(item, expanded)
            .with_density(density)
            .with_variant(variant)
            .with_dragging(is_dragging_this)
            .with_card_chrome(false)
            .with_surface_bg(false)
            .with_bottom_divider(false)
            .with_position_in_set(idx + 1, ordered.len());
        let title_x = hdr_main_r.origin.x + density.horizontal_padding() + 40.0;
        let title_r = Rect::new(
            title_x,
            hdr_main_r.origin.y,
            (hdr_main_r.max().x - title_x - 8.0).max(24.0),
            hdr_main_r.height(),
        );
        let (title_glyphs, _) = ctx.canvas.layout_text(
            &item.title,
            title_r,
            density.title_font_size(),
            AlignX::Start,
            AlignY::Center,
        );
        let hdr_out =
            emit_panel_stack_header(hdr_node, &desc, hdr_main_r, hdr_state, &title_glyphs);
        ctx.canvas.control_output(hdr_node, &hdr_out);

        if let Some(count) = trailing_count {
            let badge_r = Rect::new(
                hdr_main_r.max().x + 4.0,
                cursor_y + (header_h - 18.0) * 0.5,
                26.0,
                18.0,
            );
            ctx.canvas
                .rect(badge_r, 4.0, palette.primary_soft, 0, 0.0, 0.0);
            ctx.canvas.text(
                &count.to_string(),
                badge_r,
                12.0,
                palette.primary,
                AlignX::Center,
                AlignY::Center,
            );
            let add_r = Rect::new(
                badge_r.max().x + 4.0,
                cursor_y + (header_h - 20.0) * 0.5,
                22.0,
                20.0,
            );
            widgets::button(
                ctx.canvas,
                add_node,
                add_r,
                "+",
                ButtonVariant::Subtle,
                true,
            );
        }

        // Sidebar 变体在面板最底部绘整宽 1px 分割线（涵盖展开态与折叠态，绝不在 header_trailing 截断）。
        if variant == PanelStackVariant::Sidebar && idx + 1 < ordered.len() {
            ctx.canvas.rect(
                Rect::new(
                    panel_rect.origin.x,
                    panel_rect.max().y - 1.0,
                    panel_rect.width(),
                    1.0,
                ),
                0.0,
                palette.card_border,
                0,
                0.0,
                0.0,
            );
        }

        // 面板内容体（折叠时跳过构建）。
        let avail_body_h = (panel_rect.max().y - (cursor_y + header_h)).max(0.0);
        if avail_body_h >= 12.0 && (expanded || !item.collapsible) {
            let body_r = Rect::new(stack_x, cursor_y + header_h, stack_w, avail_body_h);

            match item.id.as_str() {
                "properties" => {
                    let rows = [
                        ("Position", "X 128.0 · Y 64.0 · Z 0.0"),
                        ("Sizing", "Intrinsic (min 68dp, max 110dp)"),
                        ("Surface", "Fluent 2 · Opacity 100%"),
                    ];
                    for (r_idx, (k, v)) in rows.iter().enumerate() {
                        let y = body_r.origin.y + 6.0 + r_idx as f32 * 22.0;
                        if y + 18.0 > body_r.max().y {
                            break;
                        }
                        ctx.canvas.text(
                            k,
                            Rect::new(body_r.origin.x + 14.0, y, 90.0, 18.0),
                            12.0,
                            palette.text_muted,
                            AlignX::Start,
                            AlignY::Center,
                        );
                        ctx.canvas.text(
                            v,
                            Rect::new(
                                body_r.origin.x + 110.0,
                                y,
                                (body_r.width() - 124.0).max(40.0),
                                18.0,
                            ),
                            12.0,
                            palette.text,
                            AlignX::Start,
                            AlignY::Center,
                        );
                    }
                }
                "layers" => {
                    let row_h = 20.0;
                    for (l_idx, layer_name) in demo.layers.iter().enumerate() {
                        let y = body_r.origin.y + 4.0 + l_idx as f32 * row_h;
                        if y + row_h > body_r.max().y - 2.0 {
                            break;
                        }
                        let row_r = Rect::new(
                            body_r.origin.x + 10.0,
                            y,
                            (body_r.width() - 20.0).max(40.0),
                            row_h - 2.0,
                        );
                        if l_idx == 0 {
                            ctx.canvas
                                .rect(row_r, 4.0, palette.primary_soft, 0, 0.0, 0.0);
                        }
                        ctx.canvas.text(
                            layer_name,
                            Rect::new(
                                row_r.origin.x + 8.0,
                                row_r.origin.y,
                                row_r.width() - 54.0,
                                row_r.height(),
                            ),
                            12.0,
                            if l_idx == 0 {
                                palette.primary
                            } else {
                                palette.text
                            },
                            AlignX::Start,
                            AlignY::Center,
                        );
                        ctx.canvas.text(
                            "Flex",
                            Rect::new(row_r.max().x - 42.0, row_r.origin.y, 36.0, row_r.height()),
                            12.0,
                            palette.text_muted,
                            AlignX::End,
                            AlignY::Center,
                        );
                    }
                }
                "assets" => {
                    let row_h = 20.0;
                    for (a_idx, asset_name) in demo.assets.iter().enumerate() {
                        let y = body_r.origin.y + 4.0 + a_idx as f32 * row_h;
                        if y + row_h > body_r.max().y - 2.0 {
                            break;
                        }
                        ctx.canvas.text(
                            asset_name,
                            Rect::new(
                                body_r.origin.x + 16.0,
                                y,
                                (body_r.width() - 32.0).max(40.0),
                                row_h - 2.0,
                            ),
                            12.0,
                            palette.text,
                            AlignX::Start,
                            AlignY::Center,
                        );
                    }
                }
                _ => {
                    let summary = format!(
                        "Pinned (collapsible=false) · {} panels · overflow: {}",
                        ordered.len(),
                        if plan.overflows_viewport {
                            "scroll"
                        } else {
                            "fit"
                        }
                    );
                    ctx.canvas.text(
                        &summary,
                        Rect::new(
                            body_r.origin.x + 14.0,
                            body_r.origin.y + 4.0,
                            (body_r.width() - 28.0).max(40.0),
                            (body_r.height() - 8.0).max(16.0),
                        ),
                        12.0,
                        palette.text_muted,
                        AlignX::Start,
                        AlignY::Center,
                    );
                }
            }
        }

        cursor_y += panel_h + gap;
    }

    // 拖拽中顶层插入指示线（2px Token::ACCENT）与紧凑幽灵条预览。
    if demo.stack.drag.is_dragging() {
        if let Some(target) = active_drop {
            if let Some((_, target_r)) = rects_out.iter().find(|(id, _)| id == &target.target_id) {
                let line_y = match target.placement {
                    DropPlacement::Before | DropPlacement::IntoGroup => target_r.origin.y - 1.0,
                    DropPlacement::After => target_r.max().y - 1.0,
                };
                let line_r = Rect::new(stack_x + 4.0, line_y, stack_w - 8.0, 2.0);
                let mut line_out = unbound_widgets::WidgetOutput::default();
                line_out
                    .primitives
                    .push(unbound_widgets::primitive::surface(
                        line_r,
                        0.0,
                        Token::ACCENT,
                        900,
                    ));
                ctx.canvas.control_output(0, &line_out);
            }
        }
        if let Some(src_id) = dragging_source.as_deref() {
            let ptr = demo.stack.drag.current_pointer();
            let src_title = ordered
                .iter()
                .find(|it| it.id == src_id)
                .map_or(src_id, |it| it.title.as_str());
            let ghost_r = Rect::new(
                (ptr.x - 92.0).clamp(stage.origin.x + 6.0, stage.max().x - 190.0),
                (ptr.y - 14.0).clamp(stage.origin.y + 6.0, stage.max().y - 34.0),
                184.0,
                28.0,
            );
            ctx.canvas
                .rect(ghost_r, 4.0, palette.overlay_bg, palette.primary, 1.2, 12.0);
            ctx.canvas.text(
                src_title,
                Rect::new(
                    ghost_r.origin.x + 10.0,
                    ghost_r.origin.y,
                    ghost_r.width() - 20.0,
                    ghost_r.height(),
                ),
                12.0,
                palette.text,
                AlignX::Start,
                AlignY::Center,
            );
        }
    }

    *demo.panel_rects.borrow_mut() = rects_out;
}
