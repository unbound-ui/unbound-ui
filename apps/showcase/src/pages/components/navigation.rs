//! `navigation` 分类组件的真实交互示例、专属旋钮与 API 代码片段。
//! lang-allow: bilingual showcase labels and widget API snippets

use crate::demo_i18n::DemoLocaleExt as _;
use accesskit::Role;
use unbound_app::{ContentPageSpec, ContentTransitionHostDesc, MountPolicy};
use unbound_icons::{FluentIcon, IconSource};
use unbound_math::Rect;
use unbound_widgets::address_bar::{
    ADDRESS_BAR_HEIGHT, AddressBarChromeStyle, AddressBarDesc, AddressBarState,
    AddressBarTextVisual, compute_layout, compute_text_edit_visual, emit_address_bar_with_visual,
};
use unbound_widgets::breadcrumb::{
    BreadcrumbDesc, BreadcrumbState, BreadcrumbTokens, Crumb, emit_crumb, emit_crumb_ellipsis,
    emit_crumb_separator,
};
use unbound_widgets::frame::{
    FrameDesc, NavigationTransitionInfo, TransitionMode, emit_frame_with_shaper,
};
use unbound_widgets::navigation_view::{
    NAVIGATION_VIEW_OPEN_PANE_LENGTH, NAVIGATION_VIEW_PANE_TOGGLE_ID,
    NavigationViewBackButtonVisible, NavigationViewDesc, NavigationViewItem,
    NavigationViewMenuItem, NavigationViewPaneDisplayMode, NavigationViewState,
    emit_navigation_view, navigation_view_row_node,
};
use unbound_widgets::pagination::{PaginationDesc, PaginationStyle, emit_pagination};
use unbound_widgets::pivot::{PIVOT_HEIGHT, PivotDesc, emit_pivot_item};
use unbound_widgets::segmented::{
    SegmentedDesc, SegmentedTokens, emit_segmented_frame, emit_segmented_segment,
};
use unbound_widgets::step_bar_wizard::{StepBarWizardDesc, emit_step_bar_wizard_with_shaper};
use unbound_widgets::tab_strip_actions::TabStripAction;
use unbound_widgets::tabs::{
    TabViewStyle, TabWidthMode, TabsDesc, TabsState, emit_tabs_with_action_control_states,
    tab_add_dropdown_node, tab_add_node, tab_close_node, tab_item_node, tab_trailing_action_node,
};
use unbound_widgets::text_input::TextEditState;
use unbound_widgets::title_bar_widget::{TitleBarWidgetDesc, emit_title_bar_widget_with_shaper};
use unbound_widgets::{
    ControlState, HoverPreviewTarget, Placement, PointerPhase, TabHoverPreviewCardDesc,
    TabPreviewMedia, WidgetCatalogId, WidgetIcon, WidgetOutput, emit_tab_hover_preview_card,
};

use crate::canvas::{AlignX, AlignY};
use crate::pages::{DemoCtx, KnobSpec};
use crate::standalone_demo::StandaloneDemoKind;
use crate::state::COMPONENT_PART_LAUNCH_DEMO_BASE;
use crate::widgets::{self, ButtonVariant};

const KNOBS_NAVIGATION_VIEW: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("PaneMode", &["Left", "Top", "Compact", "Minimal"], 0),
    KnobSpec::toggle("Settings", true),
    KnobSpec::toggle("Search", false),
    KnobSpec::toggle("BackButton", false),
    KnobSpec::segmented("Transition", &["SingleEnter", "DualSlide", "CrossFade"], 0),
    KnobSpec::segmented("MountPolicy", &["LazyKeepAlive", "Eager", "LazyUnmount"], 0),
];

const KNOBS_TAB_VIEW: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Style", &["Standard", "ShellChrome"], 0),
    KnobSpec::segmented("WidthMode", &["Fixed", "Adaptive"], 0),
    KnobSpec::toggle("Closable", true),
    KnobSpec::toggle("Addable", true),
    KnobSpec::segmented("Transition", &["SingleEnter", "DualSlide", "CrossFade"], 0),
    KnobSpec::segmented("MountPolicy", &["LazyKeepAlive", "Eager", "LazyUnmount"], 0),
    KnobSpec::toggle("HoverPreview", true),
    KnobSpec::toggle("ShellBottomLine", false),
    KnobSpec::toggle("StripActions", true),
];

const KNOBS_PIVOT: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::slider("Gap", 0.0, 24.0, 4.0, 12.0, "px"),
    KnobSpec::slider("Indicator", 1.0, 5.0, 1.0, 2.0, "px"),
];

const KNOBS_BREADCRUMB_BAR: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::slider("Gap", 2.0, 16.0, 2.0, 6.0, "px"),
    KnobSpec::toggle("CompactWidth", false),
];

const KNOBS_SELECTOR_BAR: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("DisableLast", false),
    KnobSpec::toggle("Compact", false),
];

const KNOBS_PIPS_PAGER: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Style", &["Numbers", "Dots"], 0),
    KnobSpec::segmented("TotalPages", &["5", "12", "24"], 1),
];

const KNOBS_ADDRESS_BAR: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("Chrome", &["Pill", "Outlined"], 0),
    KnobSpec::toggle("NavButtons", true),
    KnobSpec::toggle("Refresh", true),
    KnobSpec::toggle("Search", false),
];

const KNOBS_FRAME: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("CanGoBack", true),
    KnobSpec::segmented("Page", &["Home", "Details", "Settings"], 0),
];

const KNOBS_TITLE_BAR: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::toggle("ShowSubtitle", true),
    KnobSpec::segmented("TitlePreset", &["Unbound App", "Document 1", "Settings"], 0),
];

const KNOBS_STEP_BAR_WIZARD: &[KnobSpec] = &[
    KnobSpec::toggle("Disabled", false),
    KnobSpec::segmented("ActiveStep", &["Step 1", "Step 2", "Step 3", "Step 4"], 1),
    KnobSpec::segmented("Steps", &["3 Steps", "4 Steps"], 0),
];

/// 返回该分类下各组件的专属属性旋钮；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn knobs_for(id: WidgetCatalogId) -> Option<&'static [KnobSpec]> {
    match id {
        WidgetCatalogId::NavigationView => Some(KNOBS_NAVIGATION_VIEW),
        WidgetCatalogId::TabView => Some(KNOBS_TAB_VIEW),
        WidgetCatalogId::Pivot => Some(KNOBS_PIVOT),
        WidgetCatalogId::BreadcrumbBar => Some(KNOBS_BREADCRUMB_BAR),
        WidgetCatalogId::SelectorBar => Some(KNOBS_SELECTOR_BAR),
        WidgetCatalogId::PipsPager => Some(KNOBS_PIPS_PAGER),
        WidgetCatalogId::AddressBar => Some(KNOBS_ADDRESS_BAR),
        WidgetCatalogId::Frame => Some(KNOBS_FRAME),
        WidgetCatalogId::TitleBar => Some(KNOBS_TITLE_BAR),
        WidgetCatalogId::StepBarWizard => Some(KNOBS_STEP_BAR_WIZARD),
        _ => None,
    }
}

/// 返回该分类下各组件的真实 API 示例代码；未覆盖时返回 `None` 走默认回退。
#[must_use]
pub const fn code_for(id: WidgetCatalogId) -> Option<&'static str> {
    match id {
        WidgetCatalogId::NavigationView => Some(
            "let host = ContentTransitionHostDesc::navigation(pages, active_id, pane_mode)\n    .with_default_mount_policy(MountPolicy::lazy_keep_alive(Some(4)));\nview.content_transition_host(host_key, host, |ui, page_id| render_page(ui, page_id));",
        ),
        WidgetCatalogId::TabView => Some(
            "let desc = TabsDesc::new(rect, &[\"One\", \"Two\"])\n    .with_style(TabViewStyle::ShellChrome)\n    .with_trailing_actions(vec![\n        TabStripAction::new_tab(),\n        TabStripAction::Separator,\n        TabStripAction::tab_list_dropdown(\"New tab options\"),\n        TabStripAction::icon_button(1, WidgetIcon::fluent(FluentIcon::PanelLeft), \"Split view\"),\n    ]);\nview.tabs(tabs_key, desc);",
        ),
        WidgetCatalogId::Pivot => Some(
            "let desc = PivotDesc::new(rect, &[\"Overview\", \"Activity\", \"Settings\"])\n    .with_gap(12.0)\n    .with_selected(0);\nemit_pivot_item(item_node, &desc, idx, item_state, &quads);",
        ),
        WidgetCatalogId::BreadcrumbBar => Some(
            "let desc = BreadcrumbDesc::new(rect, vec![Crumb::new(1, \"Root\"), Crumb::new(2, \"src\"), Crumb::new(3, \"main.rs\")]);\nlet slots = desc.layout(&[44.0, 36.0, 68.0]);",
        ),
        WidgetCatalogId::SelectorBar => Some(
            "let desc = SegmentedDesc::new(rect, &[\"One\", \"Two\", \"Three\"])\n    .with_selected(0)\n    .with_disabled(2, false);\nemit_segmented_frame(&desc, SegmentedTokens::standard());",
        ),
        WidgetCatalogId::PipsPager => Some(
            "let desc = PaginationDesc::new(rect, 12, 1).with_style(PaginationStyle::Numbers);\nemit_pagination(node, &desc, state, &glyphs);",
        ),
        WidgetCatalogId::AddressBar => Some(
            "let desc = AddressBarDesc::new(rect, vec![\"Workspace\".into(), \"Assets\".into(), \"Shaders\".into(), \"PBR\".into()])\n    .with_chrome_style(AddressBarChromeStyle::BorderlessPill)\n    .with_nav_state(can_go_back, can_go_forward, can_go_up);\nemit_address_bar_with_visual(node, &desc, &ab_state, control, &glyphs, &placeholder, &visual);",
        ),
        WidgetCatalogId::Frame => Some(
            "let desc = FrameDesc::new(rect, \"Home Page\", \"Navigation Frame Content\")\n    .with_can_go_back(true);\nemit_frame_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::TitleBar => Some(
            "let desc = TitleBarWidgetDesc::new(rect, \"Unbound App\", \"Preview\");\nemit_title_bar_widget_with_shaper(node, &desc, state, shape);",
        ),
        WidgetCatalogId::StepBarWizard => Some(
            "let desc = StepBarWizardDesc::new(rect, vec![\"Info\".into(), \"Config\".into(), \"Done\".into()], 1)\n    .with_content_text(\"Configure step options\");\nemit_step_bar_wizard_with_shaper(node, &desc, state, shape);",
        ),
        _ => None,
    }
}

/// 绘制组件卡片标题与状态摘要，并返回舞台矩形、主节点 ID 与基础控件状态。
fn begin_stage(
    ctx: &mut DemoCtx<'_, '_>,
    id: WidgetCatalogId,
    status: Option<&str>,
) -> (Rect, u64, ControlState) {
    let rect = ctx.rect;
    let palette = *ctx.canvas.palette;
    let title_text = match status {
        Some(summary) if !summary.is_empty() => format!("{} • {summary}", id.module_name()),
        _ => id.module_name().to_owned(),
    };

    ctx.canvas.text_elided(
        &title_text,
        Rect::new(
            rect.origin.x + 16.0,
            rect.origin.y + 12.0,
            (rect.size.x - 32.0).max(40.0),
            18.0,
        ),
        12.0,
        palette.text_muted,
        AlignX::Start,
        AlignY::Top,
    );

    let pad_x = 24.0_f32;
    let stage = Rect::new(
        rect.origin.x + pad_x,
        rect.origin.y + 42.0,
        (rect.size.x - pad_x * 2.0).max(40.0),
        (rect.size.y - 66.0).max(40.0),
    );
    ctx.state.sandbox.set_stage_rect(id, stage);

    let node = ctx.part(1);
    let mut state = ctx.canvas.control_state(node, false, false);
    if ctx.knob_on(0) {
        state.disabled = true;
        state.phase = PointerPhase::Idle;
    }
    (stage, node, state)
}

/// 将分段旋钮的浮点索引安全转换为 `usize`。
fn knob_index(ctx: &DemoCtx<'_, '_>, index: usize) -> usize {
    ctx.knob(index).round().max(0.0) as usize
}

/// 将转场旋钮索引映射为 [`TransitionMode`] 及可读标签。
fn transition_mode_from_knob(index: usize) -> (TransitionMode, &'static str) {
    match index {
        1 => (TransitionMode::DualSlide, "DualSlide"),
        2 => (TransitionMode::CrossFade, "CrossFade"),
        _ => (TransitionMode::SingleEnter, "SingleEnter"),
    }
}

/// 将挂载策略旋钮索引映射为 [`MountPolicy`] 及可读标签。
fn mount_policy_from_knob(index: usize) -> (MountPolicy, &'static str) {
    match index {
        1 => (MountPolicy::Eager, "Eager"),
        2 => (MountPolicy::LazyUnmount, "LazyUnmount"),
        _ => (MountPolicy::lazy_keep_alive(Some(4)), "LazyKeepAlive(4)"),
    }
}

/// 返回转场方向枚举的简洁英文标识。
const fn transition_info_label(info: NavigationTransitionInfo) -> &'static str {
    match info {
        NavigationTransitionInfo::SlideFromRight => "SlideFromRight",
        NavigationTransitionInfo::SlideFromLeft => "SlideFromLeft",
        NavigationTransitionInfo::SlideFromBottom => "SlideFromBottom",
        NavigationTransitionInfo::SlideFromTop => "SlideFromTop",
        NavigationTransitionInfo::DrillIn => "DrillIn",
        NavigationTransitionInfo::DrillOut => "DrillOut",
        NavigationTransitionInfo::Entrance => "Entrance",
        NavigationTransitionInfo::Suppress => "Suppress",
    }
}

/// 在舞台下方绘制结构化内容或状态预览卡片，充分利用扩容后的舞台高度。
fn draw_detail_card(
    ctx: &mut DemoCtx<'_, '_>,
    rect: Rect,
    title: &str,
    subtitle: &str,
    rows: &[(&str, &str)],
    footer: Option<&str>,
) {
    if rect.size.x < 120.0 || rect.size.y < 52.0 {
        return;
    }
    let palette = *ctx.canvas.palette;
    ctx.canvas
        .rect(rect, 4.0, palette.surface, palette.border, 1.0, 0.0);

    let pad = 14.0_f32;
    let inner_x = rect.origin.x + pad;
    let inner_w = (rect.size.x - pad * 2.0).max(40.0);
    let mut cursor_y = rect.origin.y + 12.0;

    ctx.canvas.text_elided(
        title,
        Rect::new(inner_x, cursor_y, inner_w, 18.0),
        13.0,
        palette.text,
        AlignX::Start,
        AlignY::Center,
    );
    cursor_y += 20.0;

    if cursor_y + 16.0 <= rect.max().y - 10.0 && !subtitle.is_empty() {
        ctx.canvas.text_elided(
            subtitle,
            Rect::new(inner_x, cursor_y, inner_w, 16.0),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
        cursor_y += 22.0;
    }

    let footer_reserve = if footer.is_some() { 26.0 } else { 10.0 };
    if !rows.is_empty() && cursor_y + 22.0 <= rect.max().y - footer_reserve {
        ctx.canvas.divider(inner_x, cursor_y, inner_w);
        cursor_y += 10.0;
        let label_w = (inner_w * 0.42).min(180.0);
        let value_x = inner_x + label_w + 8.0;
        let value_w = (inner_w - label_w - 8.0).max(40.0);
        for &(label, value) in rows {
            if cursor_y + 18.0 > rect.max().y - footer_reserve {
                break;
            }
            ctx.canvas.text_elided(
                label,
                Rect::new(inner_x, cursor_y, label_w, 18.0),
                12.0,
                palette.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
            ctx.canvas.text_elided(
                value,
                Rect::new(value_x, cursor_y, value_w, 18.0),
                12.0,
                palette.text,
                AlignX::End,
                AlignY::Center,
            );
            cursor_y += 22.0;
        }
    }

    if let Some(tip) = footer {
        let foot_y = rect.max().y - 24.0;
        if foot_y >= cursor_y - 2.0 {
            ctx.canvas.text_elided(
                tip,
                Rect::new(inner_x, foot_y, inner_w, 16.0),
                12.0,
                palette.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
        }
    }
}

/// 渲染该分类下组件的真实交互舞台；已处理返回 `true`，否则返回 `false` 走默认回退。
pub fn render(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) -> bool {
    match id {
        WidgetCatalogId::NavigationView => {
            render_navigation_view(ctx, id);
            true
        }
        WidgetCatalogId::TabView => {
            render_tab_view(ctx, id);
            true
        }
        WidgetCatalogId::Pivot => {
            render_pivot(ctx, id);
            true
        }
        WidgetCatalogId::BreadcrumbBar => {
            render_breadcrumb_bar(ctx, id);
            true
        }
        WidgetCatalogId::SelectorBar => {
            render_selector_bar(ctx, id);
            true
        }
        WidgetCatalogId::PipsPager => {
            render_pips_pager(ctx, id);
            true
        }
        WidgetCatalogId::AddressBar => {
            render_address_bar(ctx, id);
            true
        }
        WidgetCatalogId::Frame => {
            render_frame(ctx, id);
            true
        }
        WidgetCatalogId::TitleBar => {
            render_title_bar(ctx, id);
            true
        }
        WidgetCatalogId::StepBarWizard => {
            render_step_bar_wizard(ctx, id);
            true
        }
        _ => false,
    }
}

fn render_navigation_view(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) {
    let selected_idx = ctx.state.sandbox.get_selected(id);
    let demo_ids = [1u64, 2, 3, 9];
    let page_idx = selected_idx % demo_ids.len();
    let selected_item_id = demo_ids[page_idx];

    let (pane_mode, mode_label) = match knob_index(ctx, 1) {
        1 => (NavigationViewPaneDisplayMode::Top, "Top"),
        2 => (NavigationViewPaneDisplayMode::LeftCompact, "Compact"),
        3 => (NavigationViewPaneDisplayMode::LeftMinimal, "Minimal"),
        _ => (NavigationViewPaneDisplayMode::Left, "Left"),
    };
    let page_names = ["Home", "Sessions", "Analytics", "Account"];
    let status = format!("{} · {mode_label}", page_names[page_idx]);
    let (stage, node, state) = begin_stage(ctx, id, Some(&status));

    let toggle_part = ctx.part(200);
    let hovered_item = if ctx.canvas.hovered(toggle_part) {
        Some(NAVIGATION_VIEW_PANE_TOGGLE_ID)
    } else {
        demo_ids
            .iter()
            .enumerate()
            .find(|(idx, _)| ctx.canvas.hovered(ctx.part(10 + *idx as u16)))
            .map(|(_, &item_id)| item_id)
    };

    let settings_visible = ctx.knob_on(2);
    let show_search = ctx.knob_on(3);
    let show_back = ctx.knob_on(4);
    let (transition_mode, transition_label) = transition_mode_from_knob(knob_index(ctx, 5));
    let (mount_policy, mount_label) = mount_policy_from_knob(knob_index(ctx, 6));

    let mut desc = NavigationViewDesc::new(
        stage,
        vec![
            NavigationViewMenuItem::header("Workspace"),
            NavigationViewMenuItem::item(
                NavigationViewItem::new(1, "Home").with_icon(FluentIcon::Grid),
            ),
            NavigationViewMenuItem::item(
                NavigationViewItem::new(2, "Sessions")
                    .with_icon(FluentIcon::Bolt)
                    .with_info_badge("3"),
            ),
            NavigationViewMenuItem::separator(),
            NavigationViewMenuItem::item(
                NavigationViewItem::new(3, "Analytics").with_icon(FluentIcon::Chart),
            ),
        ],
    )
    .pane_display_mode(pane_mode)
    .open_pane_length(stage.size.x.clamp(180.0, NAVIGATION_VIEW_OPEN_PANE_LENGTH))
    .is_settings_visible(settings_visible)
    .is_back_button_visible(if show_back {
        NavigationViewBackButtonVisible::Visible
    } else {
        NavigationViewBackButtonVisible::Collapsed
    })
    .is_back_enabled(show_back)
    .selected_item(Some(selected_item_id))
    .hovered_item(hovered_item)
    .footer_menu_items(vec![NavigationViewMenuItem::item(
        NavigationViewItem::new(9, "Account").with_icon(FluentIcon::Sliders),
    )])
    .label("Component gallery NavigationView");

    if show_search {
        desc = desc.with_auto_suggest_box("Search menu...");
    }

    let mut nav_state = NavigationViewState::from_desc(&desc);
    nav_state.is_pane_open = ctx.state.sandbox.nav_demo_pane_open;
    nav_state.set_animations_enabled(false, &desc);
    let mut text_ctx = ctx.canvas.text_ctx(1);
    let mut nav_out = emit_navigation_view(node, &desc, state, &nav_state, &mut text_ctx);
    let toggle_raw = navigation_view_row_node(node, NAVIGATION_VIEW_PANE_TOGGLE_ID);
    for hit in &mut nav_out.output.sub_hits {
        if hit.node == toggle_raw {
            hit.node = toggle_part;
            continue;
        }
        for (idx, &item_id) in demo_ids.iter().enumerate() {
            if hit.node == navigation_view_row_node(node, item_id) {
                hit.node = ctx.part(10 + idx as u16);
                break;
            }
        }
    }
    ctx.canvas.widget_output(id, node, &nav_out.output);

    // 构造真实内容切换宿主描述符，按 Top / Left 窗格模式推导方向并展示保活策略。
    let prev_item_id = if page_idx > 0 {
        Some(demo_ids[page_idx - 1])
    } else {
        None
    };
    let inferred_dir = desc.infer_transition(prev_item_id, selected_item_id);
    let host_pages: Vec<ContentPageSpec> = demo_ids
        .iter()
        .map(|&pid| ContentPageSpec::new(pid))
        .collect();
    let host_desc = ContentTransitionHostDesc::navigation(host_pages, selected_item_id, pane_mode)
        .with_transition_mode(transition_mode)
        .with_default_mount_policy(mount_policy);
    let axis_label = match host_desc.axis {
        unbound_widgets::frame::NavigationAxis::Horizontal => "Horizontal",
        unbound_widgets::frame::NavigationAxis::Vertical => "Vertical",
        unbound_widgets::frame::NavigationAxis::Hierarchical => "Hierarchical",
    };
    let dir_summary = format!("{} ({axis_label})", transition_info_label(inferred_dir));

    // 在非覆盖遮挡状态下，于主内容区渲染当前选中导航项对应的真实内容卡片。
    let overlay_blocking = nav_out.layout.is_overlay && nav_state.is_pane_open;
    let content_r = nav_out.layout.content_inner_rect;
    if !overlay_blocking && content_r.size.x >= 140.0 && content_r.size.y >= 72.0 {
        let locale = ctx.state.locale;
        let (title, subtitle): (&str, &str) = match page_idx {
            1 => (
                locale.demo_pick("Active Sessions", "活跃会话"),
                locale.demo_pick(
                    "3 active GPU render sessions connected to this workspace.",
                    "当前工作区已连接 3 个活跃 GPU 渲染会话。",
                ),
            ),
            2 => (
                locale.demo_pick("Analytics Overview", "分析概览"),
                locale.demo_pick(
                    "Layout, text shaping, and draw call metrics from the last build.",
                    "来自最近一次构建的布局、文本塑形与绘制调用指标。",
                ),
            ),
            3 => (
                locale.demo_pick("Account & Profile", "账户与偏好"),
                locale.demo_pick(
                    "Manage workspace sync, theme presets, and accessibility options.",
                    "管理工作区同步、主题预设与无障碍选项。",
                ),
            ),
            _ => (
                locale.demo_pick("Workspace Home", "工作区主页"),
                locale.demo_pick(
                    "Select items in the navigation pane or switch Top / Left pane modes.",
                    "点击导航栏切换页面，或切换 Top / Left 窗格模式观察方向自适应转场。",
                ),
            ),
        };
        let rows = [
            ("Pane Mode", mode_label),
            ("Transition", transition_label),
            ("Inferred Direction", dir_summary.as_str()),
            ("MountPolicy", mount_label),
        ];
        draw_detail_card(ctx, content_r, title, subtitle, &rows, None);
    }
}

/// 计算 `TabView` 演示页标签标题对应的托管快照缓存键（供 `navigation.rs` 与 `shell.rs` 共用）。
#[must_use]
pub(crate) fn tab_hover_preview_cache_key(tab_title: &str) -> unbound_app::SnapshotCacheKey {
    let mut h: u64 = 0x5348_5441_4200_0000 ^ 0xcbf2_9ce4_8422_2325;
    for &b in tab_title.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    }
    unbound_app::SnapshotCacheKey::new(h)
}

fn render_tab_view(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) {
    let selected_idx = ctx.state.sandbox.get_selected(id);
    let titles: Vec<String> = ctx.state.sandbox.tab_view_tabs.clone();
    let title_refs: Vec<&str> = titles.iter().map(String::as_str).collect();
    let count = title_refs.len().max(1);
    let active = selected_idx.min(count - 1);
    let active_title = title_refs.get(active).copied().unwrap_or("Tab");
    let status = format!(
        "{active_title} · {count} {}",
        ctx.state.locale.demo_pick("tabs", "个标签")
    );
    let (stage, node, state) = begin_stage(ctx, id, Some(&status));

    let style = match knob_index(ctx, 1) {
        1 => TabViewStyle::ShellChrome,
        _ => TabViewStyle::Standard,
    };
    let width_mode = match knob_index(ctx, 2) {
        1 => TabWidthMode::adaptive_default(),
        _ => TabWidthMode::Fixed,
    };
    const SHOWCASE_SPLIT_ACTION_ID: u64 = 1;

    let closable = ctx.knob_on(3);
    let addable = ctx.knob_on(4);
    let (transition_mode, transition_label) = transition_mode_from_knob(knob_index(ctx, 5));
    let (mount_policy, mount_label) = mount_policy_from_knob(knob_index(ctx, 6));
    let shell_bottom_divider = ctx.knob_on(8);
    let show_strip_actions = ctx.knob_on(9);

    let bar_h = stage.size.y.min(36.0);
    let mut desc = TabsDesc::new(
        Rect::new(stage.origin.x, stage.origin.y, stage.size.x, bar_h),
        &title_refs,
    )
    .with_style(style)
    .with_shell_bottom_divider(shell_bottom_divider)
    .with_width_mode(width_mode)
    .with_addable(addable);
    desc.closable = closable;
    if addable && show_strip_actions {
        desc = desc.with_trailing_actions(vec![
            TabStripAction::new_tab(),
            TabStripAction::Separator,
            TabStripAction::tab_list_dropdown("New tab options"),
            TabStripAction::icon_button(
                SHOWCASE_SPLIT_ACTION_ID,
                WidgetIcon::fluent(FluentIcon::PanelLeft),
                "Split view",
            ),
        ]);
    }

    let tabs_state = TabsState::new(active);
    let tab_states: Vec<_> = (0..desc.count())
        .map(|idx| {
            ctx.canvas
                .control_state(ctx.part(10 + idx as u16), state.disabled, idx == active)
        })
        .collect();
    let close_states: Vec<_> = (0..desc.count())
        .map(|idx| {
            ctx.canvas
                .control_state(ctx.part(100 + idx as u16), state.disabled, false)
        })
        .collect();
    let add_raw = tab_add_node(node);
    let dropdown_raw = tab_add_dropdown_node(node);
    let split_raw = tab_trailing_action_node(node, SHOWCASE_SPLIT_ACTION_ID);
    let add_part = ctx.part(200);
    let dropdown_part = ctx.part(201);
    let split_part = ctx.part(202);
    let add_state = ctx.canvas.control_state(add_part, state.disabled, false);
    let dropdown_state = ctx
        .canvas
        .control_state(dropdown_part, state.disabled, false);
    let split_state = ctx.canvas.control_state(split_part, state.disabled, false);

    let mut text_ctx = ctx.canvas.text_ctx(1);
    let mut out = emit_tabs_with_action_control_states(
        node,
        &desc,
        &tabs_state,
        &mut text_ctx,
        |idx| tab_states[idx],
        |idx| close_states[idx],
        |action_key| {
            if action_key == add_raw {
                add_state
            } else if action_key == dropdown_raw {
                dropdown_state
            } else if action_key == split_raw {
                split_state
            } else {
                ControlState::default()
            }
        },
    );

    // 将内部子节点键映射为稳定的 `Target::Demo` 部件号，供 hover 与点击路由。
    for hit in &mut out.sub_hits {
        if hit.node == add_raw {
            hit.node = add_part;
            continue;
        }
        if hit.node == dropdown_raw {
            hit.node = dropdown_part;
            continue;
        }
        if hit.node == split_raw {
            hit.node = split_part;
            continue;
        }
        for idx in 0..desc.count() {
            if hit.node == tab_item_node(node, idx) {
                hit.node = ctx.part(10 + idx as u16);
                break;
            }
            if hit.node == tab_close_node(node, idx) {
                hit.node = ctx.part(100 + idx as u16);
                break;
            }
        }
    }
    ctx.canvas.widget_output(id, node, &out);

    let content_y = stage.origin.y + bar_h + 10.0;
    let content_h = (stage.max().y - content_y).max(0.0);
    let content_r = Rect::new(stage.origin.x, content_y, stage.size.x, content_h);
    let locale = ctx.state.locale;
    let tab_num = format!("{} / {}", active + 1, count);
    let style_str = if style == TabViewStyle::ShellChrome {
        "ShellChrome"
    } else {
        "Standard"
    };
    let (card_title, card_sub) = match active_title {
        "One" => (
            locale.demo_pick("Tab One — Dashboard", "标签 One — 概览面板"),
            locale.demo_pick(
                "Primary workspace summary with pinned metrics and quick actions.",
                "主工作区概览，展示关键指标与常用快捷操作。",
            ),
        ),
        "Two" => (
            locale.demo_pick("Tab Two — Activity Log", "标签 Two — 活动日志"),
            locale.demo_pick(
                "Chronological stream of build events, warnings, and shader reloads.",
                "按时间顺序展示构建事件、告警与着色器热重载记录。",
            ),
        ),
        "Three" => (
            locale.demo_pick("Tab Three — Configuration", "标签 Three — 项目配置"),
            locale.demo_pick(
                "Workspace flags, feature toggles, and target backend overrides.",
                "工作区开关、特性标记与目标后端覆盖项。",
            ),
        ),
        _ => (
            locale.demo_pick("Dynamic Tab Document", "动态新建标签页"),
            locale.demo_pick(
                "Newly added tab created interactively via the + button.",
                "通过 + 按钮动态创建的交互标签页。",
            ),
        ),
    };
    let tip = locale.demo_pick(
        "Tip: Hover a tab (400ms) for live preview · Slide across tabs for 0ms switch · Click + / × to add or close",
        "提示：悬停标签 400ms 查看实时预览卡 · 同组滑动零延迟切换 · 点击 + / × 新增或关闭标签",
    );
    let prev_tab = active.checked_sub(1);
    let inferred_dir = desc.infer_transition(prev_tab, active);
    let tab_pages: Vec<ContentPageSpec> = (0..count)
        .map(|idx| ContentPageSpec::new(idx as u64 + 1))
        .collect();
    let host_desc = ContentTransitionHostDesc::tabs(tab_pages, active as u64 + 1)
        .with_transition_mode(transition_mode)
        .with_default_mount_policy(mount_policy);
    let effective_policy_mode = if host_desc.default_mount_policy.keeps_alive() {
        mount_label
    } else if host_desc.default_mount_policy.is_lazy() {
        "LazyUnmount"
    } else {
        "Eager"
    };
    let transition_summary = format!(
        "{transition_label} · {}",
        transition_info_label(inferred_dir)
    );
    draw_detail_card(
        ctx,
        content_r,
        card_title,
        card_sub,
        &[
            (locale.demo_pick("Active Tab", "当前标签"), active_title),
            (locale.demo_pick("Position", "位置"), &tab_num),
            (locale.demo_pick("Chrome Style", "外观样式"), style_str),
            (
                locale.demo_pick("Transition", "转场模式"),
                &transition_summary,
            ),
            (
                locale.demo_pick("MountPolicy", "保活策略"),
                effective_policy_mode,
            ),
        ],
        Some(tip),
    );

    // 真实活内容标签悬停预览交互闭环（ADR-0133）：
    // 注册每个标签主节点及关闭按钮子节点，确保移至 × 按钮不闪烁、移入预览卡保活。
    let hover_preview_enabled = ctx.knob_on(7) && !state.disabled;
    let card_node = ctx.part(250);
    ctx.state
        .sandbox
        .tab_hover_preview_enabled
        .set(hover_preview_enabled);
    ctx.state
        .sandbox
        .tab_hover_preview_card_node
        .set(Some(card_node));
    {
        let mut targets = ctx.state.sandbox.tab_hover_preview_targets.borrow_mut();
        targets.clear();
        for idx in 0..desc.count() {
            let tab_part = ctx.part(10 + idx as u16);
            let close_part = ctx.part(100 + idx as u16);
            targets.push(
                HoverPreviewTarget::new(node, idx as u64, tab_part).with_owned_node(close_part),
            );
        }
    }

    if hover_preview_enabled {
        let active_preview = ctx.state.sandbox.tab_hover_preview.borrow().active_tab();
        let hovering_active_tab =
            active_preview.is_some_and(|(g, tid)| g == node && tid as usize == active);
        if content_r.size.x >= 1.0 && content_r.size.y >= 1.0 {
            let active_key = tab_hover_preview_cache_key(active_title);
            let target = unbound_app::ActivePreviewCaptureTarget::new(
                active_key,
                [
                    content_r.origin.x,
                    content_r.origin.y,
                    content_r.size.x,
                    content_r.size.y,
                ],
            )
            .with_hovering_active_tab(hovering_active_tab);
            ctx.state
                .sandbox
                .tab_hover_preview_capture_target
                .set(Some(target));
        } else {
            ctx.state.sandbox.tab_hover_preview_capture_target.set(None);
        }

        if let Some((group_id, tab_id)) = active_preview {
            let preview_idx = tab_id as usize;
            if group_id == node && preview_idx < desc.count() {
                let preview_title = title_refs.get(preview_idx).copied().unwrap_or("Tab");
                let preview_key = tab_hover_preview_cache_key(preview_title);
                ctx.state
                    .sandbox
                    .tab_hover_preview_hovered_key
                    .set(Some(preview_key));
                let resolved_media = ctx.state.sandbox.tab_hover_preview_media.get();
                let (live_title, live_summary, live_icon) = match preview_title {
                    "One" => (
                        locale.demo_pick("Tab One — Dashboard", "标签 One — 概览面板"),
                        locale.demo_pick(
                            "Primary workspace summary with pinned metrics and quick actions.",
                            "主工作区概览，展示关键指标与常用快捷操作。",
                        ),
                        FluentIcon::Grid,
                    ),
                    "Two" => (
                        locale.demo_pick("Tab Two — Activity Log", "标签 Two — 活动日志"),
                        locale.demo_pick(
                            "Chronological stream of build events, warnings, and shader reloads.",
                            "按时间顺序展示构建事件、告警与着色器热重载记录。",
                        ),
                        FluentIcon::Bolt,
                    ),
                    "Three" => (
                        locale.demo_pick("Tab Three — Configuration", "标签 Three — 项目配置"),
                        locale.demo_pick(
                            "Workspace flags, feature toggles, and target backend overrides.",
                            "工作区开关、特性标记与目标后端覆盖项。",
                        ),
                        FluentIcon::Sliders,
                    ),
                    _ => (
                        locale.demo_pick("Dynamic Tab Document", "动态新建标签页"),
                        locale.demo_pick(
                            "Live interactive tab created via the + button.",
                            "通过 + 按钮动态创建的真实交互标签页。",
                        ),
                        FluentIcon::Documents,
                    ),
                };
                let badge = match resolved_media {
                    TabPreviewMedia::WarmSnapshot { .. } => {
                        if preview_idx == active {
                            locale.demo_pick("Live", "实时预览")
                        } else {
                            locale.demo_pick("Cached", "热快照")
                        }
                    }
                    TabPreviewMedia::StaticSdrTexture { .. } => locale.demo_pick("SDR", "静态预览"),
                    TabPreviewMedia::MetadataFallback => {
                        if preview_idx == active {
                            locale.demo_pick("Active", "当前激活")
                        } else {
                            locale.demo_pick("Metadata", "元数据卡")
                        }
                    }
                };
                let anchor_rect = desc.tab_rect(preview_idx, 0.0);
                let anchor_part = ctx.part(10 + preview_idx as u16);
                let card_desc =
                    TabHoverPreviewCardDesc::new(anchor_rect, ctx.canvas.viewport, live_title)
                        .with_placement(Placement::BottomStart)
                        .with_subtitle(live_summary)
                        .with_badge(badge)
                        .with_icon(IconSource::fluent(live_icon))
                        .with_media(resolved_media);
                let mut preview_text_ctx = ctx.canvas.text_ctx(1);
                let (card_out, _entry, _layout) = emit_tab_hover_preview_card(
                    card_node,
                    anchor_part,
                    &card_desc,
                    &mut preview_text_ctx,
                );
                ctx.canvas
                    .with_z_floor(unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF, |canvas| {
                        canvas.widget_output(id, card_node, &card_out);
                    });
            } else {
                ctx.state.sandbox.tab_hover_preview_hovered_key.set(None);
                ctx.state
                    .sandbox
                    .tab_hover_preview_media
                    .set(TabPreviewMedia::MetadataFallback);
            }
        } else {
            ctx.state.sandbox.tab_hover_preview_hovered_key.set(None);
            ctx.state
                .sandbox
                .tab_hover_preview_media
                .set(TabPreviewMedia::MetadataFallback);
        }
    } else {
        ctx.state.sandbox.tab_hover_preview_capture_target.set(None);
        ctx.state.sandbox.tab_hover_preview_hovered_key.set(None);
        ctx.state
            .sandbox
            .tab_hover_preview_media
            .set(TabPreviewMedia::MetadataFallback);
    }
}

fn render_pivot(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) {
    let labels = ["Overview", "Activity", "Settings"];
    let selected = ctx.state.sandbox.get_selected(id) % labels.len();
    let (stage, node, state) = begin_stage(ctx, id, Some(labels[selected]));

    let gap = ctx.knob(1).clamp(0.0, 24.0);
    let indicator_h = ctx.knob(2).clamp(1.0, 5.0);

    let mut desc = PivotDesc::new(
        Rect::new(
            stage.origin.x,
            stage.origin.y,
            stage.size.x.min(360.0),
            PIVOT_HEIGHT,
        ),
        &labels,
    )
    .with_item_widths(&[104.0, 96.0, 88.0])
    .with_gap(gap)
    .with_selected(selected);
    desc.indicator_height = indicator_h;

    let mut out = WidgetOutput::default();
    for (idx, label) in labels.iter().enumerate() {
        let item_node = ctx.part(10 + idx as u16);
        let item_state = ctx
            .canvas
            .control_state(item_node, state.disabled, idx == selected);
        let item_rect = desc.item_rect(idx);
        let (quads, _) =
            ctx.canvas
                .layout_text(label, item_rect, 14.0, AlignX::Center, AlignY::Center);
        let item = emit_pivot_item(item_node, &desc, idx, item_state, &quads);
        if let Some(mut hit) = item.hit.clone() {
            hit.node = item_node;
            out.sub_hits.push(hit);
        }
        if let Some(a11y) = item.a11y.clone() {
            out.sub_a11y.push((item_node, a11y));
        }
        out.append_child_primitives(item);
    }
    ctx.canvas.widget_output(id, node, &out);

    let divider_y = stage.origin.y + PIVOT_HEIGHT + 2.0;
    ctx.canvas.divider(stage.origin.x, divider_y, stage.size.x);

    let content_y = divider_y + 12.0;
    let content_r = Rect::new(
        stage.origin.x,
        content_y,
        stage.size.x,
        (stage.max().y - content_y).max(0.0),
    );
    let locale = ctx.state.locale;
    let (title, subtitle, rows): (&str, &str, &[(&str, &str)]) = match selected {
        1 => (
            locale.demo_pick("Recent Activity", "近期活动"),
            locale.demo_pick(
                "Latest commits, shader rebuilds, and visual parity runs.",
                "最新提交、着色器重编译与视觉一致性校验记录。",
            ),
            &[
                ("10:42", "Merged navigation showcase updates"),
                ("09:18", "Passed 1:1 parity diff suite"),
            ],
        ),
        2 => (
            locale.demo_pick("Pivot Preferences", "枢轴视图设置"),
            locale.demo_pick(
                "Customize section spacing, indicator weight, and focus behavior.",
                "调整分组间距、底部指示条粗细与键盘焦点行为。",
            ),
            &[
                ("Keyboard Nav", "Left / Right arrows"),
                ("Selection", "Single active section"),
            ],
        ),
        _ => (
            locale.demo_pick("Project Overview", "项目总览"),
            locale.demo_pick(
                "High-level summary for the currently selected Pivot section.",
                "当前选中 Pivot 分组的概览摘要内容。",
            ),
            &[("Health", "All checks green"), ("Latency", "1.8 ms p95")],
        ),
    };
    draw_detail_card(ctx, content_r, title, subtitle, rows, None);
}

fn render_breadcrumb_bar(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) {
    let crumbs = vec![
        Crumb::new(1, "Root"),
        Crumb::new(2, "src"),
        Crumb::new(3, "main.rs"),
    ];
    let selected = ctx.state.sandbox.get_selected(id) % crumbs.len();
    let current_path = match selected {
        0 => "Root",
        1 => "Root / src",
        _ => "Root / src / main.rs",
    };
    let (stage, node, state) = begin_stage(ctx, id, Some(current_path));

    let gap = ctx.knob(1).clamp(2.0, 16.0);
    let compact_width = ctx.knob_on(2);
    let bc_width = if compact_width {
        stage.size.x.min(150.0)
    } else {
        stage.size.x
    };

    let mut desc = BreadcrumbDesc::new(
        Rect::new(stage.origin.x, stage.origin.y, bc_width, 28.0),
        crumbs,
    );
    desc.gap = gap;

    let slots = desc.layout(&[44.0, 36.0, 68.0]);
    let tokens = BreadcrumbTokens::standard();
    let bc_state = BreadcrumbState::new();
    let mut out = WidgetOutput::default();
    for slot in &slots {
        if let Some(idx) = slot.crumb {
            let crumb_node = ctx.part(10 + idx as u16);
            let control = ctx
                .canvas
                .control_state(crumb_node, state.disabled, idx == selected);
            let label_text = desc.crumbs.get(idx).map_or("", |c| c.label.as_str());
            let (quads, _) =
                ctx.canvas
                    .layout_text(label_text, slot.rect, 13.0, AlignX::Center, AlignY::Center);
            let crumb = emit_crumb(&desc, slot, control, &quads, tokens);
            if let Some(mut hit) = crumb.hit.clone() {
                hit.node = crumb_node;
                out.sub_hits.push(hit);
            }
            if let Some(a11y) = crumb.a11y.clone() {
                out.sub_a11y.push((crumb_node, a11y));
            }
            out.append_child_primitives(crumb);
        } else {
            let ellipsis_node = ctx.part(200);
            let control = ctx
                .canvas
                .control_state(ellipsis_node, state.disabled, false);
            let ellipsis =
                emit_crumb_ellipsis(ellipsis_node, &desc, slot, &bc_state, control, tokens);
            out.append_child_primitives(ellipsis);
        }
        let sep = emit_crumb_separator(&desc, slot, tokens);
        out.append_child_primitives(sep);
    }
    ctx.canvas.widget_output(id, node, &out);

    let content_y = stage.origin.y + 40.0;
    let content_r = Rect::new(
        stage.origin.x,
        content_y,
        stage.size.x,
        (stage.max().y - content_y).max(0.0),
    );
    let locale = ctx.state.locale;
    let (title, subtitle, rows): (&str, &str, &[(&str, &str)]) = match selected {
        0 => (
            locale.demo_pick("Directory: Root", "目录：Root"),
            locale.demo_pick(
                "Repository root containing workspace manifest and source folders.",
                "仓库根目录，包含工作区清单与源码目录。",
            ),
            &[
                ("Cargo.toml", "Workspace manifest"),
                ("src/", "Source tree"),
            ],
        ),
        1 => (
            locale.demo_pick("Directory: Root / src", "目录：Root / src"),
            locale.demo_pick(
                "Application crate source modules and entry points.",
                "应用 crate 源码模块与入口文件。",
            ),
            &[("main.rs", "Entry point"), ("state.rs", "App state")],
        ),
        _ => (
            locale.demo_pick("File: main.rs", "文件：main.rs"),
            locale.demo_pick(
                "Executable entry module bootstrapping window and event loop.",
                "引导窗口创建与事件循环的可执行入口模块。",
            ),
            &[("Path", "Root / src / main.rs"), ("Language", "Rust")],
        ),
    };
    draw_detail_card(
        ctx,
        content_r,
        title,
        subtitle,
        rows,
        Some(locale.demo_pick(
            "Tip: Click any breadcrumb segment to inspect that hierarchy level.",
            "提示：点击任意面包屑节点即可切换并查看对应层级内容。",
        )),
    );
}

fn render_selector_bar(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) {
    let labels = ["One", "Two", "Three"];
    let disable_last = ctx.knob_on(1);
    let compact = ctx.knob_on(2);
    let mut selected = ctx.state.sandbox.get_selected(id) % labels.len();
    if disable_last && selected == 2 {
        selected = 1;
    }
    let (stage, node, state) = begin_stage(ctx, id, Some(labels[selected]));

    let max_w = if compact { 220.0 } else { 320.0 };
    let bar_h = stage.size.y.min(36.0);
    let ctrl_rect = Rect::new(
        stage.origin.x,
        stage.origin.y,
        stage.size.x.min(max_w),
        bar_h,
    );
    let desc = SegmentedDesc::new(ctrl_rect, &labels)
        .with_selected(selected)
        .with_disabled(2, disable_last);
    let tokens = SegmentedTokens::standard();
    let mut out = emit_segmented_frame(&desc, tokens);
    for (idx, label) in labels.iter().enumerate() {
        let seg_node = ctx.part(10 + idx as u16);
        let seg_disabled = state.disabled || desc.is_disabled(idx);
        let seg_state = ctx
            .canvas
            .control_state(seg_node, seg_disabled, idx == selected);
        let seg_r = desc.segment_rect(idx);
        let (quads, _) = ctx
            .canvas
            .layout_text(label, seg_r, 12.5, AlignX::Center, AlignY::Center);
        let seg = emit_segmented_segment(seg_node, &desc, idx, seg_state, &quads, tokens);
        if let Some(mut hit) = seg.hit.clone() {
            hit.node = seg_node;
            out.sub_hits.push(hit);
        }
        if let Some(a11y) = seg.a11y.clone() {
            out.sub_a11y.push((seg_node, a11y));
        }
        out.append_child_primitives(seg);
    }
    ctx.canvas.widget_output(id, node, &out);

    let content_y = stage.origin.y + bar_h + 14.0;
    let content_r = Rect::new(
        stage.origin.x,
        content_y,
        stage.size.x,
        (stage.max().y - content_y).max(0.0),
    );
    let locale = ctx.state.locale;
    let last_state = if disable_last {
        locale.demo_pick("Disabled", "已禁用")
    } else {
        locale.demo_pick("Enabled", "可用")
    };
    let width_label = if compact {
        locale.demo_pick("Compact (220px)", "紧凑 (220px)")
    } else {
        locale.demo_pick("Standard (320px)", "标准 (320px)")
    };
    let (title, subtitle) = match selected {
        1 => (
            locale.demo_pick("Selection: Two", "当前选中：Two"),
            locale.demo_pick(
                "Showing filtered items matching segment Two.",
                "展示与分段 Two 匹配的过滤内容。",
            ),
        ),
        2 => (
            locale.demo_pick("Selection: Three", "当前选中：Three"),
            locale.demo_pick(
                "Showing filtered items matching segment Three.",
                "展示与分段 Three 匹配的过滤内容。",
            ),
        ),
        _ => (
            locale.demo_pick("Selection: One", "当前选中：One"),
            locale.demo_pick(
                "Showing filtered items matching segment One.",
                "展示与分段 One 匹配的过滤内容。",
            ),
        ),
    };
    draw_detail_card(
        ctx,
        content_r,
        title,
        subtitle,
        &[
            (locale.demo_pick("Layout Width", "条带宽度"), width_label),
            (locale.demo_pick("Third Item", "第三项状态"), last_state),
        ],
        None,
    );
}

fn render_pips_pager(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) {
    let style = match knob_index(ctx, 1) {
        1 => PaginationStyle::Dots,
        _ => PaginationStyle::Numbers,
    };
    let total_pages = match knob_index(ctx, 2) {
        0 => 5,
        2 => 24,
        _ => 12,
    };
    let current_page = ctx.state.sandbox.pips_page.clamp(1, total_pages);
    let status = format!("Page {current_page} / {total_pages}");
    let (stage, node, state) = begin_stage(ctx, id, Some(&status));

    let bar_h = stage.size.y.min(36.0);
    let pg_r = Rect::new(
        stage.origin.x,
        stage.origin.y,
        stage.size.x.min(380.0),
        bar_h,
    );
    let desc = PaginationDesc::new(pg_r, total_pages, current_page).with_style(style);

    let mut glyphs = Vec::new();
    if style == PaginationStyle::Numbers {
        let slots = desc.visible_slots();
        let total_slots = 9usize;
        let gap = 5.0_f32;
        let pad = 4.0_f32;
        let slot_w = ((pg_r.width() - pad * 2.0 - gap * (total_slots - 1) as f32)
            / total_slots as f32)
            .max(18.0);
        let slot_h = (pg_r.height() - pad * 2.0).max(18.0);
        for idx in 0..total_slots {
            let r = Rect::new(
                pg_r.origin.x + pad + idx as f32 * (slot_w + gap),
                pg_r.origin.y + pad,
                slot_w,
                slot_h,
            );
            let txt = if idx == 0 {
                Some("<".to_owned())
            } else if idx == total_slots - 1 {
                Some(">".to_owned())
            } else if let Some(p) = slots[idx - 1] {
                Some(p.to_string())
            } else if total_pages > slots.len() {
                Some("...".to_owned())
            } else {
                // 总页数不超过可见槽位数时，隐藏多余槽位且不绘制占位省略号。
                None
            };
            if let Some(label) = txt {
                let (q, _) =
                    ctx.canvas
                        .layout_text(&label, r, 12.0, AlignX::Center, AlignY::Center);
                glyphs.extend(q);
            }
        }
    }
    let out = emit_pagination(node, &desc, state, &glyphs);
    ctx.canvas.widget_output(id, node, &out);

    let content_y = stage.origin.y + bar_h + 14.0;
    let content_r = Rect::new(
        stage.origin.x,
        content_y,
        stage.size.x,
        (stage.max().y - content_y).max(0.0),
    );
    let locale = ctx.state.locale;
    let start_item = (current_page - 1) * 10 + 1;
    let end_item = current_page * 10;
    let range_str = format!("{start_item}–{end_item} / {}", total_pages * 10);
    let style_name = if style == PaginationStyle::Dots {
        "Dots"
    } else {
        "Numbers"
    };
    let card_title = format!(
        "{} {current_page} / {total_pages}",
        locale.demo_pick("Page", "第")
    );
    draw_detail_card(
        ctx,
        content_r,
        &card_title,
        locale.demo_pick(
            "Use the pager buttons to step through paginated items.",
            "点击上方页码或前后翻页按钮浏览分页数据。",
        ),
        &[
            (
                locale.demo_pick("Visible Items", "当前条目范围"),
                &range_str,
            ),
            (locale.demo_pick("Display Style", "显示样式"), style_name),
        ],
        None,
    );
}

fn render_address_bar(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) {
    let segments = if ctx.state.sandbox.address_bar_segments.is_empty() {
        vec!["Workspace".to_owned()]
    } else {
        ctx.state.sandbox.address_bar_segments.clone()
    };
    let history_pos = ctx.state.sandbox.address_bar_history_pos;
    let history_len = ctx.state.sandbox.address_bar_history.len().max(1);
    let refresh_count = ctx.state.sandbox.address_bar_refresh_count;
    let can_go_back = history_pos > 0;
    let can_go_forward = history_pos + 1 < history_len;
    let can_go_up = segments.len() > 1;
    let full_path = segments.join("/");
    let edit_text = ctx.state.sandbox.get_text(id, &full_path).to_owned();
    let raw_editing = ctx.state.sandbox.address_bar_editing;
    let raw_focused = ctx.state.sandbox.is_text_focused(id);

    let locale = ctx.state.locale;
    let mode_tag = if raw_editing {
        locale.demo_pick("Edit Mode", "编辑模式")
    } else {
        locale.demo_pick("Breadcrumb Mode", "面包屑模式")
    };
    let header_status = format!("{mode_tag} · {}/{}", history_pos + 1, history_len);
    let (stage, node, state) = begin_stage(ctx, id, Some(&header_status));

    // 与 `state.rs` 中的点击命中宽度 `620.0` 严格对齐。
    let ab_r = Rect::new(
        stage.origin.x,
        stage.origin.y,
        stage.size.x.min(620.0),
        ADDRESS_BAR_HEIGHT,
    );

    let chrome_style = match knob_index(ctx, 1) {
        1 => AddressBarChromeStyle::Outlined,
        _ => AddressBarChromeStyle::BorderlessPill,
    };
    let show_nav = ctx.knob_on(2);
    let show_refresh = ctx.knob_on(3);
    let show_search = ctx.knob_on(4);

    let mut desc = AddressBarDesc::new(ab_r, segments.clone())
        .with_chrome_style(chrome_style)
        .with_nav_state(can_go_back, can_go_forward, can_go_up)
        .with_nav_buttons(show_nav)
        .with_refresh(show_refresh);
    desc = if show_search {
        desc.with_search("Search workspace")
    } else {
        desc.without_search()
    };

    let editing = raw_editing && !state.disabled;
    let focused = raw_focused && !state.disabled;
    let mut ab_state = AddressBarState::new();
    ab_state.editing = editing;
    ab_state.edit_buffer = edit_text.clone();
    ab_state.can_go_back = can_go_back;
    ab_state.can_go_forward = can_go_forward;
    ab_state.can_go_up = can_go_up;

    let mut ab_control = state;
    ab_control.focused = focused || editing;

    // 严格复用组件真实 `compute_layout`，避免硬编码坐标压住刷新键与溢出符号。
    let layout = compute_layout(&desc);
    let mut primary_glyphs = Vec::new();
    let mut placeholder_glyphs = Vec::new();
    let mut visual = AddressBarTextVisual::default();

    if ab_state.editing {
        let edit_r = layout.edit_text_rect(false);
        if edit_r.width() > 4.0 {
            let (q, _) =
                ctx.canvas
                    .layout_text(&edit_text, edit_r, 12.0, AlignX::Start, AlignY::Center);
            primary_glyphs.extend(q);
            let edit_snapshot = ctx
                .state
                .sandbox
                .text_edit(id)
                .cloned()
                .unwrap_or_else(|| TextEditState::with_text(&edit_text));
            visual.edit_visual =
                compute_text_edit_visual(&edit_snapshot, edit_r, focused, |prefix| {
                    ctx.canvas.labels.metrics(prefix, 12.0).width
                });
        }
    } else {
        for seg_layout in &layout.segments {
            if let Some(seg) = desc.segments.get(seg_layout.index) {
                let (q, _) = ctx.canvas.layout_text(
                    &seg.label,
                    seg_layout.label_rect,
                    12.0,
                    AlignX::Center,
                    AlignY::Center,
                );
                primary_glyphs.extend(q);
            }
        }
    }

    if show_search {
        if let Some(search_r) = layout.search_text_rect(false) {
            if search_r.width() > 4.0 {
                let (q, _) = ctx.canvas.layout_text(
                    &desc.search_placeholder,
                    search_r,
                    12.0,
                    AlignX::Start,
                    AlignY::Center,
                );
                placeholder_glyphs.extend(q);
            }
        }
    }

    let out = emit_address_bar_with_visual(
        node,
        &desc,
        &ab_state,
        ab_control,
        &primary_glyphs,
        &placeholder_glyphs,
        &visual,
    );
    ctx.canvas.widget_output(id, node, &out);

    // 在地址栏下方绘制清晰的状态栏与操作引导卡片。
    let status_y = ab_r.max().y + 14.0;
    let status_h = (stage.max().y - status_y).max(0.0);
    let status_r = Rect::new(stage.origin.x, status_y, ab_r.size.x, status_h);
    if status_r.size.x >= 160.0 && status_r.size.y >= 64.0 {
        let palette = *ctx.canvas.palette;
        ctx.canvas
            .rect(status_r, 4.0, palette.surface, palette.border, 1.0, 0.0);

        let pad = 14.0_f32;
        let inner_x = status_r.origin.x + pad;
        let inner_w = (status_r.size.x - pad * 2.0).max(40.0);
        let mut y = status_r.origin.y + 12.0;

        // 顶部行：当前完整路径 + 模式徽标（面包屑模式 / 编辑模式）。
        let badge_w = 104.0_f32.min(inner_w * 0.35);
        let badge_r = Rect::new(inner_x + inner_w - badge_w, y - 1.0, badge_w, 20.0);
        let (badge_bg, badge_border, badge_fg) = if editing {
            (palette.primary_soft, palette.primary, palette.primary)
        } else {
            (palette.card_bg, palette.border, palette.text_muted)
        };
        ctx.canvas
            .rect(badge_r, 4.0, badge_bg, badge_border, 1.0, 0.0);
        ctx.canvas.text_elided(
            mode_tag,
            badge_r,
            12.0,
            badge_fg,
            AlignX::Center,
            AlignY::Center,
        );

        let path_line = if editing {
            format!("{} {edit_text}", locale.demo_pick("Editing:", "编辑中："))
        } else {
            format!("{} {full_path}", locale.demo_pick("Path:", "当前路径："))
        };
        ctx.canvas.text_elided(
            &path_line,
            Rect::new(inner_x, y, (inner_w - badge_w - 10.0).max(40.0), 18.0),
            12.5,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        y += 28.0;

        if y + 20.0 <= status_r.max().y - 24.0 {
            ctx.canvas.divider(inner_x, y - 4.0, inner_w);
            y += 6.0;
            let history_text = format!(
                "{} {} / {}  ·  {} {}",
                locale.demo_pick("History", "历史位置"),
                history_pos + 1,
                history_len,
                locale.demo_pick("Depth", "层级"),
                segments.len()
            );
            let refresh_text = format!(
                "{}: {refresh_count}  ·  {}{}{}",
                locale.demo_pick("Refreshes", "刷新次数"),
                if can_go_back { "← " } else { "" },
                if can_go_forward { "→ " } else { "" },
                if can_go_up {
                    "↑"
                } else {
                    locale.demo_pick("Root", "根目录")
                }
            );
            let left_w = (inner_w * 0.52).max(80.0);
            ctx.canvas.text_elided(
                &history_text,
                Rect::new(inner_x, y, left_w, 18.0),
                12.0,
                palette.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
            ctx.canvas.text_elided(
                &refresh_text,
                Rect::new(
                    inner_x + left_w + 8.0,
                    y,
                    (inner_w - left_w - 8.0).max(40.0),
                    18.0,
                ),
                12.0,
                palette.text,
                AlignX::End,
                AlignY::Center,
            );
            y += 24.0;
        }

        let tip_y = status_r.max().y - 24.0;
        if tip_y >= y - 2.0 {
            let tip = locale.demo_pick(
                "Click a crumb to jump · Click empty space to type path & Enter (Esc cancels) · Use ← → ↑ ↻",
                "点击面包屑跳转层级 · 点击空白处输入路径并回车（Esc 取消）· 使用左侧 ← → ↑ ↻ 导航",
            );
            ctx.canvas.text_elided(
                tip,
                Rect::new(inner_x, tip_y, inner_w, 16.0),
                12.0,
                palette.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
        }
    }
}

fn render_frame(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) {
    let can_go_back = ctx.knob_on(1);
    let (page_name, title, body) = match knob_index(ctx, 2) {
        1 => (
            "Details",
            "Details View",
            "Inspect item properties, navigation stack metadata, and transition state.",
        ),
        2 => (
            "Settings",
            "Settings Page",
            "Adjust workspace preferences, theme defaults, and back-stack behavior.",
        ),
        _ => (
            "Home",
            "Home Page",
            "Navigation Frame content host with optional back-button header.",
        ),
    };
    let status = if can_go_back {
        format!("{page_name} · Back enabled")
    } else {
        format!("{page_name} · Root")
    };
    let (stage, node, state) = begin_stage(ctx, id, Some(&status));

    let desc = FrameDesc::new(stage, title, body).with_can_go_back(can_go_back);
    let out = emit_frame_with_shaper(node, &desc, state, |text, origin, size| {
        ctx.canvas.shape(text, origin, size)
    });
    ctx.canvas.widget_output(id, node, &out);
}

fn render_title_bar(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) {
    let show_subtitle = ctx.knob_on(1);
    let title = match knob_index(ctx, 2) {
        1 => "Document 1",
        2 => "Settings",
        _ => "Unbound App",
    };
    let subtitle = if show_subtitle { "Preview" } else { "" };
    let last_action = ctx.state.sandbox.title_bar_last_action;
    let maximized = ctx.state.sandbox.title_bar_maximized;
    let status = format!("{title} · {last_action}");
    let (stage, node, state) = begin_stage(ctx, id, Some(&status));

    let bar_h = stage.size.y.min(40.0);
    let bar_rect = Rect::new(stage.origin.x, stage.origin.y, stage.size.x, bar_h);
    let desc = TitleBarWidgetDesc::new(bar_rect, title, subtitle);
    let out = emit_title_bar_widget_with_shaper(node, &desc, state, |text, origin, size| {
        ctx.canvas.shape(text, origin, size)
    });
    ctx.canvas.widget_output(id, node, &out);

    // 在真实标题栏上方叠加拖拽区与最小化/最大化/关闭三键的点击热区，实现即时状态反馈。
    let cap_w = 46.0_f32.min(bar_rect.size.x * 0.16);
    let close_r = Rect::new(bar_rect.max().x - cap_w, bar_rect.origin.y, cap_w, bar_h);
    let max_r = Rect::new(close_r.origin.x - cap_w, bar_rect.origin.y, cap_w, bar_h);
    let min_r = Rect::new(max_r.origin.x - cap_w, bar_rect.origin.y, cap_w, bar_h);
    let drag_r = Rect::new(
        bar_rect.origin.x,
        bar_rect.origin.y,
        (min_r.origin.x - bar_rect.origin.x).max(20.0),
        bar_h,
    );
    ctx.control(
        70,
        drag_r,
        Role::GenericContainer,
        "TitleBar Drag Region",
        false,
    );
    ctx.control(71, min_r, Role::Button, "Minimize Window", false);
    ctx.control(72, max_r, Role::Button, "Maximize Window", maximized);
    ctx.control(73, close_r, Role::Button, "Close Window", false);

    // 紧贴标题栏下方绘制模拟应用窗口内容区，底部留出独立窗口直达按钮。
    let body_y = bar_rect.max().y + 8.0;
    let body_h = (stage.max().y - body_y - 36.0).max(40.0);
    let body_r = Rect::new(stage.origin.x, body_y, stage.size.x, body_h);
    let locale = ctx.state.locale;
    let win_state = if maximized {
        locale.demo_pick("Maximized", "已最大化")
    } else {
        locale.demo_pick("Normal", "正常窗口")
    };
    let body_desc = match knob_index(ctx, 2) {
        1 => locale.demo_pick(
            "Click caption buttons above to inspect live state feedback, or launch the real Window Chrome demo.",
            "点击上方标题栏与三键查看实时状态反馈，或启动真实标题栏与材质独立窗口。",
        ),
        2 => locale.demo_pick(
            "Settings window surface anchored directly beneath the custom TitleBar.",
            "紧贴自定义标题栏下方的设置窗口主体区域。",
        ),
        _ => locale.demo_pick(
            "Click drag area or Minimize / Maximize / Close above, or open the real Window Chrome window.",
            "点击上方拖拽区或最小化/最大化/关闭三键查看实时反馈，或打开真实标题栏与材质窗口。",
        ),
    };
    draw_detail_card(
        ctx,
        body_r,
        title,
        body_desc,
        &[
            (locale.demo_pick("Last Action", "最近动作"), last_action),
            (locale.demo_pick("Window State", "窗口状态"), win_state),
        ],
        None,
    );

    let launch_w = 248.0_f32.min(stage.size.x);
    let launch_r = Rect::new(stage.origin.x, stage.max().y - 30.0, launch_w, 28.0);
    let launch_node =
        ctx.part(COMPONENT_PART_LAUNCH_DEMO_BASE + StandaloneDemoKind::WindowChrome.index() as u16);
    widgets::button(
        ctx.canvas,
        launch_node,
        launch_r,
        locale.demo_pick("Launch Window Chrome Demo", "启动标题栏与材质窗口"),
        ButtonVariant::Primary,
        true,
    );
}

fn render_step_bar_wizard(ctx: &mut DemoCtx<'_, '_>, id: WidgetCatalogId) {
    let four_steps = knob_index(ctx, 2) == 1;
    let steps = if four_steps {
        vec![
            "Info".to_owned(),
            "Config".to_owned(),
            "Review".to_owned(),
            "Done".to_owned(),
        ]
    } else {
        vec!["Info".to_owned(), "Config".to_owned(), "Done".to_owned()]
    };
    let active_step = ctx
        .state
        .sandbox
        .selected_indices
        .get(&(id as u8))
        .copied()
        .map_or_else(|| knob_index(ctx, 1), |i| i % steps.len())
        .min(steps.len() - 1);
    let step_name = steps[active_step].as_str();
    let status = format!("Step {} / {} · {step_name}", active_step + 1, steps.len());
    let (stage, node, state) = begin_stage(ctx, id, Some(&status));

    let content_text = match (four_steps, active_step) {
        (_, 0) => "Step 1: Enter basic project metadata and workspace target",
        (_, 1) => "Step 2: Configure renderer backend and layout options",
        (true, 2) => "Step 3: Review summary and verify configuration before launch",
        (true, _) => "Step 4: Setup complete — ready to open workspace",
        (false, _) => "Step 3: Review summary and finish setup",
    };

    let wizard_h = if stage.size.y >= 200.0 {
        (stage.size.y - 84.0).max(110.0)
    } else {
        stage.size.y
    };
    let wizard_r = Rect::new(stage.origin.x, stage.origin.y, stage.size.x, wizard_h);
    let desc = StepBarWizardDesc::new(wizard_r, steps.clone(), active_step)
        .with_content_text(content_text);
    let out = emit_step_bar_wizard_with_shaper(node, &desc, state, |text, origin, size| {
        ctx.canvas.shape(text, origin, size)
    });
    ctx.canvas.widget_output(id, node, &out);

    // 当舞台高度充裕时，在向导容器下方绘制步骤进度条与完成度摘要。
    let summary_y = wizard_r.max().y + 12.0;
    let summary_h = (stage.max().y - summary_y).max(0.0);
    if summary_h >= 56.0 && stage.size.x >= 160.0 {
        let palette = *ctx.canvas.palette;
        let locale = ctx.state.locale;
        let summary_r = Rect::new(stage.origin.x, summary_y, stage.size.x, summary_h);
        ctx.canvas
            .rect(summary_r, 4.0, palette.surface, palette.border, 1.0, 0.0);

        let pad = 14.0_f32;
        let inner_x = summary_r.origin.x + pad;
        let inner_w = (summary_r.size.x - pad * 2.0).max(40.0);
        let completed = active_step;
        let pct = ((active_step + 1) * 100) / steps.len();
        let left_label = format!(
            "{} {} / {} — {step_name}",
            locale.demo_pick("Current Step", "当前步骤"),
            active_step + 1,
            steps.len()
        );
        let right_label = format!(
            "{}: {completed}  ·  {pct}%",
            locale.demo_pick("Completed", "已完成")
        );

        let text_y = summary_r.origin.y + 12.0;
        let half_w = (inner_w * 0.55).max(80.0);
        ctx.canvas.text_elided(
            &left_label,
            Rect::new(inner_x, text_y, half_w, 18.0),
            12.0,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
        ctx.canvas.text_elided(
            &right_label,
            Rect::new(
                inner_x + half_w + 8.0,
                text_y,
                (inner_w - half_w - 8.0).max(40.0),
                18.0,
            ),
            12.0,
            palette.text_muted,
            AlignX::End,
            AlignY::Center,
        );

        let track_y = text_y + 26.0;
        if track_y + 8.0 <= summary_r.max().y - 8.0 {
            let track_r = Rect::new(inner_x, track_y, inner_w, 6.0);
            ctx.canvas.rect(
                track_r,
                3.0,
                palette.control_track,
                palette.border,
                0.0,
                0.0,
            );
            let fill_w =
                (inner_w * (active_step + 1) as f32 / steps.len() as f32).clamp(8.0, inner_w);
            ctx.canvas.rect(
                Rect::new(inner_x, track_y, fill_w, 6.0),
                3.0,
                palette.primary,
                palette.primary,
                0.0,
                0.0,
            );
        }
    }
}
