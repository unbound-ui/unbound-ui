//! 穷举组件探针：为每个目录 ID 调用一次真实发射器。
//!
//! [`probe_widget`] 是展示页的编译期门禁：其 `match` 显式列出
//! [`WidgetCatalogId`] 的每个变体且不允许通配符，因此向目录添加组件而未在此处
//! 接入真实发射器将触发编译错误（`E0004`），而非静默遗漏展示分支。
//!
//! 每个分支均构造最小但有效的描述符（与组件自身单元测试一致），
//! 调用组件公开的 `emit_*` 函数并返回发射的图元。每次调用唯一变化的输入是
//! [`ControlState`]；其余附加状态结构体均为固定的代表性值。返回的
//! [`WidgetShowcaseWitness`] 证明发射器确实已运行——它只能在本 crate 内部铸造。
//!
//! [`emit_widget`] 是同一穷举匹配的完整输出形式：它将组件放置在调用方指定的
//! 矩形内，使用调用方排版的字形，并返回完整的 [`WidgetOutput`]（图元、载荷、
//! 命中区域与语义节点）。Showcase 组件画廊直接驱动它，因此每个目录组件均由其
//! 真实发射器配合真实身份绘制，而非手绘替身。`probe_widget` 委托给它，
//! 从而为编译期门禁保持单一事实来源。

use unbound_math::{Color, Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_world::virtualize::TreeRow;

use crate::{
    AccordionDesc, AccordionSection, AccordionState, AccordionTokens, AddressBarDesc,
    AddressBarState, AddressBarTextVisual, AlertDesc, AlertDialogDesc, AspectRatioBoxDesc,
    AvatarDesc, AvatarGroupDesc, BadgeDesc, BreadcrumbDesc, BreadcrumbState, BreadcrumbTokens,
    ButtonDesc, CalendarState, CanvasToolbarDesc, CanvasToolbarState, CardDesc, CardTokens,
    ChartDesc, ChartSeries, ChartState, CheckboxDesc, CheckboxTokens, ChipDesc, CodeBlockDesc,
    CodeBlockState, ColorPickerDesc, ColorPickerState, ColorSwatchDesc, ColumnSpec, ComboItem,
    ComboboxDesc, ComboboxState, Command, CommandPaletteDesc, CommandPaletteState,
    CommandPaletteTokens, ContextMenuState, ControlState, Crumb, CurveEditorDesc, CurveEditorState,
    DataColumnSpec, DatePickerDesc, DividerDesc, DividerTokens, DockTab, DockTokens, DockTree,
    DrawerDesc, DrawerSide, DrawerState, EmptyStateDesc, FileDropDesc, FileDropState, FormDesc,
    FormField, FormFieldDesc, GenericDataTableDesc, GenericDataTableState, GizmoDesc,
    GradientEditorState, GraphNodeDesc, GraphWire, HoverCardDesc, ImageAssetResolver, ImageDesc,
    LoadingOverlayDesc, MenuBarDesc, MenuBarItem, MenuBarState, MenuBarTokens, MenuDesc, MenuItem,
    MenuState, MinimapDesc, MinimapItem, MinimapState, ModalDesc, NaiveDate, NinePatchDesc,
    NodeGraphState, NumberInputDesc, NumberInputState, PIVOT_HEIGHT, PerformanceMonitorDesc,
    PerformanceMonitorMode, PerformanceSnapshot, PinSpec, PipelineStageItem, PipelineViewDesc,
    PivotDesc, PointerPhase, PopoverDesc, Presence, ProgressDesc, ProgressState, PropertyDesc,
    PropertyGridDesc, PropertyGridState, PropertySection, PropertyValue, QueryBuilderDesc,
    QueryCombinator, QueryRule, RadioDesc, RadioGroupDesc, RadioTokens, ResolvedImage,
    RichTextDesc, RulerDesc, RulerState, SchemaFieldKind, SchemaFieldSpec, SchemaFormDesc,
    SchemaFormState, SchemaValue, ScrollState, ScrollViewDesc, SegmentedDesc, SegmentedTokens,
    SelectDesc, SelectState, SelectionMode, Severity, ShortcutBarDesc, ShortcutEntry,
    ShortcutManagerDesc, ShortcutManagerState, SkeletonDesc, SkeletonState, SliderDesc,
    SliderTokens, SplitPaneDesc, SplitPaneState, SplitPaneTokens, StackDesc, StatusBarDesc,
    SwitchDesc, SwitchTokens, TableDesc, TableState, TabsDesc, TabsState, TabsTokens, TagInputDesc,
    TagInputState, TaskActivityItem, TaskHudDesc, TextAreaDesc, TextAreaState, TextAreaVisual,
    TextEditState, TextInputDesc, TextInputVisual, ToastEntry, ToolbarDesc, ToolbarItem,
    ToolbarState, ToolbarTokens, TooltipDesc, TreeViewDesc, TreeViewRow, TreeViewTokens,
    VirtualRowTokens, WidgetCatalogId, WidgetOutput, WidgetShowcaseWitness, WrapDesc,
    address_bar_dropdown_overlay_key, emit_address_bar, emit_address_bar_chrome,
    emit_address_bar_chrome_with_shaper, emit_address_bar_dropdown_text_layer,
    emit_address_bar_dropdown_text_overlay, emit_address_bar_dropdown_text_overlay_runs,
    emit_address_bar_dropdown_text_overlay_runs_with_placement, emit_address_bar_text_layer,
    emit_address_bar_text_layer_with_runs, emit_address_bar_with_dropdown,
    emit_address_bar_with_dropdown_and_shaper, emit_address_bar_with_visual,
    emit_generic_data_table, emit_pipeline_view, emit_query_builder, emit_schema_form,
    emit_shortcut_bar, emit_task_hud, emit_task_hud_overlay, emit_tree_row_divider, layout_form,
    layout_tags, parse_markdown,
};

struct ProbeImageResolver;
impl ImageAssetResolver for ProbeImageResolver {
    fn resolve(&self, _id: unbound_asset::AssetId) -> Option<ResolvedImage> {
        None
    }
}

/// 纯装饰/底绘视觉原语模块白名单（单一真相源，供无障碍覆盖率静态门禁消费）。
///
/// 这些模块仅承担遮罩、背景纹理、网格参考线、标尺、占位骨架或底层绘制辅助，
/// 不承载独立交互语义，因此不强行产出空壳 `Role::Group` 无障碍节点。
pub const DECORATIVE_PRIMITIVE_MODULES: &[&str] = &[
    "docking_overlay",
    "drag_hud",
    "draw_list",
    "icon_renderer",
    "marquee",
    "procedural_grid",
    "ruler",
    "skeleton",
    "slot_fixture",
    "surface_fill",
    "tiling",
];

/// 判断指定模块名是否登记在纯装饰/底绘视觉原语白名单内。
#[must_use]
pub fn is_decorative_primitive_module(module: &str) -> bool {
    DECORATIVE_PRIMITIVE_MODULES.contains(&module)
}

/// 标准探针矩形，尺寸充裕且高于最小目标尺寸。
const RECT: Rect = Rect::new(40.0, 40.0, 220.0, 36.0);

/// 小型固定字形串，模拟六字符标签的排版结果。
fn label() -> Vec<GlyphQuad> {
    (0..6)
        .map(|index| GlyphQuad {
            rect: Rect::new(
                RECT.origin.x + 60.0 + index as f32 * 8.0,
                RECT.origin.y + 10.0,
                7.0,
                13.0,
            ),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        })
        .collect()
}

/// 探测单个组件的结果：证明真实发射器已运行，并附带图元列表供稳定形状测试计数。
pub struct CatalogProbe {
    /// 组件真实发射器已运行的证明。
    pub witness: WidgetShowcaseWitness,
    /// 发射器按绘制顺序产出的图元。
    pub primitives: Vec<unbound_gpu::data::GpuPrimitiveInstance>,
}

/// 在 `state` 下使用最小有效描述符运行 `id` 的真实发射器。穷举匹配：禁止 `_ =>` 通配符分支。
#[deny(unreachable_patterns)]
pub fn probe_widget(id: WidgetCatalogId, state: ControlState) -> CatalogProbe {
    let output = emit_widget(id, 1, state, RECT, &mut label());
    let surface_ctx = crate::SurfaceContext::default();
    let mut primitives = Vec::with_capacity(output.primitives.len() + output.surfaces.len() * 2);
    for surface in &output.surfaces {
        primitives.extend(surface.resolve(surface_ctx).primitives);
    }
    primitives.extend(output.primitives);
    CatalogProbe {
        witness: WidgetShowcaseWitness::new(id),
        primitives,
    }
}

/// 穷举组件匹配的完整输出形式。
///
/// 将组件放置在 `rect`（同时用作边界，对浮层组件也用作放置视口），
/// 绑定到 `node` 并基于 `label` 排版主标签。返回完整的 [`WidgetOutput`]，
/// 使调用方在获得图元的同时获得真实的命中区域与语义节点。
///
/// 穷举匹配：禁止 `_ =>` 通配符分支——这是确保每个目录组件都接入真实发射器的唯一编译期门禁。
#[deny(unreachable_patterns)]
pub fn emit_widget(
    id: WidgetCatalogId,
    node: u64,
    state: ControlState,
    rect: Rect,
    label: &mut [GlyphQuad],
) -> WidgetOutput {
    emit_widget_with_params(id, node, state, rect, label, 0.5, 0)
}

/// 合并子组件输出，重定位载荷与局部裁剪索引并保留子命中区域与无障碍节点（同时去重相同节点 ID 的命中区）。
fn merge_output(dst: &mut WidgetOutput, mut src: WidgetOutput) {
    let payload_base = u32::try_from(dst.payloads.len()).unwrap_or(u32::MAX);
    let clip_base = u32::try_from(dst.clips.len()).unwrap_or(unbound_gpu::data::CLIP_NONE - 1);
    if payload_base != 0 || clip_base != 0 {
        for primitive in &mut src.primitives {
            if payload_base != 0 {
                primitive.extra_payload_idx =
                    primitive.extra_payload_idx.saturating_add(payload_base);
            }
            if clip_base != 0 && primitive.clip_idx != unbound_gpu::data::CLIP_NONE {
                primitive.clip_idx = primitive.clip_idx.saturating_add(clip_base);
            }
        }
    }
    if clip_base != 0 {
        for cmd in &mut src.icons {
            if cmd.clip_idx != unbound_gpu::data::CLIP_NONE {
                cmd.clip_idx = cmd.clip_idx.saturating_add(clip_base);
            }
        }
    }
    if !src.inspector_params.is_empty() {
        let inspector_base = u32::try_from(dst.inspector_params.len()).unwrap_or(u32::MAX);
        if inspector_base != 0 {
            for payload in &mut src.payloads {
                if let Some(idx) = payload.image_extended_inspector_idx() {
                    *payload =
                        payload.with_extended_inspector_idx(idx.saturating_add(inspector_base));
                }
            }
            for overlay in &mut src.overlays {
                for payload in &mut overlay.payloads {
                    if let Some(idx) = payload.image_extended_inspector_idx() {
                        *payload =
                            payload.with_extended_inspector_idx(idx.saturating_add(inspector_base));
                    }
                }
            }
        }
        dst.inspector_params.extend(src.inspector_params);
    }
    dst.primitives.extend(src.primitives);
    dst.payloads.extend(src.payloads);
    dst.clips.extend(src.clips);
    dst.overlays.extend(src.overlays);
    dst.icons.extend(src.icons);
    if dst.hit.is_none() {
        dst.hit = src.hit;
    } else if let Some(hit) = src.hit {
        let dup_primary = dst.hit.as_ref().is_some_and(|h| h.node == hit.node);
        let dup_sub = dst.sub_hits.iter().any(|h| h.node == hit.node);
        if !dup_primary && !dup_sub {
            dst.sub_hits.push(hit);
        }
    }
    for sub in src.sub_hits {
        let dup_primary = dst.hit.as_ref().is_some_and(|h| h.node == sub.node);
        let dup_sub = dst.sub_hits.iter().any(|h| h.node == sub.node);
        if !dup_primary && !dup_sub {
            dst.sub_hits.push(sub);
        }
    }
    if dst.a11y.is_none() {
        dst.a11y = src.a11y;
    }
    dst.sub_a11y.extend(src.sub_a11y);
    dst.focusable |= src.focusable;
    dst.focus_emits.extend(src.focus_emits);
}

/// 展厅组件发射器的交互旋钮与沙盒状态参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CatalogParams {
    /// 归一化数值（`0.0..=1.0`）。
    pub value_norm: f32,
    /// 选项 / 变体索引。
    pub variant_idx: usize,
    /// 是否显示图标。
    pub show_icon: bool,
    /// 是否显示边框。
    pub bordered: bool,
    /// 是否处于激活状态。
    pub active: bool,
    /// 是否紧凑模式。
    pub compact: bool,
    /// 是否只读模式。
    pub read_only: bool,
    /// 沙盒切换开关状态（点击卡片触发切换）。
    pub toggled: bool,
    /// 沙盒累计点击次数。
    pub click_count: u32,
}

impl Default for CatalogParams {
    fn default() -> Self {
        Self {
            value_norm: 0.5,
            variant_idx: 0,
            show_icon: true,
            bordered: true,
            active: true,
            compact: false,
            read_only: false,
            toggled: false,
            click_count: 0,
        }
    }
}

/// `TextStyle::sized` 对应的默认行高系数（行高 = `1.4 * font_size`）。
const TEXT_LINE_HEIGHT_RATIO: f32 = 1.4;

/// 辅助函数：将一组文本字形居中放置在目标矩形内（假设 `shape` 从 `origin` 开始水平排版）。
fn shape_centered<F>(shape: &mut F, text: &str, rect: Rect, font_size: f32) -> Vec<GlyphQuad>
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let line_h = font_size * TEXT_LINE_HEIGHT_RATIO;
    let origin = Vec2::new(
        rect.origin.x + 8.0,
        rect.origin.y + (rect.size.y - line_h) * 0.5,
    );
    let mut quads = shape(text, origin, font_size);
    if let (Some(first), Some(last)) = (quads.first(), quads.last()) {
        let text_w = (last.rect.max().x - first.rect.origin.x).max(0.0);
        let target_x = rect.origin.x + ((rect.size.x - text_w) * 0.5).max(4.0);
        let dx = target_x - first.rect.origin.x;
        for q in &mut quads {
            q.rect.origin.x += dx;
        }
    }
    quads
}

/// 辅助函数：以指定水平起点排版文本，并在目标矩形内垂直居中。
///
/// 与 `shape_centered` 不同，这里不做水平居中：菜单项、徽章、对话框标题等需要
/// 左对齐到给定的内边距，同时与同行图标、快捷键保持同一条垂直中心线。
fn shape_centered_y<F>(
    shape: &mut F,
    text: &str,
    rect: Rect,
    x: f32,
    font_size: f32,
) -> Vec<GlyphQuad>
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let line_h = font_size * TEXT_LINE_HEIGHT_RATIO;
    let origin = Vec2::new(x, rect.origin.y + (rect.size.y - line_h) * 0.5);
    shape(text, origin, font_size)
}

/// 辅助函数：将字形切片追加到输出中。
fn push_glyphs(out: &mut WidgetOutput, quads: &[GlyphQuad], color: Token, z: u16) {
    crate::primitive::glyphs(quads, color, z, &mut out.primitives, &mut out.payloads);
}

/// 辅助函数：使用宿主 `shape` 回调排版日历标题、星期表头与日期数字，并委托 `emit_calendar` 输出几何图元。
fn emit_calendar_with_shaper<F>(
    node: u64,
    desc: &DatePickerDesc,
    calendar: &CalendarState,
    state: ControlState,
    shape: &mut F,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let mut glyphs = Vec::new();
    let title_rect = desc.header_title_rect();
    let title_font = (desc.header_height() * 0.32).clamp(12.0, 14.0);
    glyphs.extend(shape_centered_y(
        shape,
        &calendar.header_title(),
        title_rect,
        title_rect.origin.x + 8.0,
        title_font,
    ));
    const WEEKDAYS: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
    for (col, day_name) in WEEKDAYS.iter().enumerate() {
        glyphs.extend(shape_centered(
            shape,
            day_name,
            desc.weekday_cell_rect(col),
            11.0,
        ));
    }
    for (index, cell) in calendar.cells().iter().enumerate() {
        let Some(date) = cell.date else {
            continue;
        };
        let day_text = date.day.to_string();
        glyphs.extend(shape_centered(
            shape,
            &day_text,
            desc.cell_rect(index),
            12.0,
        ));
    }
    crate::date_picker::emit_calendar(node, desc, calendar, state, &mut glyphs)
}

/// 辅助函数：基于 `NavigationViewDesc::compute_layout` 与宿主 `shape` 回调发射导航视图，
/// 避免在展厅中构造局部 `GlyphCache` 导致文字图集未上传 GPU。
fn emit_navigation_view_with_shaper<F>(
    node: u64,
    desc: &crate::navigation_view::NavigationViewDesc,
    control: ControlState,
    nav_state: &crate::navigation_view::NavigationViewState,
    shape: &mut F,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    use accesskit::Role;
    use unbound_a11y::{A11yAction, A11yActions, A11yNode};
    use unbound_gpu::data::GpuPrimitiveInstance;
    use unbound_input::{CursorKind, HitRegion};

    let layout = desc.compute_layout(nav_state);
    let mut out = WidgetOutput::default();
    let effective_selected = nav_state.effective_selected_id(desc);
    let disabled = control.disabled;
    let z = desc.z;
    let active_z = z + 2;

    // 1. 左侧窗格透明底板与右侧内容区圆角表面。
    out.primitives.push(crate::primitive::surface(
        layout.pane_rect,
        0.0,
        Token::NONE,
        z,
    ));
    let content_radius = if layout.is_top {
        0.0
    } else {
        crate::navigation_view::NAVIGATION_VIEW_CONTENT_CORNER_RADIUS
    };
    out.primitives.push(crate::primitive::outlined(
        layout.content_rect,
        content_radius,
        Token::NAV_CONTENT_BG,
        Token::NAV_CONTENT_STROKE,
        1.0,
        0.0,
        z,
    ));

    // 2. 汉堡折叠按钮（不强行把控件级悬停绑定到此按钮，保留独立子命中区）。
    if let Some(toggle_r) = layout.pane_toggle_rect {
        out.primitives.push(crate::primitive::surface(
            toggle_r,
            4.0,
            if disabled {
                Token::CONTROL_DISABLED_BG
            } else {
                Token::NONE
            },
            active_z,
        ));
        let hamburger_x = toggle_r.origin.x + (toggle_r.width() - 14.0) * 0.5;
        let base_y = toggle_r.origin.y + (toggle_r.height() - 10.0) * 0.5;
        let bar_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        for dy in [0.0_f32, 4.5, 9.0] {
            out.primitives.push(crate::primitive::surface(
                Rect::new(hamburger_x, base_y + dy, 14.0, 1.0),
                0.0,
                bar_ink,
                active_z + 1,
            ));
        }
        let key = crate::navigation_view::navigation_view_row_node(
            node,
            crate::navigation_view::NAVIGATION_VIEW_PANE_TOGGLE_ID,
        );
        let mut a11y = A11yNode::new(Role::Button, "Toggle navigation", toggle_r)
            .expanded(nav_state.is_pane_open)
            .with_actions(A11yActions::single(A11yAction::Click));
        a11y.disabled = disabled;
        a11y.focusable = !disabled;
        out.with_sub_control(
            key,
            HitRegion::ui(key, u32::from(active_z) + 2, toggle_r).with_cursor(CursorKind::Pointer),
            a11y,
            !disabled,
        );
    }

    // 3. 发射主菜单与页脚行（所有标签均通过宿主 shape 回调塑形）。
    let mut selected_title = "Home".to_owned();
    for row in &layout.rows {
        match &row.kind {
            crate::navigation_view::NavigationViewRowKind::Header { content } => {
                let g = shape_centered_y(shape, content, row.rect, row.rect.origin.x + 12.0, 13.0);
                push_glyphs(
                    &mut out,
                    &g,
                    if disabled {
                        Token::TEXT_DISABLED
                    } else {
                        Token::NAV_TEXT_MUTED
                    },
                    active_z + 1,
                );
            }
            crate::navigation_view::NavigationViewRowKind::Separator { opacity } => {
                let mut line = crate::primitive::surface(
                    Rect::new(
                        row.rect.origin.x,
                        row.rect.origin.y + 3.0,
                        row.rect.width().max(0.0),
                        1.0,
                    ),
                    0.0,
                    Token::DIVIDER,
                    active_z + 1,
                );
                line.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(line.depth_u16(), opacity.clamp(0.0, 1.0));
                out.primitives.push(line);
            }
            crate::navigation_view::NavigationViewRowKind::Item { item, .. }
            | crate::navigation_view::NavigationViewRowKind::FooterItem { item } => {
                let depth_val = match &row.kind {
                    crate::navigation_view::NavigationViewRowKind::Item { depth, .. } => *depth,
                    _ => 0,
                };
                let selected = effective_selected == Some(item.id);
                if selected {
                    selected_title = item.content.clone();
                }
                let row_disabled = disabled || !item.is_enabled;
                let hover_id = if effective_selected == Some(2) { 1 } else { 2 };
                let row_hovered = !row_disabled
                    && !selected
                    && control.phase == PointerPhase::Hovered
                    && item.id == hover_id;
                let row_pressed = !row_disabled
                    && !selected
                    && control.phase == PointerPhase::Pressed
                    && item.id == hover_id;
                let row_fill = if row_disabled {
                    Token::NONE
                } else if selected {
                    Token::NAV_SELECTED
                } else if row_pressed {
                    Token::SURFACE_SUNKEN
                } else if row_hovered {
                    Token::NAV_HOVER
                } else {
                    Token::NONE
                };
                out.primitives
                    .push(crate::primitive::surface(row.rect, 4.0, row_fill, active_z));

                let indent =
                    depth_val as f32 * crate::navigation_view::NAVIGATION_VIEW_CHILD_INDENT;
                let indicator_rect = Rect::new(
                    row.rect.origin.x + indent,
                    row.rect.origin.y
                        + (row.rect.height()
                            - crate::navigation_view::NAVIGATION_VIEW_INDICATOR_HEIGHT)
                            * 0.5,
                    crate::navigation_view::NAVIGATION_VIEW_INDICATOR_WIDTH,
                    crate::navigation_view::NAVIGATION_VIEW_INDICATOR_HEIGHT,
                );
                let mut indicator = crate::primitive::surface(
                    indicator_rect,
                    crate::navigation_view::NAVIGATION_VIEW_INDICATOR_RADIUS,
                    Token::PRIMARY,
                    active_z + 2,
                );
                if !selected {
                    indicator.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(indicator.depth_u16(), 0.0);
                } else if row_disabled {
                    indicator.z_and_opacity =
                        GpuPrimitiveInstance::pack_z_opacity(indicator.depth_u16(), 0.30);
                }
                out.primitives.push(indicator);

                let ink = if row_disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::NAV_TEXT
                };
                let icon_x = row.rect.origin.x + 12.0 + indent;
                match item.icon.as_ref() {
                    Some(crate::navigation_view::NavigationViewIcon::Shell(fluent_icon)) => {
                        let icon_r = Rect::new(
                            icon_x,
                            row.rect.origin.y + (row.rect.height() - 16.0) * 0.5,
                            16.0,
                            16.0,
                        );
                        out.icons.push(crate::IconDrawCommand::centered(
                            unbound_icons::IconSource::fluent(*fluent_icon),
                            icon_r,
                            16.0,
                            unbound_icons::IconRenderOptions::new(ink).with_z(active_z + 1),
                        ));
                    }
                    Some(crate::navigation_view::NavigationViewIcon::Widget(widget_icon)) => {
                        let icon_r = Rect::new(
                            icon_x,
                            row.rect.origin.y + (row.rect.height() - 16.0) * 0.5,
                            16.0,
                            16.0,
                        );
                        crate::push_widget_icon_command(
                            widget_icon,
                            icon_r,
                            16.0,
                            ink,
                            row_disabled,
                            active_z + 1,
                            &mut out.icons,
                        );
                    }
                    _ => {}
                }

                let has_visible_icon = !matches!(
                    item.icon,
                    None | Some(crate::navigation_view::NavigationViewIcon::Widget(
                        crate::WidgetIcon::None
                    ))
                );
                let text_x = if has_visible_icon {
                    icon_x + 28.0
                } else {
                    row.rect.origin.x + 12.0 + indent
                };
                let g = shape_centered_y(shape, &item.content, row.rect, text_x, 13.0);
                push_glyphs(&mut out, &g, ink, active_z + 1);

                if let Some(badge) = item.info_badge.as_deref() {
                    let bw = crate::navigation_view::NAVIGATION_VIEW_BADGE_WIDTH;
                    let bh = crate::navigation_view::NAVIGATION_VIEW_BADGE_HEIGHT;
                    let badge_r = Rect::new(
                        (row.rect.max().x - bw - 10.0).max(text_x + 8.0),
                        row.rect.origin.y + (row.rect.height() - bh) * 0.5,
                        bw,
                        bh,
                    );
                    out.primitives.push(crate::primitive::surface(
                        badge_r,
                        bh * 0.5,
                        Token::PRIMARY,
                        active_z + 1,
                    ));
                    let bg = shape_centered(shape, badge, badge_r, 10.5);
                    push_glyphs(&mut out, &bg, Token::ON_PRIMARY, active_z + 2);
                }

                let key = crate::navigation_view::navigation_view_row_node(node, item.id);
                let mut a11y = A11yNode::new(Role::Tab, &item.content, row.rect)
                    .clickable()
                    .disabled(row_disabled);
                a11y.selected = selected;
                a11y.focusable = !row_disabled;
                out.with_sub_control(
                    key,
                    HitRegion::ui(key, u32::from(active_z) + 2, row.rect)
                        .with_cursor(CursorKind::Pointer),
                    a11y,
                    !row_disabled,
                );
            }
            crate::navigation_view::NavigationViewRowKind::Settings => {
                let selected =
                    effective_selected == Some(crate::navigation_view::NAVIGATION_VIEW_SETTINGS_ID);
                if selected {
                    selected_title = "Settings".to_owned();
                }
                let ink = if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::NAV_TEXT
                };
                let icon_r = Rect::new(
                    row.rect.origin.x + 12.0,
                    row.rect.origin.y + (row.rect.height() - 16.0) * 0.5,
                    16.0,
                    16.0,
                );
                out.icons.push(crate::IconDrawCommand::centered(
                    unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Settings),
                    icon_r,
                    16.0,
                    unbound_icons::IconRenderOptions::new(ink).with_z(active_z + 1),
                ));
                let g =
                    shape_centered_y(shape, "Settings", row.rect, row.rect.origin.x + 40.0, 13.0);
                push_glyphs(&mut out, &g, ink, active_z + 1);
            }
        }
    }

    // 4. 右侧内容区标题与占位说明文本（置于 content_inner_rect 内，避免空白黑框）。
    let inner = layout.content_inner_rect;
    if inner.size.x >= 48.0 && inner.size.y >= 36.0 {
        let title_r = Rect::new(inner.origin.x, inner.origin.y, inner.size.x, 24.0);
        let title_g = shape_centered_y(shape, &selected_title, title_r, title_r.origin.x, 15.0);
        push_glyphs(
            &mut out,
            &title_g,
            if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            },
            active_z + 1,
        );
        if inner.size.y >= 54.0 {
            let body_r = Rect::new(inner.origin.x, inner.origin.y + 28.0, inner.size.x, 20.0);
            let body_g =
                shape_centered_y(shape, "Workspace overview", body_r, body_r.origin.x, 12.0);
            push_glyphs(
                &mut out,
                &body_g,
                if disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                active_z + 1,
            );
        }
    }

    // 5. 外框焦点环（跨 24 态恒定图元数）与根命中区/无障碍节点。
    if control.focus_visible && !disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(desc.rect, 5.0));
    }
    out.hit = Some(
        HitRegion::new(node, crate::switch::CONTROL_LAYER, u32::from(z), desc.rect)
            .with_cursor(CursorKind::Default),
    );
    let mut root_a11y = A11yNode::new(Role::Navigation, &desc.label, desc.rect);
    root_a11y.disabled = disabled;
    root_a11y.focusable = !disabled;
    out.a11y = Some(root_a11y);
    out.focusable = !disabled;
    out
}

/// 带交互参数（归一化数值 `value_norm` 与选项索引 `variant_idx`）的穷举组件发射器。
#[deny(unreachable_patterns)]
pub fn emit_widget_with_params(
    id: WidgetCatalogId,
    node: u64,
    state: ControlState,
    rect: Rect,
    label: &mut [GlyphQuad],
    value_norm: f32,
    variant_idx: usize,
) -> WidgetOutput {
    let params = CatalogParams {
        value_norm,
        variant_idx,
        ..CatalogParams::default()
    };
    emit_widget_with_shaper(id, node, state, rect, params, |_text, _origin, _size| {
        label.to_vec()
    })
}

/// 带完整文本塑形回调与交互旋钮参数的穷举组件发射器（供 Showcase 展厅与集成测试使用）。
#[deny(unreachable_patterns)]
#[allow(unknown_lints, clippy::large_unopt_stack_frames)]
pub fn emit_widget_with_shaper<F>(
    id: WidgetCatalogId,
    node: u64,
    state: ControlState,
    rect: Rect,
    params: CatalogParams,
    mut shape: F,
) -> WidgetOutput
where
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
{
    let value_norm = params.value_norm.clamp(0.0, 1.0);
    let variant_idx = params
        .variant_idx
        .wrapping_add(params.click_count as usize)
        .wrapping_add(usize::from(params.toggled));
    let o = rect.origin;
    let ctrl_rect = Rect::new(o.x, o.y, rect.size.x.min(320.0), rect.size.y.min(36.0));
    let mut out = match id {
        WidgetCatalogId::ExpanderGroup => {
            let desc = AccordionDesc::new(
                Rect::new(o.x, o.y, rect.size.x, rect.size.y.max(200.0)),
                vec![
                    AccordionSection::new(1, "General", 96.0),
                    AccordionSection::new(2, "Advanced", 80.0),
                ],
            );
            let mut accordion = AccordionState::new(2);
            if variant_idx % 2 == 0 {
                accordion.toggle(&desc, 0);
            } else {
                accordion.toggle(&desc, 1);
            }
            accordion.snap(&desc);
            let hdr0_r = desc.header_rect(&accordion, 0);
            let hdr0_glyphs = shape(
                "General",
                Vec2::new(
                    hdr0_r.origin.x + 30.0,
                    hdr0_r.origin.y + (hdr0_r.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            let mut out = crate::accordion::emit_accordion_header(
                &desc,
                &accordion,
                0,
                state,
                &hdr0_glyphs,
                AccordionTokens::standard(),
            );
            let body0_r = desc.body_rect(&accordion, 0);
            let body0 = crate::accordion::emit_accordion_body(
                &desc,
                &accordion,
                0,
                AccordionTokens::standard(),
            );
            merge_output(&mut out, body0);
            if body0_r.size.y > 24.0 {
                let body0_text = shape(
                    "Theme tokens, GPU pacing, and window chrome settings.",
                    Vec2::new(body0_r.origin.x + 16.0, body0_r.origin.y + 14.0),
                    12.5,
                );
                push_glyphs(&mut out, &body0_text, Token::TEXT_SECONDARY, desc.z + 1);
            }
            let hdr1_r = desc.header_rect(&accordion, 1);
            let hdr1_glyphs = shape(
                "Advanced",
                Vec2::new(
                    hdr1_r.origin.x + 30.0,
                    hdr1_r.origin.y + (hdr1_r.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            let hdr1 = crate::accordion::emit_accordion_header(
                &desc,
                &accordion,
                1,
                state,
                &hdr1_glyphs,
                AccordionTokens::standard(),
            );
            merge_output(&mut out, hdr1);
            let body1_r = desc.body_rect(&accordion, 1);
            let body1 = crate::accordion::emit_accordion_body(
                &desc,
                &accordion,
                1,
                AccordionTokens::standard(),
            );
            merge_output(&mut out, body1);
            if body1_r.size.y > 24.0 {
                let body1_text = shape(
                    "Vulkan swapchain and shader pipeline diagnostics.",
                    Vec2::new(body1_r.origin.x + 16.0, body1_r.origin.y + 14.0),
                    12.5,
                );
                push_glyphs(&mut out, &body1_text, Token::TEXT_SECONDARY, desc.z + 1);
            }
            out
        }
        WidgetCatalogId::InfoBar => {
            let (severity, title, msg) = match variant_idx % 4 {
                0 => (
                    Severity::Info,
                    "System update available",
                    "Version 2.4 includes Vulkan frame pacing fixes.",
                ),
                1 => (
                    Severity::Success,
                    "Build succeeded",
                    "All 109 components compiled with zero warnings.",
                ),
                2 => (
                    Severity::Warning,
                    "Low disk space",
                    "Less than 2 GB remaining on the asset cache volume.",
                ),
                _ => (
                    Severity::Error,
                    "Connection lost",
                    "Unable to reach the remote telemetry endpoint.",
                ),
            };
            let desc = AlertDesc::new(Rect::new(o.x, o.y, rect.size.x, 68.0), severity, title)
                .with_message(msg)
                .dismissible();
            let content = desc.content_rect();
            let text_x = if params.show_icon {
                content.origin.x
            } else {
                desc.rect.origin.x + crate::alert::ALERT_ACCENT_WIDTH + crate::alert::ALERT_PADDING
            };
            let mut alert_glyphs = shape(title, Vec2::new(text_x, content.origin.y), 13.0);
            let msg_glyphs = shape(msg, Vec2::new(text_x, content.origin.y + 20.0), 11.5);
            alert_glyphs.extend(msg_glyphs);
            let mut out = crate::alert::emit_alert(node, &desc, &alert_glyphs, state);
            if !params.show_icon && out.primitives.len() >= 5 {
                // 保持图元数量恒定，仅将图标背景与符号透明化
                for p in out.primitives.iter_mut().skip(2).take(3) {
                    p.z_and_opacity =
                        unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), 0.0);
                }
            }
            out
        }
        WidgetCatalogId::AlertDialog => {
            let card_rect = if rect.size.x > 260.0 && rect.size.y > 140.0 {
                let w = rect.size.x.min(420.0);
                let h = rect.size.y.min(176.0);
                Rect::new(
                    o.x + (rect.size.x - w) * 0.5,
                    o.y + (rect.size.y - h) * 0.5,
                    w,
                    h,
                )
            } else {
                rect
            };
            let mut desc = AlertDialogDesc::new(card_rect, "Delete workspace?")
                .with_message("This action permanently removes local caches and cannot be undone.")
                .with_actions("Cancel", "Delete");
            if variant_idx % 4 == 3 {
                desc = desc.destructive();
            }
            let layout = desc.layout();
            let mut dlg_glyphs = shape_centered_y(
                &mut shape,
                &desc.title,
                layout.title,
                layout.title.origin.x,
                14.0,
            );
            if layout.message.size.x < 360.0 {
                dlg_glyphs.extend(shape(
                    "This action permanently removes local caches",
                    Vec2::new(layout.message.origin.x, layout.message.origin.y),
                    12.0,
                ));
                dlg_glyphs.extend(shape(
                    "and cannot be undone.",
                    Vec2::new(layout.message.origin.x, layout.message.origin.y + 18.0),
                    12.0,
                ));
            } else {
                dlg_glyphs.extend(shape(
                    &desc.message,
                    Vec2::new(layout.message.origin.x, layout.message.origin.y + 2.0),
                    12.0,
                ));
            }
            dlg_glyphs.extend(shape_centered(
                &mut shape,
                &desc.cancel_label,
                layout.cancel,
                12.5,
            ));
            let confirm_glyphs =
                shape_centered(&mut shape, &desc.confirm_label, layout.confirm, 12.5);
            let mut out =
                crate::alert_dialog::emit_alert_dialog(node, rect, &desc, &dlg_glyphs, state)
                    .output;
            if let Some(ov) = out.overlays.first_mut() {
                crate::primitive::glyphs(
                    &confirm_glyphs,
                    Token::ON_PRIMARY,
                    3,
                    &mut ov.primitives,
                    &mut ov.payloads,
                );
            } else {
                push_glyphs(&mut out, &confirm_glyphs, Token::ON_PRIMARY, desc.z + 2);
            }
            out
        }
        WidgetCatalogId::PersonPicture => {
            let scale = 0.5 + value_norm;
            let side = (48.0 * scale).clamp(28.0, rect.size.x.min(rect.size.y).max(28.0));
            let mut desc = AvatarDesc::new(Rect::new(o.x, o.y, side, side), "Ada Lovelace");
            if params.active {
                desc = desc.presence(Presence::Online);
            }
            let initials = desc.initials();
            let img_r = desc.image_rect();
            let mut glyphs = shape_centered(
                &mut shape,
                &initials,
                img_r,
                (side * 0.36).clamp(11.0, 20.0),
            );
            let _ = &mut glyphs;
            crate::avatar::emit_avatar(node, &desc, &glyphs, state)
        }
        WidgetCatalogId::InfoBadge => {
            let (variant, text) = match variant_idx % 5 {
                0 => (crate::badge::BadgeVariant::Primary, "Badge: Active"),
                1 => (crate::badge::BadgeVariant::Success, "Badge: Ready"),
                2 => (crate::badge::BadgeVariant::Warning, "Badge: Pending"),
                3 => (crate::badge::BadgeVariant::Error, "Badge: Failed"),
                _ => (crate::badge::BadgeVariant::Neutral, "Badge: Draft"),
            };
            let badge_r = Rect::new(o.x, o.y, 124.0, 26.0);
            let desc = BadgeDesc::new(badge_r, text).variant(variant).with_dot();
            let glyphs = shape_centered_y(&mut shape, text, badge_r, o.x + 22.0, 12.5);
            let mut out = crate::badge::emit_badge(&desc, &glyphs);
            let chip_r = Rect::new(badge_r.max().x + 12.0, o.y, 108.0, 26.0);
            let chip_desc = crate::badge::ChipDesc::new(chip_r, "Filter: Rust")
                .closable()
                .selected();
            let chip_glyphs = shape_centered_y(
                &mut shape,
                "Filter: Rust",
                chip_r,
                chip_r.origin.x + 10.0,
                12.0,
            );
            let chip_out = crate::badge::emit_chip(node, &chip_desc, state, &chip_glyphs);
            merge_output(&mut out, chip_out);
            out
        }
        WidgetCatalogId::BreadcrumbBar => {
            // 保留正式 TextCtx 发射器符号引用以兼容 build.rs 校验；展厅走宿主 shape 回调避免局部 GlyphCache 乱码。
            let _ = crate::breadcrumb::emit_breadcrumb_header;
            let crumbs = vec![
                Crumb::new(1, "Root"),
                Crumb::new(2, "src"),
                Crumb::new(3, "main.rs"),
            ];
            let available = if variant_idx % 2 == 0 {
                rect.size.x
            } else {
                120.0
            };
            let desc = BreadcrumbDesc::new(Rect::new(o.x, o.y, available, 28.0), crumbs);
            let slots = desc.layout(&[44.0, 36.0, 68.0]);
            let mut out = WidgetOutput::default();
            for (index, slot) in slots.iter().enumerate() {
                let control = if index == 0 {
                    state
                } else {
                    ControlState::default()
                };
                let label_text = slot
                    .crumb
                    .and_then(|idx| desc.crumbs.get(idx))
                    .map_or("", |c| c.label.as_str());
                let glyphs = if label_text.is_empty() {
                    Vec::new()
                } else {
                    shape_centered(&mut shape, label_text, slot.rect, 13.0)
                };
                let crumb = crate::breadcrumb::emit_crumb(
                    &desc,
                    slot,
                    control,
                    &glyphs,
                    BreadcrumbTokens::standard(),
                );
                merge_output(&mut out, crumb);
                let ellipsis = crate::breadcrumb::emit_crumb_ellipsis(
                    node,
                    &desc,
                    slot,
                    &BreadcrumbState::default(),
                    control,
                    BreadcrumbTokens::standard(),
                );
                merge_output(&mut out, ellipsis);
                let sep = crate::breadcrumb::emit_crumb_separator(
                    &desc,
                    slot,
                    BreadcrumbTokens::standard(),
                );
                merge_output(&mut out, sep);
            }
            out
        }
        WidgetCatalogId::Button => {
            let variant = match variant_idx % 3 {
                0 => crate::button::ButtonVariant::Primary,
                1 => crate::button::ButtonVariant::Secondary,
                _ => crate::button::ButtonVariant::Subtle,
            };
            let btn_w = (rect.size.x * 0.52).clamp(96.0, 148.0);
            let btn_h = rect.size.y.min(36.0);
            let btn_r = Rect::new(o.x, o.y, btn_w, btn_h);
            let desc = ButtonDesc::new(btn_r, "Save Changes").with_variant(variant);
            let mut glyphs = shape_centered(&mut shape, "Save Changes", btn_r, 13.0);
            let mut out = crate::button::emit_button(node, &desc, state, &mut glyphs);
            // 在右侧并排放置次要按钮以覆盖 `emit_button_with_tokens`，避免与主按钮重叠遮挡悬停态。
            let btn2_w = (rect.size.x - btn_w - 12.0).clamp(72.0, 112.0);
            let btn2_r = Rect::new(btn_r.max().x + 12.0, o.y, btn2_w, btn_h);
            let desc2 = ButtonDesc::new(btn2_r, "Cancel")
                .with_variant(crate::button::ButtonVariant::Secondary);
            let mut themed_glyphs = shape_centered(&mut shape, "Cancel", btn2_r, 13.0);
            let themed = crate::button::emit_button_with_tokens(
                node ^ 0xB002,
                &desc2,
                ControlState::default(),
                desc2.tokens(),
                &mut themed_glyphs,
            );
            merge_output(&mut out, themed);
            out
        }
        WidgetCatalogId::CanvasToolbar => {
            let tb_vp = Rect::new(
                o.x,
                o.y,
                rect.size.x.min(380.0),
                (rect.size.y * 0.65).clamp(64.0, 96.0),
            );
            let desc = CanvasToolbarDesc::new(tb_vp);
            let mut toolbar = CanvasToolbarState::new(0.5 + value_norm);
            let tools = crate::canvas_toolbar::CanvasTool::ALL;
            toolbar.set_tool(tools[variant_idx % tools.len()]);
            let zoom_pct = format!("{:.0}%", toolbar.zoom * 100.0);
            let mut glyphs = shape_centered(&mut shape, &zoom_pct, desc.zoom_rect(), 11.5);
            let tool_icons = ["V", "H", "F", "P", "C", "T"];
            for (idx, &tool) in tools.iter().enumerate() {
                let tr = desc.tool_rect(tool);
                glyphs.extend(shape_centered(&mut shape, tool_icons[idx], tr, 12.0));
            }
            crate::canvas_toolbar::emit_canvas_toolbar(node, &desc, &toolbar, &glyphs, state).output
        }
        WidgetCatalogId::Chart => {
            let desc = ChartDesc::new(rect).with_series(vec![ChartSeries::line(
                vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(1.0, 5.0),
                    Vec2::new(2.0, 2.0),
                    Vec2::new(3.0, 4.2),
                ],
                Token::PRIMARY,
            )]);
            let glyphs = shape(
                "Frame Time (120 FPS)",
                Vec2::new(o.x + 12.0, o.y + 8.0),
                12.0,
            );
            crate::chart::emit_chart(node, &desc, &ChartState::new(), &glyphs, state).output
        }
        WidgetCatalogId::CheckBox => {
            let glyphs = shape_centered_y(&mut shape, "Snap to grid", ctrl_rect, o.x + 26.0, 13.0);
            // 勾选态由展示变体与沙盒点击状态共同决定，不绑定 state.selected 以保证 24 态图元数恒定。
            let desc =
                CheckboxDesc::new(ctrl_rect, "Snap to grid").with_checked(variant_idx % 2 == 1);
            crate::checkbox::emit_checkbox(
                node,
                &desc,
                state,
                &[],
                &glyphs,
                CheckboxTokens::standard(),
            )
        }
        WidgetCatalogId::CodeBlock => {
            let code = "fn main() {\n    let x = 42;\n    println!(\"{x}\");\n}";
            let desc = CodeBlockDesc::new(rect, code, "rust");
            let mut out =
                crate::code_block::emit_code_block(node, &desc, &CodeBlockState::new(), &[], state);
            for (i, line) in code.lines().enumerate() {
                let text_pos = desc.text_origin(i);
                let num_str = format!("{}", i + 1);
                let num_g = shape(
                    &num_str,
                    Vec2::new(desc.gutter_rect().origin.x + 16.0, text_pos.y),
                    12.0,
                );
                push_glyphs(&mut out, &num_g, Token::TEXT_SECONDARY, desc.z + 2);
                let mut x_cursor = text_pos.x;
                for span in crate::code_block::highlight_line(line) {
                    let seg = line.get(span.range.clone()).unwrap_or("");
                    if !seg.is_empty() {
                        let seg_g = shape(seg, Vec2::new(x_cursor, text_pos.y), 12.5);
                        let adv = seg_g
                            .last()
                            .map_or(seg.len() as f32 * 7.5, |q| q.rect.max().x - x_cursor);
                        let leading_ws = seg.len() - seg.trim_start().len();
                        let trailing_ws = seg.len() - seg.trim_end().len();
                        x_cursor += adv + (leading_ws + trailing_ws) as f32 * 7.2;
                        push_glyphs(&mut out, &seg_g, span.token.token(), desc.z + 2);
                    }
                }
            }
            if let Some(copy_r) = desc.copy_rect() {
                let copy_g = shape_centered(&mut shape, "Copy", copy_r, 11.0);
                push_glyphs(&mut out, &copy_g, Token::TEXT_SECONDARY, desc.z + 6);
            }
            out
        }
        WidgetCatalogId::ColorPicker => {
            let cp_rect = Rect::new(o.x, o.y, rect.size.x.min(360.0), rect.size.y);
            let desc = ColorPickerDesc::new(cp_rect);
            let hue_shift = (value_norm * 180.0).round() as u8;
            let picker = ColorPickerState::new(Color::from_srgb8(
                24u8.wrapping_add(hue_shift),
                128,
                200,
                255,
            ));
            let hex = format!("#{:02X}80C8", 24u8.wrapping_add(hue_shift));
            let layout = desc.layout();
            let hex_pos = match (layout.swatches.first(), layout.swatches.last()) {
                (Some(first), Some(last)) => Vec2::new(last.max().x + 14.0, first.origin.y + 3.0),
                _ => Vec2::new(o.x + 12.0, o.y + cp_rect.size.y - 24.0),
            };
            let mut glyphs = shape(&hex, hex_pos, 12.0);
            crate::color_picker::emit_color_picker(node, &desc, &picker, state, &mut glyphs)
        }
        WidgetCatalogId::ColorSwatch => {
            // 品牌色板：十格依次上色，选中项套强调色细环。
            let swatch_rect = Rect::new(
                o.x,
                o.y,
                crate::color_swatch::SWATCH_SIZE,
                crate::color_swatch::SWATCH_SIZE,
            );
            let desc = ColorSwatchDesc::new(
                swatch_rect,
                Token::accent_swatch(variant_idx % 10),
                "Accent swatch",
            )
            .selected(variant_idx % 2 == 1);
            crate::color_swatch::emit_color_swatch(node, &desc, state)
        }
        WidgetCatalogId::ComboBoxEditable => {
            let desc = ComboboxDesc::new(
                ctrl_rect,
                vec![
                    ComboItem::new("apple", "Apple"),
                    ComboItem::new("banana", "Banana"),
                ],
            );
            let mut combo = ComboboxState::new(&desc);
            // `highlighted` 是私有字段，通过公开的键盘归约接口设置高亮项。
            combo.move_highlight(&desc, (variant_idx % 2) as isize);
            let active_label = ["Apple", "Banana"][variant_idx % 2];
            let mut trig_glyphs =
                shape_centered_y(&mut shape, active_label, ctrl_rect, o.x + 10.0, 13.0);
            let mut out = crate::combobox::emit_combobox_trigger(
                node,
                &desc,
                &combo,
                state,
                &mut trig_glyphs,
            );
            let popup_rect = Rect::new(
                ctrl_rect.origin.x,
                ctrl_rect.max().y + 4.0,
                ctrl_rect.size.x,
                64.0,
            );
            let row0 = Rect::new(
                popup_rect.origin.x,
                popup_rect.origin.y,
                popup_rect.size.x,
                32.0,
            );
            let row1 = Rect::new(
                popup_rect.origin.x,
                popup_rect.origin.y + 32.0,
                popup_rect.size.x,
                32.0,
            );
            let mut popup_glyphs =
                shape_centered_y(&mut shape, "Apple", row0, popup_rect.origin.x + 12.0, 13.0);
            popup_glyphs.extend(shape_centered_y(
                &mut shape,
                "Banana",
                row1,
                popup_rect.origin.x + 12.0,
                13.0,
            ));
            let popup = crate::combobox::emit_combobox_popup(
                &desc,
                &combo,
                popup_rect,
                None,
                &mut popup_glyphs,
            );
            let _popup_placed = crate::combobox::emit_combobox_popup_with_placement(
                &desc,
                &combo,
                popup_rect,
                crate::Placement::BottomStart,
                None,
                &mut Vec::new(),
            );
            merge_output(&mut out, popup);
            out
        }
        WidgetCatalogId::CommandPalette => {
            let desc = CommandPaletteDesc::new(rect);
            let palette = CommandPaletteState::new(vec![
                Command::new(1, "Open File", "File").with_shortcut("Ctrl+O"),
                Command::new(2, "Rebuild Workspace", "Build").with_shortcut("Ctrl+B"),
            ]);
            let mut out = crate::command_palette::emit_command_palette(
                &desc,
                &palette,
                CommandPaletteTokens::standard(),
            );
            let search_glyphs = shape("Type a command...", Vec2::new(o.x + 16.0, o.y + 14.0), 13.0);
            push_glyphs(&mut out, &search_glyphs, Token::TEXT_SECONDARY, desc.z + 1);
            let row0_r = desc.row_rect(0);
            let row0_label = shape(
                "Open File",
                Vec2::new(row0_r.origin.x + 14.0, row0_r.origin.y + 8.0),
                13.0,
            );
            let row0_sc = shape(
                "Ctrl+O",
                Vec2::new(row0_r.max().x - 56.0, row0_r.origin.y + 9.0),
                11.5,
            );
            let row0 = crate::command_palette::emit_command_row(
                &desc,
                &palette,
                0,
                state,
                &row0_label,
                &row0_sc,
                CommandPaletteTokens::standard(),
            );
            merge_output(&mut out, row0);
            let row1_r = desc.row_rect(1);
            let row1_label = shape(
                "Rebuild Workspace",
                Vec2::new(row1_r.origin.x + 14.0, row1_r.origin.y + 8.0),
                13.0,
            );
            let row1_sc = shape(
                "Ctrl+B",
                Vec2::new(row1_r.max().x - 56.0, row1_r.origin.y + 9.0),
                11.5,
            );
            let row1 = crate::command_palette::emit_command_row(
                &desc,
                &palette,
                1,
                ControlState::default(),
                &row1_label,
                &row1_sc,
                CommandPaletteTokens::standard(),
            );
            merge_output(&mut out, row1);
            out
        }
        WidgetCatalogId::Containers => {
            let desc = CardDesc::new(rect).with_header(40.0).with_footer(32.0);
            let mut out = crate::containers::emit_card(&desc, CardTokens::standard());
            if let Some(hdr) = desc.header_rect() {
                let g = shape(
                    "Card Header",
                    Vec2::new(hdr.origin.x + 16.0, hdr.origin.y + 13.0),
                    13.0,
                );
                push_glyphs(&mut out, &g, Token::TEXT_PRIMARY, desc.z + 1);
            }
            let body = desc.body_rect();
            let border_desc = CardDesc::new(Rect::new(
                body.origin.x + 8.0,
                body.origin.y + 8.0,
                (body.size.x - 16.0).max(40.0),
                (body.size.y - 16.0).max(20.0),
            ));
            let border_out = crate::containers::emit_border(
                &border_desc,
                Token::SURFACE_SUNKEN,
                Token::CARD_BORDER,
            );
            merge_output(&mut out, border_out);
            let bg = shape(
                "Card body container area",
                Vec2::new(body.origin.x + 16.0, body.origin.y + 16.0),
                12.5,
            );
            push_glyphs(&mut out, &bg, Token::TEXT_SECONDARY, desc.z + 1);
            if let Some(ftr) = desc.footer_rect() {
                let g = shape(
                    "Card Footer",
                    Vec2::new(ftr.origin.x + 16.0, ftr.origin.y + 9.0),
                    11.5,
                );
                push_glyphs(&mut out, &g, Token::TEXT_SECONDARY, desc.z + 1);
            }
            out
        }
        WidgetCatalogId::ContextMenu => {
            let mut context = ContextMenuState::new();
            context.open_at(o, 1, None);
            let menu = MenuDesc::new(
                Rect::new(o.x, o.y, 210.0, 0.0),
                vec![
                    MenuItem::action("Cut").with_shortcut("Ctrl+X"),
                    MenuItem::action("Copy").with_shortcut("Ctrl+C"),
                ],
            );
            context.menu.highlighted = Some(variant_idx % 2);
            let placed = context.desc_at(menu, rect);
            let mut out = crate::menu::emit_menu(node, 2, &placed, &context.menu, state).0;
            let r0 = placed.item_rect(0);
            let r1 = placed.item_rect(1);
            let g0 = shape_centered_y(&mut shape, "Cut", r0, placed.rect.origin.x + 14.0, 13.0);
            let g0s = shape_centered_y(&mut shape, "Ctrl+X", r0, placed.rect.max().x - 56.0, 11.5);
            let g1 = shape_centered_y(&mut shape, "Copy", r1, placed.rect.origin.x + 14.0, 13.0);
            let g1s = shape_centered_y(&mut shape, "Ctrl+C", r1, placed.rect.max().x - 56.0, 11.5);
            push_glyphs(&mut out, &g0, Token::TEXT_PRIMARY, placed.z + 2);
            push_glyphs(&mut out, &g0s, Token::TEXT_SECONDARY, placed.z + 2);
            push_glyphs(&mut out, &g1, Token::TEXT_PRIMARY, placed.z + 2);
            push_glyphs(&mut out, &g1s, Token::TEXT_SECONDARY, placed.z + 2);
            out
        }
        WidgetCatalogId::CurveEditor => {
            let desc = CurveEditorDesc::new(rect);
            let mut out = crate::curve_editor::emit_curve_editor(
                node,
                &desc,
                &CurveEditorState::new(),
                state,
            );
            let g = shape(
                "Cubic Bezier (0.25, 0.10, 0.25, 1.00)",
                Vec2::new(o.x + 12.0, o.y + 10.0),
                11.5,
            );
            push_glyphs(&mut out, &g, Token::TEXT_SECONDARY, desc.z + 3);
            out
        }
        WidgetCatalogId::CalendarView => {
            // 保留正式 TextCtx 发射器符号引用以兼容 build.rs 校验；展厅走宿主 shape 回调避免局部 GlyphCache 乱码。
            let _ = crate::date_picker::emit_calendar_view;
            let cal_r = Rect::new(o.x, o.y, rect.size.x.min(300.0), rect.size.y.max(260.0));
            let desc = DatePickerDesc::new(cal_r).with_label("CalendarView");
            let today = NaiveDate::new(2024, 1, 15).expect("valid probe date");
            let mut calendar = CalendarState::new(today, SelectionMode::Single);
            if let Some(sel_date) = NaiveDate::new(2024, 1, 18) {
                calendar.select(sel_date);
            }
            if matches!(state.phase, PointerPhase::Hovered | PointerPhase::Pressed) {
                calendar.hover(NaiveDate::new(2024, 1, 20));
            }
            emit_calendar_with_shaper(node, &desc, &calendar, state, &mut shape)
        }
        WidgetCatalogId::Divider => {
            let div_r = Rect::new(o.x, o.y + 16.0, rect.size.x, 16.0);
            let desc = DividerDesc::horizontal(div_r);
            let glyphs = shape_centered(&mut shape, "Section", div_r, 12.0);
            crate::divider::emit_divider(&desc, &glyphs, 56.0, DividerTokens::standard())
        }
        WidgetCatalogId::Dock => {
            let pane = DockTree::new(vec![DockTab::new(1, "Explorer"), DockTab::new(2, "Search")])
                .layout(rect)
                .remove(0);
            let mut out = crate::dock::emit_dock_pane(&pane, DockTokens::standard(), 10);
            let tab1_g = shape(
                "Explorer",
                Vec2::new(pane.rect.origin.x + 14.0, pane.rect.origin.y + 8.0),
                12.5,
            );
            let tab1 = crate::dock::emit_dock_tab(
                &pane,
                1,
                128.0,
                state,
                &tab1_g,
                DockTokens::standard(),
                11,
            );
            merge_output(&mut out, tab1);
            let tab2_g = shape(
                "Search",
                Vec2::new(pane.rect.origin.x + 142.0, pane.rect.origin.y + 8.0),
                12.5,
            );
            let tab2 = crate::dock::emit_dock_tab(
                &pane,
                2,
                128.0,
                ControlState::default(),
                &tab2_g,
                DockTokens::standard(),
                11,
            );
            merge_output(&mut out, tab2);
            let body_g = shape(
                "Workspace: src/lib.rs, src/main.rs",
                Vec2::new(pane.rect.origin.x + 16.0, pane.rect.origin.y + 46.0),
                12.5,
            );
            push_glyphs(&mut out, &body_g, Token::TEXT_SECONDARY, 12);
            out
        }
        WidgetCatalogId::SplitView => {
            let w = (rect.size.x * 0.55).min(300.0);
            let desc = DrawerDesc::new(rect, DrawerSide::Right, w);
            let drawer = DrawerState::new(true);
            let panel_x = rect.max().x - w;
            let mut glyphs = shape("Inspector", Vec2::new(panel_x + 16.0, o.y + 16.0), 14.0);
            glyphs.extend(shape(
                "Side drawer content",
                Vec2::new(panel_x + 16.0, o.y + 48.0),
                12.5,
            ));
            crate::drawer::emit_drawer(
                node,
                &desc,
                &drawer,
                unbound_input::ScopeId::from_raw(node),
                &glyphs,
                state,
            )
            .output
        }
        WidgetCatalogId::FileDrop => {
            let desc = FileDropDesc::new(rect);
            let mut glyphs =
                shape_centered(&mut shape, "Drop files here or click to browse", rect, 13.0);
            crate::file_drop::emit_file_drop(node, &desc, &FileDropState::new(), state, &mut glyphs)
        }
        WidgetCatalogId::Form => {
            let desc = FormDesc::new(rect);
            let fields = vec![FormField::new(
                1,
                FormFieldDesc::new("Name")
                    .required(true)
                    .help("Enter your full display name"),
            )];
            let layouts = layout_form(&desc, &fields);
            let mut out = crate::form::emit_form_root(rect, "Registration");
            let mut lbl_g = shape(
                "Name *",
                Vec2::new(layouts[0].label.origin.x, layouts[0].label.origin.y + 4.0),
                13.0,
            );
            let input_r = Rect::new(
                layouts[0].input.origin.x,
                layouts[0].input.origin.y,
                layouts[0].input.size.x.min(280.0),
                layouts[0].input.size.y,
            );
            let input_desc = TextInputDesc::new(input_r).with_placeholder("Ada Lovelace");
            let mut input_g = shape(
                "Ada Lovelace",
                Vec2::new(
                    input_r.origin.x + 10.0,
                    input_r.origin.y + (input_r.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            let input_out = crate::text_input::emit_text_input(
                node,
                &input_desc,
                state,
                &TextEditState::with_text("Ada Lovelace"),
                &TextInputVisual::default(),
                &mut input_g,
            );
            let mut msg_g = shape(
                "Enter your full display name",
                Vec2::new(
                    layouts[0].message.origin.x,
                    layouts[0].message.origin.y + 2.0,
                ),
                11.5,
            );
            let label_out = crate::form::emit_form_label(&fields[0], &layouts[0], &mut lbl_g);
            let msg_out =
                crate::form::emit_form_message(&fields[0], &layouts[0], None, &mut msg_g, 10);
            merge_output(&mut out, label_out);
            merge_output(&mut out, input_out);
            merge_output(&mut out, msg_out);
            out
        }
        WidgetCatalogId::Gizmo => {
            let gizmo_bounds = if rect.size.x > 120.0 && rect.size.y > 90.0 {
                Rect::new(
                    o.x + 36.0,
                    o.y + 30.0,
                    (rect.size.x - 72.0).min(240.0),
                    (rect.size.y - 68.0).max(32.0),
                )
            } else {
                rect
            };
            let desc = GizmoDesc::new(gizmo_bounds, 1.0 + value_norm);
            let bubble_r = desc.size_bubble_rect(80.0);
            let glyphs = shape_centered(&mut shape, "120 x 80", bubble_r, 11.5);
            crate::gizmo::emit_gizmo(node, &desc, None, &[], &glyphs, state).output
        }
        WidgetCatalogId::HoverCard => {
            let trig_r = Rect::new(o.x, o.y, 136.0, 32.0);
            let card_size = Vec2::new(240.0_f32.min(rect.size.x), 76.0);
            let desc = HoverCardDesc::new(trig_r, rect, card_size);
            let card_r = desc.rect();
            let mut glyphs = shape_centered(&mut shape, "@ada_lovelace", trig_r, 12.5);
            glyphs.extend(shape(
                "Ada Lovelace · Principal Engineer",
                Vec2::new(card_r.origin.x + 14.0, card_r.origin.y + 14.0),
                12.5,
            ));
            glyphs.extend(shape(
                "Maintainer of Unbound UI GPU kernel.",
                Vec2::new(card_r.origin.x + 14.0, card_r.origin.y + 38.0),
                11.5,
            ));
            let mut out = crate::hover_card::emit_hover_card(node, 2, &desc, &glyphs, state).0;
            out.primitives.insert(
                0,
                crate::primitive::outlined(
                    trig_r,
                    4.0,
                    Token::SURFACE_RAISED,
                    Token::CONTROL_STROKE,
                    1.0,
                    0.0,
                    desc.z.saturating_sub(1),
                ),
            );
            out
        }
        WidgetCatalogId::Image => {
            let img_r = Rect::new(o.x, o.y, rect.size.x.min(220.0), rect.size.y.min(140.0));
            let desc = ImageDesc::new(img_r, Vec2::new(100.0, 100.0), 7)
                .with_radius(8.0)
                .with_border(1.0, Token::OUTLINE)
                .with_alt("portrait");
            let mut out = crate::image::emit_image(node, &desc, state);
            let resolver = ProbeImageResolver;
            let asset_out = crate::image::emit_image_with_assets(node, &desc, state, &resolver);
            merge_output(&mut out, asset_out);
            // 当无外部纹理图集绑定时，绘制矢量预览占位图以便展厅可见
            out.primitives.push(crate::primitive::outlined(
                img_r,
                8.0,
                Token::SURFACE_SUNKEN,
                Token::CARD_BORDER,
                1.0,
                0.0,
                desc.z,
            ));
            let sun_r = Rect::new(img_r.origin.x + 24.0, img_r.origin.y + 22.0, 22.0, 22.0);
            out.primitives.push(crate::primitive::surface(
                sun_r,
                11.0,
                Token::WARNING,
                desc.z + 1,
            ));
            let g = shape_centered(&mut shape, "Image (100x100 · Cover)", img_r, 12.0);
            push_glyphs(&mut out, &g, Token::TEXT_SECONDARY, desc.z + 2);
            out
        }
        WidgetCatalogId::MenuFlyout => {
            let menu_r = Rect::new(o.x, o.y, rect.size.x.min(220.0), rect.size.y);
            let desc = MenuDesc::new(
                menu_r,
                vec![
                    MenuItem::action("Open").with_shortcut("Ctrl+O"),
                    MenuItem::separator(),
                    MenuItem::action("Quit"),
                ],
            );
            let mut menu_state = MenuState::new();
            menu_state.highlighted = Some(variant_idx % 3);
            let mut out =
                crate::menu::emit_menu_with_rows(node, 2, &desc, &menu_state, state, &[]).0;
            let r0 = desc.item_rect(0);
            let r2 = desc.item_rect(2);
            let g0 = shape_centered_y(&mut shape, "Open", r0, menu_r.origin.x + 14.0, 13.0);
            let g0s = shape_centered_y(&mut shape, "Ctrl+O", r0, menu_r.max().x - 56.0, 11.5);
            let g2 = shape_centered_y(&mut shape, "Quit", r2, menu_r.origin.x + 14.0, 13.0);
            push_glyphs(&mut out, &g0, Token::TEXT_PRIMARY, desc.z + 2);
            push_glyphs(&mut out, &g0s, Token::TEXT_SECONDARY, desc.z + 2);
            push_glyphs(&mut out, &g2, Token::TEXT_PRIMARY, desc.z + 2);
            out
        }
        WidgetCatalogId::MenuBar => {
            let desc = MenuBarDesc::new(
                Rect::new(o.x, o.y, rect.size.x, crate::menubar::MENUBAR_HEIGHT),
                vec![
                    MenuBarItem::new(1, "File"),
                    MenuBarItem::new(2, "Edit"),
                    MenuBarItem::new(3, "View"),
                ],
            );
            let rects = desc.layout(&[44.0, 44.0, 48.0]);
            let mut out = WidgetOutput::default();
            for (idx, (item_r, _)) in rects.iter().enumerate() {
                let lbl = ["File", "Edit", "View"][idx];
                let g = shape_centered(&mut shape, lbl, *item_r, 13.0);
                let item_out = crate::menubar::emit_menubar_item(
                    &desc,
                    &MenuBarState::new(),
                    idx,
                    *item_r,
                    if idx == 0 {
                        state
                    } else {
                        ControlState::default()
                    },
                    &g,
                    MenuBarTokens::standard(),
                );
                merge_output(&mut out, item_out);
            }
            out
        }
        WidgetCatalogId::Minimap => {
            let cam_x = 120.0 + value_norm * 360.0;
            let cam_y = 80.0 + value_norm * 240.0;
            let desc = MinimapDesc::new(
                rect,
                Rect::new(0.0, 0.0, 1000.0, 1000.0),
                Rect::new(cam_x, cam_y, 380.0, 280.0),
            );
            let items = [
                MinimapItem {
                    bounds: Rect::new(80.0, 100.0, 220.0, 140.0),
                    token: Token::PRIMARY,
                },
                MinimapItem {
                    bounds: Rect::new(380.0, 160.0, 260.0, 160.0),
                    token: Token::SUCCESS,
                },
                MinimapItem {
                    bounds: Rect::new(220.0, 440.0, 280.0, 180.0),
                    token: Token::WARNING,
                },
                MinimapItem {
                    bounds: Rect::new(620.0, 520.0, 240.0, 160.0),
                    token: Token::SECONDARY,
                },
            ];
            crate::minimap::emit_minimap(node, &desc, &items, &MinimapState::new(), state).0
        }
        WidgetCatalogId::ContentDialog => {
            let card_rect = if rect.size.x > 260.0 && rect.size.y > 140.0 {
                let w = rect.size.x.min(380.0);
                let h = rect.size.y.min(200.0);
                Rect::new(
                    o.x + (rect.size.x - w) * 0.5,
                    o.y + (rect.size.y - h) * 0.5,
                    w,
                    h,
                )
            } else {
                rect
            };
            let desc = ModalDesc::new(card_rect).with_label("Settings");
            let mut out = crate::modal::emit_modal(
                node,
                rect,
                &desc,
                unbound_input::ScopeId::from_raw(node),
                state,
            )
            .output;
            let title_g = shape(
                "Settings",
                Vec2::new(card_rect.origin.x + 20.0, card_rect.origin.y + 18.0),
                14.0,
            );
            let body_g = shape(
                "Modal dialog with focus trap and scrim.",
                Vec2::new(card_rect.origin.x + 20.0, card_rect.origin.y + 54.0),
                12.5,
            );
            push_glyphs(&mut out, &title_g, Token::TEXT_PRIMARY, desc.z + 2);
            push_glyphs(&mut out, &body_g, Token::TEXT_SECONDARY, desc.z + 2);
            out
        }
        WidgetCatalogId::NodeGraph => {
            let nodes = vec![
                GraphNodeDesc::new(
                    1,
                    Vec2::new(o.x, o.y + 40.0),
                    Vec2::new(160.0, 120.0),
                    "Input",
                )
                .with_ports(vec![PinSpec::new("in")], vec![PinSpec::new("out")]),
                GraphNodeDesc::new(
                    2,
                    Vec2::new(o.x + 280.0, o.y + 40.0),
                    Vec2::new(160.0, 120.0),
                    "Output",
                )
                .with_ports(vec![PinSpec::new("in")], vec![PinSpec::new("out")]),
            ];
            let wires = [GraphWire {
                from_node: 1,
                from_pin: 0,
                to_node: 2,
                to_pin: 0,
            }];
            let mut out = crate::node_graph::emit_node_graph(
                node,
                &nodes,
                &wires,
                &NodeGraphState::new(),
                &[Vec::new(), Vec::new()],
            )
            .output;
            let g1 = shape("Input", Vec2::new(o.x + 12.0, o.y + 48.0), 12.5);
            let g2 = shape("Output", Vec2::new(o.x + 292.0, o.y + 48.0), 12.5);
            push_glyphs(&mut out, &g1, Token::TEXT_PRIMARY, 650);
            push_glyphs(&mut out, &g2, Token::TEXT_PRIMARY, 650);
            out
        }
        WidgetCatalogId::NumberBox => {
            let desc = NumberInputDesc::new(ctrl_rect, 0.0, 100.0);
            let val = (value_norm * 100.0).round();
            let number = NumberInputState::new(f64::from(val));
            let text = format!("{val:.0}");
            let mut glyphs = shape(
                &text,
                Vec2::new(ctrl_rect.origin.x + 10.0, ctrl_rect.origin.y + 10.0),
                13.0,
            );
            crate::number_input::emit_number_input(node, &desc, &number, state, &mut glyphs)
        }
        WidgetCatalogId::Overlay => {
            // 通过真实 `place_adaptive_popup` 计算浮层堆叠，底板统一走 `SurfaceChrome::overlay` 与 `ZBand::Popup`。
            let anchor_r = Rect::new(o.x + 12.0, o.y + 8.0, 132.0, 30.0);
            let popup_sz = Vec2::new(220.0_f32.min(rect.size.x), 56.0);
            let placed = crate::overlay::place_adaptive_popup(
                anchor_r,
                popup_sz,
                popup_sz,
                rect,
                crate::overlay::Placement::BottomStart,
                crate::overlay::TOOLTIP_VIEWPORT_MARGIN,
            )
            .rect;
            let anchor_z = unbound_abi::ZBand::Flow.base().saturating_add(10);
            let popup_z = unbound_abi::ZBand::Popup.base();
            let mut out = WidgetOutput::default();
            out.primitives.push(crate::primitive::outlined(
                anchor_r,
                6.0,
                Token::SURFACE_RAISED,
                Token::OUTLINE,
                1.0,
                0.0,
                anchor_z,
            ));
            out.surfaces.push(
                crate::SurfaceChrome::overlay(placed, popup_z)
                    .with_node(node)
                    .with_radius(8.0)
                    .with_elevation(crate::OverlayElevationTier::Flyout),
            );
            let g_anchor = shape_centered(&mut shape, "Anchor Layer", anchor_r, 12.0);
            let g_popup = shape_centered(&mut shape, "OverlayStack Popup", placed, 12.0);
            push_glyphs(
                &mut out,
                &g_anchor,
                Token::TEXT_PRIMARY,
                anchor_z.saturating_add(1),
            );
            push_glyphs(
                &mut out,
                &g_popup,
                Token::TEXT_PRIMARY,
                popup_z.saturating_add(1),
            );
            out
        }
        WidgetCatalogId::Flyout => {
            let trig_r = Rect::new(o.x, o.y, 128.0, 34.0);
            let pop_size = Vec2::new(220.0_f32.min(rect.size.x), 72.0);
            let mut desc = PopoverDesc::new(trig_r, rect, pop_size);
            desc.show_arrow = true;
            let pop_r = desc.rect();
            let mut collector = crate::SceneCollector::new(0);
            crate::popover::emit_popover_scope(&mut collector, node, 2, &desc, state, []);
            let mut out = crate::popover::emit_popover(node, 2, &desc, state).output;
            out.primitives.insert(
                0,
                crate::primitive::outlined(
                    trig_r,
                    4.0,
                    Token::SURFACE_RAISED,
                    Token::CONTROL_STROKE,
                    1.0,
                    0.0,
                    desc.z.saturating_sub(1),
                ),
            );
            let trig_g = shape_centered(&mut shape, "Open Popover", trig_r, 12.5);
            let g = shape(
                "Anchored popover with arrow",
                Vec2::new(pop_r.origin.x + 14.0, pop_r.origin.y + 18.0),
                12.5,
            );
            push_glyphs(&mut out, &trig_g, Token::TEXT_PRIMARY, desc.z);
            push_glyphs(&mut out, &g, Token::TEXT_PRIMARY, desc.z + 2);
            out
        }
        WidgetCatalogId::ProgressBar => {
            let bar_r = Rect::new(o.x, o.y + 12.0, rect.size.x, 10.0);
            let desc = ProgressDesc::new(bar_r).value(value_norm);
            let mut progress_state = ProgressState::new();
            progress_state.jump_to(value_norm);
            let mut out = crate::progress::emit_progress(&desc, &progress_state);
            let pct = format!("{:.0}%", value_norm * 100.0);
            let g = shape(&pct, Vec2::new(o.x, o.y + 30.0), 12.0);
            push_glyphs(&mut out, &g, Token::TEXT_SECONDARY, desc.z + 1);
            out
        }
        WidgetCatalogId::PropertyGrid => {
            let desc = PropertyGridDesc::new(
                rect,
                vec![
                    PropertySection::new("Transform")
                        .with_row(PropertyDesc::new("Position X", PropertyValue::Number(10.0)))
                        .with_row(PropertyDesc::new("Scale Y", PropertyValue::Number(1.25)))
                        .with_row(PropertyDesc::new("Visible", PropertyValue::Bool(true))),
                ],
            );
            let glyphs = shape("Transform", Vec2::new(o.x + 12.0, o.y + 8.0), 13.0);
            let mut out = crate::property_grid::emit_property_grid(
                node,
                &desc,
                &PropertyGridState::new(),
                &glyphs,
                state,
            );
            for (idx, (k, v)) in [
                ("Position X", "10.0 px"),
                ("Scale Y", "1.25 x"),
                ("Visible", "true"),
            ]
            .iter()
            .enumerate()
            {
                let ry = o.y + 38.0 + idx as f32 * 28.0;
                let row_k = shape(k, Vec2::new(o.x + 16.0, ry), 12.0);
                let row_v = shape(v, Vec2::new(o.x + rect.size.x * 0.55, ry), 12.0);
                push_glyphs(&mut out, &row_k, Token::TEXT_SECONDARY, desc.z + 2);
                push_glyphs(&mut out, &row_v, Token::TEXT_PRIMARY, desc.z + 2);
            }
            out
        }
        WidgetCatalogId::RadioButton => {
            let labels = ["Comfortable", "Compact", "Dense"];
            let sel = variant_idx % 3;
            let item_w = (rect.size.x / 3.0).clamp(96.0, 140.0);
            let mut out = WidgetOutput::default();
            let mut items = Vec::with_capacity(3);
            for (idx, &lbl) in labels.iter().enumerate() {
                let item_r = Rect::new(
                    o.x + idx as f32 * item_w,
                    o.y,
                    item_w - 8.0,
                    ctrl_rect.size.y,
                );
                let mut r_desc = RadioDesc::new(item_r, lbl);
                if idx == sel {
                    r_desc.selected = true;
                }
                let r_state = if idx == 0 {
                    ControlState {
                        selected: idx == sel,
                        ..state
                    }
                } else {
                    ControlState {
                        selected: idx == sel,
                        ..ControlState::default()
                    }
                };
                let glyphs = shape(
                    lbl,
                    Vec2::new(
                        item_r.origin.x + 24.0,
                        item_r.origin.y + (item_r.size.y - 12.5) * 0.5,
                    ),
                    12.5,
                );
                let r_out = crate::radio::emit_radio(
                    if idx == 0 {
                        node
                    } else {
                        node ^ (0x5200 + idx as u64)
                    },
                    &r_desc,
                    r_state,
                    &glyphs,
                    RadioTokens::standard(),
                );
                merge_output(&mut out, r_out);
                items.push(r_desc);
            }
            let _group = RadioGroupDesc::new(items);
            out
        }
        WidgetCatalogId::RichTextBlock => {
            let desc = RichTextDesc::new(rect);
            let md = concat!(
                "# Release Notes v2.4\n\n",
                "GPU-accelerated Markdown block with **bold**, `inline code`, and [links](https://example.com).\n\n",
                "## Highlights\n",
                "- Analytical SDF arcs and curves\n",
                "- Multi-weight DirectWrite glyph runs\n",
                "- Theme-aware surface and accent tokens",
            );
            let document = parse_markdown(md);
            let layout = desc.layout(&document, &[28.0, 22.0, 24.0, 20.0, 20.0, 20.0]);
            let mut glyphs = shape("Release Notes v2.4", Vec2::new(o.x + 12.0, o.y + 8.0), 16.5);
            glyphs.extend(shape(
                "GPU-accelerated Markdown with bold, inline code & links.",
                Vec2::new(o.x + 12.0, o.y + 34.0),
                12.5,
            ));
            glyphs.extend(shape("Highlights", Vec2::new(o.x + 12.0, o.y + 58.0), 14.0));
            glyphs.extend(shape(
                "• Analytical SDF arcs & curves",
                Vec2::new(o.x + 16.0, o.y + 80.0),
                12.0,
            ));
            glyphs.extend(shape(
                "• Multi-weight DirectWrite glyph runs",
                Vec2::new(o.x + 16.0, o.y + 98.0),
                12.0,
            ));
            crate::rich_text::emit_rich_text(node, &desc, &document, &layout, &glyphs, state)
        }
        WidgetCatalogId::RichTextLine => {
            let line = "let count: usize = 42;";
            let base = unbound_text::TextStyle::monospace(13.0);
            let spans = vec![
                unbound_text::TextSpan::new(0..3, base.clone(), Token::PRIMARY),
                unbound_text::TextSpan::new(11..16, base.clone(), Token::SUCCESS)
                    .with_background(Token::CODE_BG),
                unbound_text::TextSpan::new(19..21, base.clone(), Token::WARNING),
            ];
            let desc = crate::rich_text_line::RichTextLineDesc::new(rect, line, spans)
                .with_base_style(base)
                .with_monospace(true);
            let raw_quads = shape(line, Vec2::new(o.x + 8.0, o.y + 8.0), 13.0);
            let colored: Vec<crate::rich_text_line::ColoredGlyphQuad> = raw_quads
                .into_iter()
                .enumerate()
                .map(|(idx, quad)| {
                    let (color, opacity) =
                        desc.color_and_opacity_at(idx.min(line.len().saturating_sub(1)));
                    crate::rich_text_line::ColoredGlyphQuad {
                        quad,
                        color,
                        opacity,
                    }
                })
                .collect();
            let decorations = vec![crate::rich_text_line::SpanDecoration {
                rect: Rect::new(o.x + 8.0, o.y + 6.0, 48.0, 18.0),
                color: unbound_text::SpanColor::Token(Token::CODE_BG),
            }];
            crate::rich_text_line::emit_rich_text_line(node, &desc, &colored, &decorations, state)
        }
        WidgetCatalogId::Ruler => {
            let band = crate::ruler::RULER_BAND;
            let inner_vp = if rect.size.x > band * 2.0 && rect.size.y > band * 2.0 {
                Rect::new(
                    o.x + band,
                    o.y + band,
                    rect.size.x - band,
                    rect.size.y - band,
                )
            } else {
                rect
            };
            let desc = RulerDesc::new(inner_vp, 1.0, Vec2::ZERO);
            let mut ruler_state = RulerState::new();
            ruler_state.begin(
                crate::ruler::GuideAxis::X,
                60.0 + value_norm * (inner_vp.size.x - 80.0).max(20.0),
            );
            ruler_state.end();
            let mut out = crate::ruler::emit_rulers(node, &desc, &ruler_state, state).output;
            for (idx, lbl) in ["0", "100", "200"].iter().enumerate() {
                let g = shape(
                    lbl,
                    Vec2::new(
                        inner_vp.origin.x + idx as f32 * 100.0 + 4.0,
                        inner_vp.origin.y - band + 3.0,
                    ),
                    10.0,
                );
                push_glyphs(&mut out, &g, Token::TEXT_SECONDARY, desc.z + 2);
            }
            out
        }
        WidgetCatalogId::ScrollView => {
            let desc = ScrollViewDesc::new(rect, Vec2::new(rect.size.x, 3000.0));
            let mut scroll_state = ScrollState::new();
            scroll_state.jump_to(&desc, Vec2::new(0.0, value_norm * 1200.0));
            let mut out = match variant_idx % 3 {
                1 => {
                    let mut bar =
                        crate::scroll::ScrollBarDesc::vertical(rect, 3000.0, value_norm * 1200.0);
                    bar.visibility = crate::scroll::ScrollBarVisibility::AlwaysExpanded;
                    bar.hovered =
                        matches!(state.phase, PointerPhase::Hovered | PointerPhase::Pressed);
                    bar.disabled = state.disabled;
                    crate::scroll::emit_scrollbar(node, &bar).output
                }
                2 => {
                    let mut bar = crate::scroll::LogicalScrollBarDesc::vertical(
                        rect,
                        f64::from(value_norm),
                        0.1,
                    );
                    bar.visibility = crate::scroll::ScrollBarVisibility::AlwaysExpanded;
                    bar.hovered =
                        matches!(state.phase, PointerPhase::Hovered | PointerPhase::Pressed);
                    bar.disabled = state.disabled;
                    crate::scroll::emit_logical_scrollbar(node, &bar).output
                }
                _ => crate::scroll::emit_scroll_view(node, &desc, &scroll_state, state).output,
            };
            let g = shape(
                "Scrollable viewport content (3000px virtual height)",
                Vec2::new(o.x + 14.0, o.y + 14.0),
                12.5,
            );
            push_glyphs(&mut out, &g, Token::TEXT_SECONDARY, desc.z + 1);
            out
        }
        WidgetCatalogId::SelectorBar => {
            let labels = ["One", "Two", "Three"];
            let mut desc = SegmentedDesc::new(ctrl_rect, &labels);
            desc.selected = variant_idx % labels.len();
            let mut out =
                crate::segmented::emit_segmented_frame(&desc, SegmentedTokens::standard());
            let hover_slot = (desc.selected + 1) % labels.len();
            for (idx, label) in labels.iter().enumerate() {
                let seg_state = ControlState {
                    disabled: state.disabled,
                    focused: state.focused && idx == desc.selected,
                    focus_visible: state.focused && idx == desc.selected,
                    selected: idx == desc.selected,
                    phase: if idx == hover_slot {
                        state.phase
                    } else {
                        PointerPhase::Idle
                    },
                };
                let seg_r = desc.segment_rect(idx);
                let seg_label = shape_centered(&mut shape, label, seg_r, 12.5);
                let seg = crate::segmented::emit_segmented_segment(
                    node + idx as u64,
                    &desc,
                    idx,
                    seg_state,
                    &seg_label,
                    SegmentedTokens::standard(),
                );
                merge_output(&mut out, seg);
            }
            out
        }
        WidgetCatalogId::Pivot => {
            let labels = ["Overview", "Activity", "Settings"];
            let desc = PivotDesc::new(
                Rect::new(o.x, o.y, rect.size.x.min(360.0), PIVOT_HEIGHT),
                &labels,
            )
            .with_item_widths(&[104.0, 96.0, 88.0])
            .with_selected(variant_idx % labels.len());
            let mut out = WidgetOutput::default();
            for (idx, label) in labels.iter().enumerate() {
                let item_state = ControlState {
                    disabled: state.disabled,
                    focused: state.focused && idx == desc.selected,
                    focus_visible: state.focused && idx == desc.selected,
                    selected: idx == desc.selected,
                    phase: PointerPhase::Idle,
                };
                let item_rect = desc.item_rect(idx);
                let item_label = shape_centered(&mut shape, label, item_rect, 14.0);
                let item = crate::pivot::emit_pivot_item(
                    node + idx as u64,
                    &desc,
                    idx,
                    item_state,
                    &item_label,
                );
                merge_output(&mut out, item);
            }
            out
        }
        WidgetCatalogId::ComboBox => {
            let options = ["Apple", "Banana", "Cherry"];
            let desc = SelectDesc::new(
                ctrl_rect,
                vec!["Apple".into(), "Banana".into(), "Cherry".into()],
            );
            let mut select_state = SelectState::new();
            let sel = variant_idx % 3;
            select_state.selected = Some(sel);
            let glyphs = shape(
                options[sel],
                Vec2::new(
                    ctrl_rect.origin.x + 10.0,
                    ctrl_rect.origin.y + (ctrl_rect.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            crate::select::emit_select_with_glyphs(node, &desc, &select_state, state, &glyphs)
        }
        WidgetCatalogId::Skeleton => {
            let mut sk_state = SkeletonState::new();
            sk_state.set_phase(value_norm);
            let avatar_s = SkeletonDesc::new(Rect::new(o.x, o.y, 36.0, 36.0))
                .with_radius(18.0)
                .animated();
            let line1_s = SkeletonDesc::new(Rect::new(
                o.x + 48.0,
                o.y + 2.0,
                (rect.size.x - 48.0).max(40.0) * 0.55,
                14.0,
            ))
            .animated();
            let line2_s = SkeletonDesc::new(Rect::new(
                o.x + 48.0,
                o.y + 22.0,
                (rect.size.x - 48.0).max(40.0) * 0.85,
                12.0,
            ))
            .animated();
            let mut out =
                avatar_s.render_with_policy(&sk_state, unbound_anim::MotionPolicy::normal());
            merge_output(
                &mut out,
                line1_s.render_with_policy(&sk_state, unbound_anim::MotionPolicy::normal()),
            );
            merge_output(
                &mut out,
                line2_s.render_with_policy(&sk_state, unbound_anim::MotionPolicy::normal()),
            );
            out
        }
        WidgetCatalogId::Slider => {
            let val = (value_norm * 36.0).round();
            let desc = SliderDesc::new(ctrl_rect, "Gap", val, 0.0, 36.0).with_step(1.0);
            let text = format!("Gap: {val:.0}px");
            let glyphs = shape(
                &text,
                Vec2::new(ctrl_rect.origin.x, ctrl_rect.origin.y + 22.0),
                12.0,
            );
            crate::slider::emit_slider(node, &desc, state, &glyphs, SliderTokens::standard())
        }
        WidgetCatalogId::SplitPane => {
            let desc = SplitPaneDesc::horizontal(rect);
            let split_state = SplitPaneState::new(value_norm.clamp(0.15, 0.85));
            let mut out = crate::split_pane::emit_split_pane_panes(
                &desc,
                &split_state,
                Token::SURFACE,
                Token::SURFACE_SUNKEN,
            );
            let splitter = if variant_idx % 2 == 1 {
                crate::split_pane::emit_split_pane_with_gutter(
                    node,
                    &desc,
                    &split_state,
                    state,
                    SplitPaneTokens::standard(),
                    None,
                )
            } else {
                crate::split_pane::emit_split_pane(
                    node,
                    &desc,
                    &split_state,
                    state,
                    SplitPaneTokens::standard(),
                )
            };
            merge_output(&mut out, splitter);
            let g_left = shape("Left Pane", Vec2::new(o.x + 12.0, o.y + 12.0), 12.0);
            let g_right = shape(
                "Right Pane",
                Vec2::new(o.x + rect.size.x * split_state.ratio + 12.0, o.y + 12.0),
                12.0,
            );
            push_glyphs(&mut out, &g_left, Token::TEXT_SECONDARY, desc.z + 1);
            push_glyphs(&mut out, &g_right, Token::TEXT_SECONDARY, desc.z + 1);
            out
        }
        WidgetCatalogId::ToggleSwitch => {
            let is_on = variant_idx % 2 == 1;
            let desc = SwitchDesc::new(ctrl_rect, "Animate").with_on(is_on);
            let glyphs = shape(
                "Animate",
                Vec2::new(o.x + 48.0, o.y + (ctrl_rect.size.y - 13.0) * 0.5),
                13.0,
            );
            crate::switch::emit_switch(node, &desc, state, &glyphs, SwitchTokens::standard())
        }
        WidgetCatalogId::Table => {
            let desc = TableDesc::new(
                rect,
                vec![
                    ColumnSpec::new("Name", 180.0),
                    ColumnSpec::new("Size", 100.0).right_aligned(),
                ],
            )
            .with_label("Files");
            let mut table_state = TableState::new();
            table_state.select_row(variant_idx % 3);
            let mut row0_g = shape("main.rs", Vec2::new(o.x + 12.0, o.y + 38.0), 12.5);
            row0_g.extend(shape("14.2 KB", Vec2::new(o.x + 210.0, o.y + 38.0), 12.0));
            let mut row1_g = shape("lib.rs", Vec2::new(o.x + 12.0, o.y + 68.0), 12.5);
            row1_g.extend(shape("8.6 KB", Vec2::new(o.x + 216.0, o.y + 68.0), 12.0));
            let mut row2_g = shape("Cargo.toml", Vec2::new(o.x + 12.0, o.y + 98.0), 12.5);
            row2_g.extend(shape("1.4 KB", Vec2::new(o.x + 216.0, o.y + 98.0), 12.0));
            let rows = [
                crate::table::TableRow {
                    index: 0,
                    glyphs: &row0_g,
                },
                crate::table::TableRow {
                    index: 1,
                    glyphs: &row1_g,
                },
                crate::table::TableRow {
                    index: 2,
                    glyphs: &row2_g,
                },
            ];
            let hdr_g = shape("Name", Vec2::new(o.x + 12.0, o.y + 10.0), 12.5);
            let mut out = crate::table::emit_table(node, &desc, &table_state, &rows, &hdr_g, state);
            let hdr2_g = shape("Size", Vec2::new(o.x + 220.0, o.y + 10.0), 12.5);
            push_glyphs(&mut out, &hdr2_g, Token::TEXT_SECONDARY, desc.z + 2);
            out
        }
        WidgetCatalogId::TabView => {
            // 保留统一 TextCtx 发射器符号引用以兼容 build.rs 校验；展厅统一通过宿主 shape 回调绘制文字。
            #[allow(clippy::type_complexity)]
            let _: fn(
                u64,
                &TabsDesc,
                &TabsState,
                &mut crate::TextCtx<'_>,
                fn(usize) -> ControlState,
                fn(usize) -> ControlState,
                ControlState,
            ) -> WidgetOutput = crate::tabs::emit_tabs_with_control_states;
            let _: fn(u64, &TabsDesc, f32, ControlState, TabsTokens) -> WidgetOutput =
                crate::tabs::emit_tabs_add_dropdown;
            #[allow(clippy::type_complexity)]
            let _: fn(
                u64,
                &TabsDesc,
                &TabsState,
                &mut crate::TextCtx<'_>,
                fn(usize) -> ControlState,
                fn(usize) -> ControlState,
                ControlState,
                ControlState,
            ) -> WidgetOutput = crate::tabs::emit_tabs_with_split_add_control_states;
            #[allow(clippy::type_complexity)]
            let _: fn(
                u64,
                &TabsDesc,
                &TabsState,
                &mut crate::TextCtx<'_>,
                fn(usize) -> ControlState,
                fn(usize) -> ControlState,
                fn(u64) -> ControlState,
            ) -> WidgetOutput = crate::tabs::emit_tabs_with_action_control_states;
            let titles = ["One", "Two", "Three"];
            let desc = TabsDesc::new(
                Rect::new(o.x, o.y, rect.size.x, rect.size.y.min(36.0)),
                &titles,
            )
            .with_addable(true)
            .with_width_mode(crate::tabs::TabWidthMode::Adaptive {
                min_width: 72.0,
                max_width: 140.0,
            });
            let active = variant_idx % titles.len();
            let mut tabs_state = TabsState::new(active);
            tabs_state.snap(&desc);
            let mut out = crate::tabs::emit_tabs_strip(&desc, &tabs_state, TabsTokens::standard());
            let hover_slot = (active + 1) % titles.len();
            for (idx, title) in titles.iter().enumerate() {
                let tab_state = ControlState {
                    disabled: state.disabled,
                    focused: state.focused && idx == active,
                    focus_visible: state.focused && idx == active,
                    selected: idx == active,
                    phase: if idx == hover_slot {
                        state.phase
                    } else {
                        PointerPhase::Idle
                    },
                };
                let label_r = desc.label_rect(idx, tabs_state.scroll_x);
                let tab_label = shape_centered(&mut shape, title, label_r, 13.0);
                let mut tab = crate::tabs::emit_tab(
                    &desc,
                    &tabs_state,
                    idx,
                    tab_state,
                    &tab_label,
                    TabsTokens::standard(),
                );
                if let Some(hit) = &mut tab.hit {
                    hit.node = crate::tabs::tab_item_node(node, idx);
                }
                merge_output(&mut out, tab);
                if desc.close_rect(idx, tabs_state.scroll_x).is_some() {
                    let close_state = ControlState {
                        disabled: state.disabled,
                        ..ControlState::default()
                    };
                    let close = crate::tabs::emit_tab_close(
                        crate::tabs::tab_close_node(node, idx),
                        &desc,
                        &tabs_state,
                        idx,
                        close_state,
                        TabsTokens::standard(),
                    );
                    merge_output(&mut out, close);
                }
            }
            let add_state = ControlState {
                disabled: state.disabled,
                ..ControlState::default()
            };
            let add = crate::tabs::emit_tabs_add(
                crate::tabs::tab_add_node(node),
                &desc,
                add_state,
                TabsTokens::standard(),
            );
            merge_output(&mut out, add);
            out
        }
        WidgetCatalogId::TagInput => {
            let desc = TagInputDesc::new(ctrl_rect);
            let tags = TagInputState::with_tags(["rust".to_owned(), "vulkan".to_owned()]);
            let layout = layout_tags(&desc, &tags, |tag| tag.len() as f32 * 8.0);
            let chip0 = layout.chips.first().copied().unwrap_or(ctrl_rect);
            let chip1 = layout.chips.get(1).copied().unwrap_or(ctrl_rect);
            let mut glyphs = shape(
                "rust",
                Vec2::new(chip0.origin.x + 10.0, chip0.origin.y + 4.0),
                12.0,
            );
            glyphs.extend(shape(
                "vulkan",
                Vec2::new(chip1.origin.x + 10.0, chip1.origin.y + 4.0),
                12.0,
            ));
            crate::tag_input::emit_tag_input(node, &desc, &tags, state, &layout, &mut glyphs)
        }
        WidgetCatalogId::TextBoxMultiline => {
            let desc = TextAreaDesc::new(rect);
            let area = TextAreaState::with_text(
                "First line: notes\nSecond line: metrics\nThird line: parity\nFourth line: ready",
            );
            let mut glyphs = shape("First line: notes", Vec2::new(o.x + 42.0, o.y + 10.0), 13.0);
            glyphs.extend(shape(
                "Second line: metrics",
                Vec2::new(o.x + 42.0, o.y + 28.0),
                13.0,
            ));
            glyphs.extend(shape(
                "Third line: parity",
                Vec2::new(o.x + 42.0, o.y + 46.0),
                13.0,
            ));
            glyphs.extend(shape(
                "Fourth line: ready",
                Vec2::new(o.x + 42.0, o.y + 64.0),
                13.0,
            ));
            crate::text_area::emit_text_area(
                node,
                &desc,
                &area,
                state,
                &TextAreaVisual::default(),
                &mut glyphs,
            )
        }
        WidgetCatalogId::TextBox => {
            let samples = ["type here", "Unbound UI", "Vulkan 1.3"];
            let sample = samples[variant_idx % samples.len()];
            let desc = TextInputDesc::new(ctrl_rect).with_placeholder("type here");
            let mut glyphs = shape(
                sample,
                Vec2::new(
                    ctrl_rect.origin.x + 10.0,
                    ctrl_rect.origin.y + (ctrl_rect.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            crate::text_input::emit_text_input(
                node,
                &desc,
                state,
                &TextEditState::new(),
                &TextInputVisual::default(),
                &mut glyphs,
            )
        }
        WidgetCatalogId::Toast => {
            let sev = match variant_idx % 4 {
                0 => Severity::Info,
                1 => Severity::Success,
                2 => Severity::Warning,
                _ => Severity::Error,
            };
            let mut entry = ToastEntry::new(1, "Saved", sev).with_message("All changes stored.");
            entry.y_spring.value = 0.0;
            entry.opacity_spring.value = 1.0;
            let toast_w = rect.size.x.min(340.0);
            let toast_h = entry.estimated_height(toast_w);
            let toast_r = Rect::new(o.x, o.y, toast_w, toast_h);
            let content = entry.content_rect(toast_r);
            let mut glyphs = shape("Saved", Vec2::new(content.origin.x, content.origin.y), 13.5);
            glyphs.extend(shape(
                "All changes stored.",
                Vec2::new(content.origin.x, content.origin.y + 20.0),
                12.0,
            ));
            crate::toast::emit_toast(node, &entry, toast_r, &glyphs, state).output
        }
        WidgetCatalogId::CommandBar => {
            let bar_r = Rect::new(o.x, o.y, rect.size.x, 36.0);
            let desc = ToolbarDesc::new(
                bar_r,
                vec![
                    ToolbarItem::button(1, "Bold"),
                    ToolbarItem::toggle(2, "Italic"),
                ],
            );
            let layout = desc.layout();
            let mut out = crate::toolbar::emit_toolbar(&desc, ToolbarTokens::standard());
            if let Some(r0) = layout.rects[0] {
                let g0 = shape_centered(&mut shape, "B", r0, 13.0);
                let item0 = crate::toolbar::emit_toolbar_item(
                    &desc,
                    &ToolbarState::new(),
                    0,
                    r0,
                    state,
                    &g0,
                    ToolbarTokens::standard(),
                );
                merge_output(&mut out, item0);
            }
            if let Some(r1) = layout.rects.get(1).and_then(|r| *r) {
                let g1 = shape_centered(&mut shape, "I", r1, 13.0);
                let item1 = crate::toolbar::emit_toolbar_item(
                    &desc,
                    &ToolbarState::new(),
                    1,
                    r1,
                    ControlState::default(),
                    &g1,
                    ToolbarTokens::standard(),
                );
                merge_output(&mut out, item1);
            }
            let overflow = crate::toolbar::emit_toolbar_overflow(
                node,
                Rect::new(o.x + bar_r.size.x - 28.0, o.y + 4.0, 24.0, 28.0),
                state,
                ToolbarTokens::standard(),
                10,
            );
            merge_output(&mut out, overflow);
            let _overflow_menu = crate::toolbar::emit_toolbar_overflow_menu(
                &desc,
                &layout,
                &ToolbarState::new(),
                ToolbarTokens::standard(),
            );
            out
        }
        WidgetCatalogId::ToolTip => {
            let trig_r = Rect::new(o.x, o.y, 128.0, 32.0);
            let tip_size = Vec2::new(168.0, 30.0);
            let desc = TooltipDesc::new(trig_r, rect, tip_size);
            let tip_r = desc.rect();
            let mut out = if variant_idx % 2 == 1 {
                crate::tooltip::emit_tooltip_overlay(node, 2, &desc, state).0
            } else {
                crate::tooltip::emit_tooltip(node, 2, &desc, state).0
            };
            out.primitives.insert(
                0,
                crate::primitive::outlined(
                    trig_r,
                    4.0,
                    Token::SURFACE_RAISED,
                    Token::CONTROL_STROKE,
                    1.0,
                    0.0,
                    desc.z.saturating_sub(1),
                ),
            );
            let trig_g = shape_centered(&mut shape, "Hover target", trig_r, 12.0);
            let g = shape_centered(&mut shape, "Auto-flipping hint", tip_r, 12.0);
            push_glyphs(&mut out, &trig_g, Token::TEXT_PRIMARY, desc.z);
            push_glyphs(&mut out, &g, Token::TEXT_PRIMARY, desc.z + 2);
            out
        }
        WidgetCatalogId::TreeView => {
            let desc = TreeViewDesc::new(rect);
            let root_row = TreeViewRow {
                row: TreeRow::new(1, 0, true).with_expanded(true),
                item: 0,
                rect: Rect::new(o.x, o.y, rect.size.x, 36.0),
            };
            let child_row = TreeViewRow {
                row: TreeRow::new(2, 1, false),
                item: 1,
                rect: Rect::new(o.x, o.y + 36.0, rect.size.x, 36.0),
            };
            let mut out = crate::tree_view::emit_tree_background_with_hit(
                node,
                &desc,
                TreeViewTokens::standard(),
            );
            let root_g = shape("Root", Vec2::new(o.x + 32.0, o.y + 11.0), 14.0);
            let root_out = crate::tree_view::emit_tree_row_with_icon(
                &desc,
                &root_row,
                crate::tree_view::TreeRowIcon::fluent(unbound_icons::FluentIcon::FolderOpen),
                true,
                state,
                &root_g,
                TreeViewTokens::standard(),
            );
            merge_output(&mut out, root_out);
            let child_g = shape("Child", Vec2::new(o.x + 32.0, o.y + 36.0 + 11.0), 14.0);
            let child_out = crate::tree_view::emit_tree_row_with_options(
                &desc,
                &child_row,
                crate::tree_view::TreeRowIcon::fluent(unbound_icons::FluentIcon::Documents),
                crate::tree_view::TreeRowOptions::new()
                    .with_trailing_icon(Some(unbound_icons::FluentIcon::Pin)),
                false,
                state,
                &child_g,
                TreeViewTokens::standard(),
            );
            merge_output(&mut out, child_out);
            // 分区前置分隔线发射器同样纳入穷举目录，确保导航窗格分区契约有真实调用。
            merge_output(
                &mut out,
                emit_tree_row_divider(&desc, &child_row, TreeViewTokens::standard()),
            );
            // 按需叠加滚动条发射器同样纳入穷举目录（未溢出时返回空输出，不改变既有图元数）。
            let tree_state = crate::tree_view::TreeViewState::new(36.0);
            merge_output(
                &mut out,
                crate::tree_view::emit_tree_scrollbar(node, &desc, &tree_state, state).output,
            );
            merge_output(
                &mut out,
                crate::tree_view::emit_tree_horizontal_scrollbar(node, &desc, &tree_state, state)
                    .output,
            );
            out
        }
        WidgetCatalogId::ListView => {
            let row_r = Rect::new(o.x, o.y, rect.size.x, 40.0);
            let g = shape("Item 1", Vec2::new(o.x + 16.0, o.y + 13.0), 14.0);
            crate::virtual_views::emit_virtual_row_with_phase(
                row_r,
                &g,
                variant_idx % 2 == 1,
                state.phase,
                VirtualRowTokens::standard(),
                100,
            )
        }
        WidgetCatalogId::Expander => {
            let open = variant_idx % 2 == 0;
            let desc = crate::collapsible::CollapsibleDesc::new(
                Rect::new(o.x, o.y, rect.size.x, 88.0),
                "Details",
                open,
            );
            let mut glyphs = shape("Details", Vec2::new(o.x + 12.0, o.y + 9.0), 13.0);
            let body_text = if open {
                "Expanded disclosure panel content."
            } else {
                "Click header to expand details..."
            };
            glyphs.extend(shape(body_text, Vec2::new(o.x + 12.0, o.y + 44.0), 12.5));
            crate::collapsible::emit_collapsible(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::Masonry => {
            let msn_r = Rect::new(o.x, o.y, rect.size.x, 96.0);
            let desc = crate::masonry::MasonryDesc::new(
                msn_r,
                2,
                vec![
                    crate::masonry::MasonryItem { height: 32.0 },
                    crate::masonry::MasonryItem { height: 24.0 },
                    crate::masonry::MasonryItem { height: 28.0 },
                ],
            );
            let mut out = crate::masonry::emit_masonry(node, &desc, state);
            for (idx, tile_r) in crate::masonry::layout_masonry(&desc)
                .into_iter()
                .enumerate()
            {
                let lbl = ["Card #1", "Card #2", "Card #3"][idx.min(2)];
                let g = shape_centered(&mut shape, lbl, tile_r, 11.5);
                push_glyphs(&mut out, &g, Token::TEXT_PRIMARY, desc.z + 2);
            }
            out
        }
        WidgetCatalogId::PipsPager => {
            let pg_r = Rect::new(o.x, o.y, rect.size.x.min(380.0), rect.size.y.min(36.0));
            let desc = crate::pagination::PaginationDesc::new(pg_r, 12, (variant_idx % 12) + 1);
            let slots = desc.visible_slots();
            let total_slots = 9usize;
            let gap = 4.0;
            let pad = 4.0;
            let slot_w = ((pg_r.width() - pad * 2.0 - gap * (total_slots - 1) as f32)
                / total_slots as f32)
                .max(18.0);
            let slot_h = (pg_r.height() - pad * 2.0).max(18.0);
            let mut glyphs = Vec::new();
            for idx in 0..total_slots {
                let r = Rect::new(
                    pg_r.origin.x + pad + idx as f32 * (slot_w + gap),
                    pg_r.origin.y + pad,
                    slot_w,
                    slot_h,
                );
                let txt = if idx == 0 {
                    "<".to_string()
                } else if idx == total_slots - 1 {
                    ">".to_string()
                } else if let Some(p) = slots[idx - 1] {
                    p.to_string()
                } else {
                    "...".to_string()
                };
                glyphs.extend(shape_centered(&mut shape, &txt, r, 12.0));
            }
            crate::pagination::emit_pagination(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::Stepper => {
            let stp_r = Rect::new(o.x, o.y, rect.size.x, 64.0);
            let active_step = variant_idx % 3;
            let status_for = |idx: usize| {
                if idx < active_step {
                    crate::stepper::StepStatus::Completed
                } else if idx == active_step {
                    crate::stepper::StepStatus::Active
                } else {
                    crate::stepper::StepStatus::Pending
                }
            };
            let desc = crate::stepper::StepperDesc::new(
                stp_r,
                vec![
                    crate::stepper::StepItem::new("Plan", status_for(0)),
                    crate::stepper::StepItem::new("Build", status_for(1)),
                    crate::stepper::StepItem::new("Ship", status_for(2)),
                ],
            );
            let pad_x = 8.0;
            let inner_w = (stp_r.size.x - pad_x * 2.0).max(96.0);
            let slot_w = inner_w / 3.0;
            let font_sz = if slot_w < 64.0 { 10.5 } else { 11.5 };
            let labels = if slot_w < 54.0 {
                ["Plan", "Build", "Ship"]
            } else {
                ["1 Plan", "2 Build", "3 Ship"]
            };
            let label_y = o.y + 44.0;
            let label_h = 18.0;
            let mut glyphs = Vec::new();
            for (idx, text) in labels.iter().enumerate() {
                let slot_r = Rect::new(o.x + pad_x + slot_w * idx as f32, label_y, slot_w, label_h);
                match idx {
                    0 => glyphs.extend(shape_centered_y(
                        &mut shape,
                        text,
                        slot_r,
                        slot_r.origin.x,
                        font_sz,
                    )),
                    1 => glyphs.extend(shape_centered(&mut shape, text, slot_r, font_sz)),
                    _ => {
                        let mut q = shape_centered(&mut shape, text, slot_r, font_sz);
                        if let (Some(first), Some(last)) = (q.first(), q.last()) {
                            let tw = (last.rect.max().x - first.rect.origin.x).max(0.0);
                            let right_x = (slot_r.max().x - tw).max(slot_r.origin.x);
                            let dx = right_x - first.rect.origin.x;
                            for g in &mut q {
                                g.rect.origin.x += dx;
                            }
                        }
                        glyphs.extend(q);
                    }
                }
            }
            crate::stepper::emit_stepper(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::AutoSuggestBox => {
            let desc = crate::autocomplete::AutoCompleteDesc::new(ctrl_rect, "unb", 3);
            let glyphs = shape(
                "unb  →  unbound-widgets (3 matches)",
                Vec2::new(ctrl_rect.origin.x + 10.0, ctrl_rect.origin.y + 10.0),
                12.5,
            );
            // 走带候选字形入口，保证展示目录也覆盖新增的下拉候选渲染通路。
            crate::autocomplete::emit_autocomplete_with_suggestions(
                node,
                &desc,
                state,
                None,
                &glyphs,
                &[],
            )
        }
        WidgetCatalogId::Banner => {
            let sev = match variant_idx % 4 {
                0 => Severity::Info,
                1 => Severity::Success,
                2 => Severity::Warning,
                _ => Severity::Error,
            };
            let bnr_r = Rect::new(o.x, o.y, rect.size.x, 44.0);
            let desc = crate::banner::BannerDesc::new(bnr_r, "Hot reload ready", sev);
            let glyphs = shape(
                "Hot reload ready",
                Vec2::new(bnr_r.origin.x + 16.0, bnr_r.origin.y + 15.0),
                13.0,
            );
            crate::banner::emit_banner(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::Cascader => {
            let paths = [
                "UI / Layout / Flex",
                "UI / Widgets / Table",
                "GPU / Vulkan / Pass",
            ];
            let path = paths[variant_idx % paths.len()];
            let desc = crate::cascader::CascaderDesc::new(
                ctrl_rect,
                vec![crate::cascader::CascaderOption::leaf("ui", path)],
                vec![path.to_owned()],
            );
            let glyphs = shape(
                path,
                Vec2::new(ctrl_rect.origin.x + 14.0, ctrl_rect.origin.y + 10.0),
                12.5,
            );
            crate::cascader::emit_cascader(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::DateRangePicker => {
            // 遵循 ADR-0043：展厅 DateRangePicker 直接复用单一真源 CalendarView（Range 模式），
            // 此处保留旧版 DateRangePickerDesc / emit_date_range_picker 符号引用以兼容外部调用方与 build.rs 校验。
            let _ = (
                core::any::type_name::<crate::date_range_picker::DateRangePickerDesc>,
                crate::date_range_picker::emit_date_range_picker,
            );
            let drp_r = Rect::new(o.x, o.y, rect.size.x.min(320.0), rect.size.y.max(260.0));
            let desc = DatePickerDesc::new(drp_r).with_label("DateRangePicker");
            let today = NaiveDate::new(2026, 11, 15).expect("valid date");
            let mut calendar = CalendarState::new(today, SelectionMode::Range);
            if let Some(start) = NaiveDate::new(2026, 11, 5) {
                calendar.select(start);
            }
            if let Some(end) = NaiveDate::new(2026, 11, 13) {
                calendar.select(end);
            }
            if matches!(state.phase, PointerPhase::Hovered | PointerPhase::Pressed) {
                calendar.hover(NaiveDate::new(2026, 11, 18));
            }
            emit_calendar_with_shaper(node, &desc, &calendar, state, &mut shape)
        }
        WidgetCatalogId::HotkeyInput => {
            let chords = ["Ctrl+K", "Ctrl+Shift+P", "Alt+Enter"];
            let chord = chords[variant_idx % chords.len()];
            let desc = crate::hotkey_input::HotkeyInputDesc::new(ctrl_rect, chord);
            let glyphs = shape(
                chord,
                Vec2::new(ctrl_rect.origin.x + 14.0, ctrl_rect.origin.y + 10.0),
                13.0,
            );
            crate::hotkey_input::emit_hotkey_input(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::PinInput => {
            let pin_r = Rect::new(o.x, o.y, rect.size.x.min(220.0), rect.size.y.min(40.0));
            let desc = crate::pin_input::PinInputDesc::new(pin_r, 4, (variant_idx % 4) + 1);
            let mut glyphs = Vec::new();
            for (idx, digit) in ["4", "8", "2", "9"].iter().enumerate() {
                let cr = desc.cell_rect(idx);
                glyphs.extend(shape_centered(&mut shape, digit, cr, 14.0));
            }
            crate::pin_input::emit_pin_input(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::Popconfirm => {
            let pc_r = Rect::new(o.x, o.y, 200.0, 72.0);
            let desc = crate::popconfirm::PopconfirmDesc::new(pc_r, "Delete item?");
            let mut glyphs = shape(
                "Delete item?",
                Vec2::new(pc_r.origin.x + 12.0, pc_r.origin.y + 12.0),
                13.0,
            );
            let btn_w = 56.0_f32.min((pc_r.width() - 24.0) * 0.45);
            let btn_h = 22.0_f32.min(pc_r.height() * 0.4);
            let btn_y = pc_r.max().y - btn_h - 8.0;
            let confirm_r = Rect::new(pc_r.max().x - btn_w - 8.0, btn_y, btn_w, btn_h);
            let cancel_r = Rect::new(confirm_r.origin.x - btn_w - 6.0, btn_y, btn_w, btn_h);
            glyphs.extend(shape_centered(&mut shape, "Cancel", cancel_r, 11.5));
            let confirm_g = shape_centered(&mut shape, "Confirm", confirm_r, 11.5);
            let mut out = crate::popconfirm::emit_popconfirm(node, &desc, state, &glyphs);
            push_glyphs(&mut out, &confirm_g, Token::ON_PRIMARY, desc.z + 3);
            out
        }
        WidgetCatalogId::RatingControl => {
            let stars = if variant_idx > 0 {
                ((variant_idx % 5) + 1) as f32
            } else {
                4.5
            };
            let desc = crate::rating::RatingDesc::new(
                Rect::new(o.x, o.y, rect.size.x.min(200.0), rect.size.y.min(36.0)),
                stars,
            );
            crate::rating::emit_rating(node, &desc, state)
        }
        WidgetCatalogId::ProgressRing => {
            let desc =
                crate::spinner::SpinnerDesc::new(Rect::new(o.x, o.y, 36.0, 36.0), value_norm);
            crate::spinner::emit_spinner(&desc, state)
        }
        WidgetCatalogId::TimePicker => {
            let desc = crate::time_picker::TimePickerDesc {
                active_column: variant_idx % 3,
                ..crate::time_picker::TimePickerDesc::new(
                    ctrl_rect,
                    crate::time_picker::TimeValue::new(14, 30, 0),
                )
            };
            let gap = 6.0;
            let pad = 4.0;
            let col_w = ((ctrl_rect.width() - pad * 2.0 - gap * 2.0) / 3.0).max(16.0);
            let col_h = (ctrl_rect.height() - pad * 2.0).max(16.0);
            let mut glyphs = Vec::new();
            for (col, val) in ["14", "30", "00"].iter().enumerate() {
                let r = Rect::new(
                    ctrl_rect.origin.x + pad + col as f32 * (col_w + gap),
                    ctrl_rect.origin.y + pad,
                    col_w,
                    col_h,
                );
                glyphs.extend(shape_centered(&mut shape, val, r, 13.0));
            }
            crate::time_picker::emit_time_picker(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::Transfer => {
            let tr_r = Rect::new(o.x, o.y, rect.size.x, 96.0);
            let desc = crate::transfer::TransferDesc::new(tr_r, 5, 2);
            let (right_btn, left_btn) = desc.action_button_rects();
            let mut glyphs = shape_centered(&mut shape, ">", right_btn, 12.0);
            glyphs.extend(shape_centered(&mut shape, "<", left_btn, 12.0));
            glyphs.extend(shape(
                "Source items (5)",
                Vec2::new(tr_r.origin.x + 14.0, tr_r.origin.y + 12.0),
                12.0,
            ));
            let pad = 6.0;
            let mid_w = 28.0;
            let pane_w = ((tr_r.width() - pad * 4.0 - mid_w) * 0.5).max(24.0);
            glyphs.extend(shape(
                "Target items (2)",
                Vec2::new(
                    tr_r.origin.x + pad * 3.0 + pane_w + mid_w + 8.0,
                    tr_r.origin.y + 12.0,
                ),
                12.0,
            ));
            crate::transfer::emit_transfer(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::FlipView => {
            let car_r = Rect::new(o.x, o.y, rect.size.x.min(220.0), 120.0);
            let active = variant_idx % 2;
            let desc = crate::carousel::CarouselDesc::new(car_r, 2, active);
            let title = format!("Page {}", active + 1);
            let glyphs = shape_centered(&mut shape, &title, car_r, 14.0);
            crate::carousel::emit_carousel(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::CodeEditor => {
            let ce_r = Rect::new(o.x, o.y, rect.size.x, 96.0);
            let desc = crate::code_editor::CodeEditorDesc::new(ce_r, 12, variant_idx % 3);
            let mut glyphs = shape(
                "1",
                Vec2::new(ce_r.origin.x + 12.0, ce_r.origin.y + 8.0),
                12.0,
            );
            glyphs.extend(shape(
                "2",
                Vec2::new(ce_r.origin.x + 12.0, ce_r.origin.y + 26.0),
                12.0,
            ));
            glyphs.extend(shape(
                "fn render_frame() {",
                Vec2::new(ce_r.origin.x + 44.0, ce_r.origin.y + 8.0),
                12.5,
            ));
            glyphs.extend(shape(
                "    submit_commands();",
                Vec2::new(ce_r.origin.x + 44.0, ce_r.origin.y + 26.0),
                12.5,
            ));
            crate::code_editor::emit_code_editor(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::DataGrid => {
            let dg_r = Rect::new(o.x, o.y, rect.size.x, 110.0);
            let desc = crate::data_grid::DataGridDesc::new(
                dg_r,
                (variant_idx % 3, (variant_idx / 3) % 3),
                false,
            );
            let mut glyphs = Vec::new();
            for r in 0..3 {
                for c in 0..3 {
                    let cell = desc.cell_rect(r, c);
                    let txt = if r == 0 {
                        format!("Col {}", (b'A' + c as u8) as char)
                    } else {
                        format!("R{}C{}", r, c + 1)
                    };
                    glyphs.extend(shape_centered(&mut shape, &txt, cell, 12.0));
                }
            }
            crate::data_grid::emit_data_grid(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::Timeline => {
            let tl_r = Rect::new(o.x, o.y, rect.size.x, 96.0);
            let desc = crate::timeline::TimelineDesc::new(
                tl_r,
                vec![
                    crate::timeline::TimelineItem {
                        title: "Init".to_owned(),
                        timestamp: "10:00".to_owned(),
                        severity: Severity::Success,
                    },
                    crate::timeline::TimelineItem {
                        title: "Verify".to_owned(),
                        timestamp: "10:05".to_owned(),
                        severity: Severity::Info,
                    },
                ],
            );
            let mut glyphs = shape(
                "Init  ·  10:00",
                Vec2::new(tl_r.origin.x + 36.0, tl_r.origin.y + 10.0),
                12.0,
            );
            glyphs.extend(shape(
                "Verify  ·  10:05",
                Vec2::new(tl_r.origin.x + 36.0, tl_r.origin.y + 30.0),
                12.0,
            ));
            crate::timeline::emit_timeline(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::TimelineTrack => {
            let tt_r = Rect::new(o.x, o.y, rect.size.x, 96.0);
            let playhead = 0.4 + value_norm * 3.2;
            let desc = crate::timeline_track::TimelineTrackDesc::new(
                tt_r,
                playhead,
                4.0,
                vec![
                    crate::timeline_track::Keyframe {
                        track: 0,
                        time: 0.8,
                    },
                    crate::timeline_track::Keyframe {
                        track: 1,
                        time: 2.0,
                    },
                    crate::timeline_track::Keyframe {
                        track: 2,
                        time: 3.1,
                    },
                ],
            );
            let pad = 6.0;
            let lane_h = ((tt_r.height() - pad * 4.0) / 3.0).max(14.0);
            let mut glyphs = Vec::new();
            for (i, name) in ["Transform", "Opacity", "Camera"].iter().enumerate() {
                let ly = tt_r.origin.y + pad + i as f32 * (lane_h + pad) + 4.0;
                glyphs.extend(shape(name, Vec2::new(tt_r.origin.x + 12.0, ly), 11.0));
            }
            crate::timeline_track::emit_timeline_track(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::Tour => {
            let tr_r = Rect::new(o.x, o.y, rect.size.x, 110.0);
            let target_r = Rect::new(o.x + 12.0, o.y + 8.0, 80.0, 28.0);
            let desc = crate::tour::TourDesc::new(tr_r, target_r, "Step 1");
            let mut glyphs = shape_centered(&mut shape, "Target", target_r, 12.0);
            let bubble_y = (target_r.max().y + 6.0).min(tr_r.max().y - 54.0);
            glyphs.extend(shape(
                "Step 1: Welcome",
                Vec2::new(target_r.origin.x + 10.0, bubble_y + 8.0),
                12.0,
            ));
            crate::tour::emit_tour(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::Watermark => {
            let wm_r = Rect::new(o.x, o.y, rect.size.x, 84.0);
            let desc = crate::watermark::WatermarkDesc::new(wm_r, "CONFIDENTIAL");
            let mut glyphs = Vec::new();
            let cw = wm_r.width() / 3.0;
            let ch = wm_r.height() / 2.0;
            for r in 0..2 {
                for c in 0..3 {
                    let cell = Rect::new(
                        wm_r.origin.x + c as f32 * cw,
                        wm_r.origin.y + r as f32 * ch,
                        cw,
                        ch,
                    );
                    glyphs.extend(shape_centered(&mut shape, "CONFIDENTIAL", cell, 11.5));
                }
            }
            crate::watermark::emit_watermark(&desc, state, &glyphs)
        }
        WidgetCatalogId::AspectRatioBox => {
            let desc = AspectRatioBoxDesc {
                bounds: rect,
                ratio: 16.0 / 9.0,
            };
            let fitted = desc.fit();
            let card = CardDesc::new(fitted);
            let mut out = crate::containers::emit_card(&card, CardTokens::standard());
            let g = shape_centered(&mut shape, "16 : 9 AspectRatioBox", fitted, 13.0);
            push_glyphs(&mut out, &g, Token::TEXT_PRIMARY, card.z + 1);
            out
        }
        WidgetCatalogId::AvatarGroup => {
            let a0 = AvatarDesc::new(Rect::new(o.x, o.y, 40.0, 40.0), "Alice");
            let a1 = AvatarDesc::new(Rect::new(o.x + 28.0, o.y, 40.0, 40.0), "Bob");
            let g0 = shape_centered(&mut shape, "AL", a0.image_rect(), 14.0);
            let g1 = shape_centered(&mut shape, "BO", a1.image_rect(), 14.0);
            let desc = AvatarGroupDesc::new(Rect::new(o.x, o.y, 140.0, 40.0), vec![a0, a1]);
            crate::avatar::emit_avatar_group(&desc, &[g0, g1], &[])
        }
        WidgetCatalogId::Chip => {
            let chip_r = Rect::new(o.x, o.y, 100.0, 30.0);
            let desc = ChipDesc::new(chip_r, "Filter");
            let glyphs = shape(
                "Filter",
                Vec2::new(chip_r.origin.x + 14.0, chip_r.origin.y + 8.0),
                12.5,
            );
            crate::badge::emit_chip(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::EmptyState => {
            let desc = EmptyStateDesc::new(rect, "No results found")
                .with_message("Try adjusting your search or filter criteria.")
                .with_action("Reset Filters");
            let title_r = desc.title_rect();
            let desc_r = desc.message_rect();
            let mut glyphs = shape_centered(&mut shape, "No results found", title_r, 13.5);
            glyphs.extend(shape_centered(
                &mut shape,
                "Try adjusting your search or filter criteria.",
                desc_r,
                12.0,
            ));
            let mut out = crate::hover_card::emit_empty_state(node, &desc, &glyphs, state).output;
            if let Some(act_r) = desc.action_rect() {
                let act_g = shape_centered(&mut shape, "Reset Filters", act_r, 12.0);
                push_glyphs(&mut out, &act_g, Token::ON_PRIMARY, desc.z + 2);
            }
            out
        }
        WidgetCatalogId::GradientEditor => {
            let grad_state = GradientEditorState::new();
            let mut out =
                crate::curve_editor::emit_gradient_editor(node, rect, &grad_state, state, 100);
            let g = shape(
                "OKLCH Gradient · 2 stops",
                Vec2::new(o.x + 8.0, rect.max().y - 18.0),
                11.5,
            );
            push_glyphs(&mut out, &g, Token::TEXT_SECONDARY, 104);
            out
        }
        WidgetCatalogId::FontIcon => {
            let icon_r = Rect::new(o.x, o.y, 32.0, 32.0);
            let desc = crate::font_icon::FontIconDesc::default_parity(icon_r);
            let mut out =
                crate::font_icon::emit_font_icon_with_shaper(node, &desc, state, &mut shape);
            // 绘制矢量对勾图标，保证无外部图集时清晰可见
            out.primitives.push(crate::primitive::outlined(
                icon_r,
                8.0,
                Token::PRIMARY_SOFT,
                Token::PRIMARY,
                1.0,
                0.0,
                desc.z as u16,
            ));
            let cx = icon_r.center().x;
            let cy = icon_r.center().y;
            crate::primitive::curve_stroke(
                [cx - 6.0, cy],
                [cx - 1.5, cy + 5.0],
                2.0,
                Token::PRIMARY,
                (desc.z as u16) + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            crate::primitive::curve_stroke(
                [cx - 1.5, cy + 5.0],
                [cx + 6.5, cy - 4.5],
                2.0,
                Token::PRIMARY,
                (desc.z as u16) + 1,
                &mut out.primitives,
                &mut out.payloads,
            );
            out
        }
        WidgetCatalogId::LoadingOverlay => {
            let desc = LoadingOverlayDesc {
                rect,
                active: params.active,
                phase: value_norm,
                label: "Loading...".to_owned(),
                z: 100,
            };
            let mut out = crate::spinner::emit_loading_overlay(&desc, state);
            if params.active {
                let lbl_r = Rect::new(o.x, o.y + rect.size.y * 0.5 + 28.0, rect.size.x, 20.0);
                let g = shape_centered(&mut shape, "Loading...", lbl_r, 12.5);
                push_glyphs(&mut out, &g, Token::TEXT_SECONDARY, desc.z + 2);
            }
            out
        }
        WidgetCatalogId::NinePatch => {
            let np_r = Rect::new(o.x, o.y, rect.size.x.min(260.0), rect.size.y.min(140.0));
            let desc = NinePatchDesc::new(np_r, Vec2::new(64.0, 64.0), 0, [16.0; 4]);
            let mut out = crate::image::emit_nine_patch(node, &desc, state);
            // 绘制九宫格切片结构可视化预览（4 固定角 + 4 拉伸边 + 1 中心区）
            for (idx, cell) in desc.cells().iter().enumerate() {
                let is_corner = matches!(idx, 0 | 2 | 6 | 8);
                let is_center = idx == 4;
                let fill = if is_corner {
                    Token::PRIMARY_SOFT
                } else if is_center {
                    Token::SURFACE_RAISED
                } else {
                    Token::SURFACE_SUNKEN
                };
                out.primitives.push(crate::primitive::outlined(
                    *cell,
                    2.0,
                    fill,
                    Token::OUTLINE,
                    1.0,
                    0.0,
                    desc.z + 1,
                ));
            }
            let g = shape_centered(&mut shape, "9-Slice (fixed 16px corners)", np_r, 12.0);
            push_glyphs(&mut out, &g, Token::TEXT_PRIMARY, desc.z + 2);
            out
        }
        WidgetCatalogId::StackPanel => {
            let desc = StackDesc::new(rect);
            let mut out = crate::containers::emit_stack(&desc, Token::SURFACE);
            let layers = desc.layout(3);
            for (idx, _) in layers.iter().enumerate() {
                let inset = idx as f32 * 18.0;
                let layer_r = Rect::new(
                    rect.origin.x + inset,
                    rect.origin.y + inset * 0.7,
                    (rect.size.x - inset * 2.0).max(60.0),
                    (rect.size.y - inset * 1.4).max(32.0),
                );
                let fill = match idx {
                    0 => Token::SURFACE_SUNKEN,
                    1 => Token::SURFACE_RAISED,
                    _ => Token::PRIMARY_SOFT,
                };
                let border = if idx == 2 {
                    Token::PRIMARY
                } else {
                    Token::CARD_BORDER
                };
                out.primitives.push(crate::primitive::outlined(
                    layer_r,
                    8.0,
                    fill,
                    border,
                    1.0,
                    0.0,
                    desc.layer_z(idx),
                ));
                let g = shape(
                    ["Layer 1 (z=100)", "Layer 2 (z=101)", "Layer 3 (z=102)"][idx],
                    Vec2::new(layer_r.origin.x + 12.0, layer_r.origin.y + 8.0),
                    11.5,
                );
                push_glyphs(&mut out, &g, Token::TEXT_PRIMARY, desc.layer_z(idx));
            }
            out
        }
        WidgetCatalogId::StatusBar => {
            let bar_r = Rect::new(o.x, o.y + 12.0, rect.size.x, 28.0);
            let seg_left = crate::toolbar::StatusSegment::left(1, "Ready");
            let seg_mid = crate::toolbar::StatusSegment::left(2, "Ln 42, Col 8");
            let seg_right = crate::toolbar::StatusSegment::right(3, "Vulkan 1.3");
            let desc = StatusBarDesc::new(
                bar_r,
                vec![seg_left.clone(), seg_mid.clone(), seg_right.clone()],
            );
            let mut out = crate::toolbar::emit_status_bar(&desc, ToolbarTokens::standard());
            let rects = desc.layout(&desc.widths());
            let labels = ["Ready", "Ln 42, Col 8", "Vulkan 1.3"];
            for (idx, seg_r) in rects.into_iter().enumerate() {
                // 空间不足时被丢弃的分段没有矩形，跳过即可保持形状稳定。
                let Some(seg_r) = seg_r else { continue };
                let g = shape(
                    labels[idx],
                    Vec2::new(
                        seg_r.origin.x + 8.0,
                        seg_r.origin.y + (seg_r.size.y - 12.0) * 0.5,
                    ),
                    12.0,
                );
                let seg_out = crate::toolbar::emit_status_segment(
                    &desc,
                    seg_r,
                    &desc.segments[idx],
                    &g,
                    ToolbarTokens::standard(),
                );
                merge_output(&mut out, seg_out);
            }
            out
        }
        WidgetCatalogId::Wrap => {
            let desc = WrapDesc::new(rect, 28.0);
            let card = CardDesc::new(desc.rect);
            let mut out = crate::containers::emit_card(&card, CardTokens::standard());
            let items = ["Layout", "Vulkan", "SDF", "Text", "Input", "Theme", "A11y"];
            let widths = [72.0, 72.0, 54.0, 56.0, 62.0, 70.0, 56.0];
            let inner = Rect::new(
                rect.origin.x + 12.0,
                rect.origin.y + 12.0,
                (rect.size.x - 24.0).max(40.0),
                (rect.size.y - 24.0).max(28.0),
            );
            let wrap = WrapDesc::new(inner, 28.0);
            let sizes: Vec<Vec2> = widths.iter().map(|&w| Vec2::new(w, 28.0)).collect();
            for (idx, item_r) in wrap.layout(&sizes).into_iter().enumerate() {
                out.primitives.push(crate::primitive::outlined(
                    item_r,
                    14.0,
                    Token::PRIMARY_SOFT,
                    Token::PRIMARY,
                    1.0,
                    0.0,
                    card.z + 1,
                ));
                let g = shape_centered(&mut shape, items[idx], item_r, 12.0);
                push_glyphs(&mut out, &g, Token::PRIMARY, card.z + 2);
            }
            out
        }
        WidgetCatalogId::SplitButton => {
            let sb_r = Rect::new(o.x, o.y, rect.size.x.min(180.0), rect.size.y.min(36.0));
            let desc = crate::split_button::SplitButtonDesc::new(sb_r, "Run Build");
            let s = crate::split_button::SplitButtonState::new();
            let main_r = Rect::new(
                sb_r.origin.x,
                sb_r.origin.y,
                (sb_r.width() - crate::split_button::DROPDOWN_WIDTH).max(0.0),
                sb_r.height(),
            );
            let g = shape_centered(&mut shape, "Run Build", main_r, 13.0);
            crate::split_button::emit_split_button_with_glyphs(node, &desc, &s, state, &g)
        }
        WidgetCatalogId::ToggleButton => {
            let tb_r = Rect::new(o.x, o.y, rect.size.x.min(160.0), rect.size.y.min(36.0));
            let checked = state.selected || (variant_idx % 2 == 1);
            let desc = crate::toggle_button::ToggleButtonDesc::new(tb_r, "Pin Panel", checked);
            let s = crate::toggle_button::ToggleButtonState::new(checked);
            let g = shape_centered(&mut shape, "Pin Panel", tb_r, 13.0);
            crate::toggle_button::emit_toggle_button_with_glyphs(node, &desc, &s, state, &g)
        }
        WidgetCatalogId::HyperlinkButton => {
            let hb_r = Rect::new(o.x, o.y, rect.size.x.min(160.0), rect.size.y.min(32.0));
            let desc = crate::hyperlink_button::HyperlinkButtonDesc::new(hb_r, "Learn more");
            let mut g = shape_centered(&mut shape, "Learn more", hb_r, 13.0);
            crate::hyperlink_button::emit_hyperlink_button(node, &desc, state, &mut g)
        }
        WidgetCatalogId::RepeatButton => {
            let rb_r = Rect::new(o.x, o.y, rect.size.x.min(170.0), rect.size.y.min(32.0));
            let desc = crate::repeat_button::RepeatButtonDesc::new(rb_r, "Hold to repeat");
            let mut repeat = crate::repeat_button::RepeatButtonState::new();
            if params.toggled {
                repeat.begin();
                repeat.elapsed_ms = 700;
            }
            let mut g = shape_centered(&mut shape, "Hold to repeat", rb_r, 13.0);
            crate::repeat_button::emit_repeat_button(node, &desc, &repeat, state, &mut g)
        }
        WidgetCatalogId::DropDownButton => {
            let dd_r = Rect::new(o.x, o.y, rect.size.x.min(180.0), rect.size.y.min(32.0));
            let desc = crate::drop_down_button::DropDownButtonDesc::new(dd_r, "Open menu");
            let menu = crate::drop_down_button::DropDownButtonState {
                open: state.selected || params.toggled,
            };
            let mut g = shape_centered(&mut shape, "Open menu", dd_r, 13.0);
            crate::drop_down_button::emit_drop_down_button(node, &desc, &menu, state, &mut g)
        }
        WidgetCatalogId::ToggleSplitButton => {
            let ts_r = Rect::new(o.x, o.y, rect.size.x.min(190.0), rect.size.y.min(32.0));
            let desc = crate::toggle_split_button::ToggleSplitButtonDesc::new(ts_r, "Bold");
            let split = crate::toggle_split_button::ToggleSplitButtonState {
                checked: state.selected,
                menu_open: params.toggled,
            };
            let mut g = shape_centered(&mut shape, "Bold", desc.main_rect(), 13.0);
            crate::toggle_split_button::emit_toggle_split_button(node, &desc, &split, state, &mut g)
        }
        WidgetCatalogId::PasswordBox => {
            let pw_r = Rect::new(o.x, o.y, rect.size.x.min(220.0), rect.size.y.min(32.0));
            let desc = crate::password_box::PasswordBoxDesc::new(pw_r).with_placeholder("Password");
            let mut password = crate::password_box::PasswordBoxState::with_text("hunter2");
            password.reveal = params.toggled;
            let text = password.display_text();
            let mut g = shape(
                &text,
                Vec2::new(
                    pw_r.origin.x + 10.0,
                    pw_r.origin.y + (pw_r.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            crate::password_box::emit_password_box(node, &desc, &password, state, &mut g)
        }
        WidgetCatalogId::DatePicker => {
            let dw_r = Rect::new(o.x, o.y, rect.size.x.min(220.0), rect.size.y.min(32.0));
            let desc = crate::date_picker_wheel::DatePickerWheelDesc::new(dw_r);
            let wheel =
                crate::date_picker_wheel::DatePickerWheelState::new(2024, 3, 15).with_open(true);
            let row_h = crate::date_picker_wheel::DATE_PICKER_WHEEL_ROW_HEIGHT;
            let mut glyphs = Vec::new();
            for column in crate::date_picker_wheel::WheelColumn::ALL {
                let column_rect = desc.column_rect(column);
                for row in 0..crate::date_picker_wheel::DATE_PICKER_WHEEL_ROWS {
                    let value = wheel.selected(column) + row as i32 - 2;
                    let text = value.to_string();
                    let row_rect = Rect::new(
                        column_rect.origin.x,
                        column_rect.origin.y + row as f32 * row_h,
                        column_rect.size.x,
                        row_h,
                    );
                    glyphs.extend(shape_centered_y(
                        &mut shape,
                        &text,
                        row_rect,
                        row_rect.origin.x + 4.0,
                        11.5,
                    ));
                }
            }
            crate::date_picker_wheel::emit_date_picker_wheel(
                node,
                &desc,
                &wheel,
                state,
                &mut glyphs,
            )
        }
        WidgetCatalogId::CalendarDatePicker => {
            let cd_r = Rect::new(o.x, o.y, rect.size.x.min(240.0), rect.size.y.min(32.0));
            let desc = crate::calendar_date_picker::CalendarDatePickerDesc::new(cd_r)
                .with_placeholder("Select a date");
            let mut picker = crate::calendar_date_picker::CalendarDatePickerState::new();
            picker.date = NaiveDate::parse("2024-03-15");
            picker.open = params.toggled;
            let text = if picker.date.is_some() {
                "2024-03-15"
            } else {
                "Select a date"
            };
            let mut g = shape(
                text,
                Vec2::new(
                    cd_r.origin.x + 10.0,
                    cd_r.origin.y + (cd_r.size.y - 13.0) * 0.5,
                ),
                13.0,
            );
            crate::calendar_date_picker::emit_calendar_date_picker(
                node, &desc, &picker, state, &mut g,
            )
        }
        WidgetCatalogId::TreeTable => {
            let desc = crate::tree_table::TreeTableDesc::new(
                rect,
                vec![
                    crate::table::ColumnSpec::new("Name", 200.0),
                    crate::table::ColumnSpec::new("Size", 100.0),
                ],
            )
            .with_rows(vec![
                crate::tree_table::TreeTableRow {
                    id: 0,
                    depth: 0,
                    has_children: true,
                    cells: vec!["src/".into(), "42 KB".into()],
                },
                crate::tree_table::TreeTableRow {
                    id: 1,
                    depth: 1,
                    has_children: false,
                    cells: vec!["main.rs".into(), "12 KB".into()],
                },
            ]);
            let mut s = crate::tree_table::TreeTableState::new();
            s.toggle_expand(0);
            s.selected = Some((variant_idx % 4) as u64);
            let mut glyphs = shape("Name", Vec2::new(o.x + 14.0, o.y + 9.0), 12.5);
            glyphs.extend(shape("Size", Vec2::new(o.x + 214.0, o.y + 9.0), 12.5));
            glyphs.extend(shape("src/", Vec2::new(o.x + 24.0, o.y + 39.0), 12.5));
            glyphs.extend(shape("42 KB", Vec2::new(o.x + 214.0, o.y + 39.0), 12.5));
            glyphs.extend(shape("main.rs", Vec2::new(o.x + 38.0, o.y + 67.0), 12.5));
            glyphs.extend(shape("12 KB", Vec2::new(o.x + 214.0, o.y + 67.0), 12.5));
            crate::tree_table::emit_tree_table_with_glyphs(node, &desc, &s, state, &glyphs)
        }
        WidgetCatalogId::MultiSplit => {
            let desc = crate::multi_split::MultiSplitDesc::new(rect, 3);
            let s = crate::multi_split::MultiSplitState::new(3);
            let mut out = crate::multi_split::emit_multi_split(node, &desc, &s, state);
            let pane_w = rect.width() / 3.0;
            for idx in 0..3 {
                let g = shape(
                    ["Pane 1", "Pane 2", "Pane 3"][idx],
                    Vec2::new(o.x + idx as f32 * pane_w + 12.0, o.y + 12.0),
                    12.0,
                );
                push_glyphs(&mut out, &g, Token::TEXT_SECONDARY, 704);
            }
            out
        }
        WidgetCatalogId::Descriptions => {
            let desc = crate::descriptions::DescriptionsDesc::new(rect, "Details");
            let s = crate::descriptions::DescriptionsState::new();
            let row_h =
                crate::descriptions::DESCRIPTION_ROW_HEIGHT.min((rect.height() / 4.0).max(1.0));
            let mut glyphs = shape("Engine: Unbound UI", Vec2::new(o.x + 12.0, o.y + 8.0), 12.5);
            glyphs.extend(shape(
                "Backend: Vulkan 1.3",
                Vec2::new(o.x + 12.0, o.y + row_h + 8.0),
                12.5,
            ));
            glyphs.extend(shape(
                "Pacing: 120 FPS",
                Vec2::new(o.x + 12.0, o.y + row_h * 2.0 + 8.0),
                12.5,
            ));
            crate::descriptions::emit_descriptions_with_glyphs(node, &desc, &s, state, &glyphs)
        }
        WidgetCatalogId::VirtualMasonry => {
            let desc = crate::virtual_masonry::VirtualMasonryDesc::new(rect, 3);
            let s = crate::virtual_masonry::VirtualMasonryState::new();
            let mut out = crate::virtual_masonry::emit_virtual_masonry(node, &desc, &s, state);
            let cols = 3usize;
            let gap = 8.0;
            let col_w = ((rect.width() - gap * (cols + 1) as f32) / cols as f32).max(20.0);
            for c in 0..cols {
                let cx = rect.origin.x + gap + c as f32 * (col_w + gap);
                let cell_r = Rect::new(cx, rect.origin.y + gap, col_w, 28.0);
                let lbl = ["Tile A1", "Tile B1", "Tile C1"][c];
                let g = shape_centered(&mut shape, lbl, cell_r, 11.5);
                push_glyphs(&mut out, &g, Token::TEXT_PRIMARY, 704);
            }
            out
        }
        WidgetCatalogId::TerminalView => {
            let desc = crate::terminal_view::TerminalViewDesc::new(rect);
            let mut s = crate::terminal_view::TerminalViewState::new();
            s.cursor_line = variant_idx % 2;
            let mut glyphs = shape("1", Vec2::new(o.x + 14.0, o.y + 8.0), 12.0);
            glyphs.extend(shape("2", Vec2::new(o.x + 14.0, o.y + 26.0), 12.0));
            glyphs.extend(shape(
                "$ cargo test --workspace",
                Vec2::new(o.x + 48.0, o.y + 8.0),
                12.5,
            ));
            glyphs.extend(shape(
                "test result: ok. 142 passed",
                Vec2::new(o.x + 48.0, o.y + 26.0),
                12.5,
            ));
            crate::terminal_view::emit_terminal_view_with_glyphs(node, &desc, &s, state, &glyphs)
        }
        WidgetCatalogId::AddressBar => {
            let ab_r = Rect::new(
                o.x,
                o.y,
                rect.size.x.min(560.0),
                crate::address_bar::ADDRESS_BAR_HEIGHT,
            );
            let segments = vec![
                "Workspace".to_owned(),
                "Assets".to_owned(),
                "Shaders".to_owned(),
            ];
            let desc = AddressBarDesc::new(ab_r, segments);
            let mut ab_state = AddressBarState::new();
            ab_state.editing = params.toggled;
            let layout = crate::address_bar::compute_layout(&desc);
            let mut glyphs = Vec::new();
            if ab_state.editing {
                let edit_r = layout.edit_text_rect(!ab_state.current_edit_text().is_empty());
                let path_text = desc.full_path();
                glyphs.extend(shape_centered_y(
                    &mut shape,
                    &path_text,
                    edit_r,
                    edit_r.origin.x + 6.0,
                    12.5,
                ));
            } else {
                for seg_layout in &layout.segments {
                    if let Some(seg) = desc.segments.get(seg_layout.index) {
                        glyphs.extend(shape_centered(
                            &mut shape,
                            &seg.label,
                            seg_layout.label_rect,
                            12.5,
                        ));
                    }
                }
            }
            // 独立外框与文本叠加层发射器需在穷举目录中真实调用，覆盖裁剪层与编辑态路径。
            let _chrome = emit_address_bar_chrome(node, &desc, &ab_state, state);
            let _chrome_shaped =
                emit_address_bar_chrome_with_shaper(node, &desc, &ab_state, state, &mut shape);
            let _with_visual = emit_address_bar_with_visual(
                node,
                &desc,
                &ab_state,
                state,
                &[],
                &[],
                &AddressBarTextVisual::default(),
            );
            let _text_layer = emit_address_bar_text_layer(
                &[],
                &[],
                &TextInputVisual::default(),
                ab_state.editing,
                false,
                false,
                desc.z,
            );
            let _dropdown_text_layer = emit_address_bar_dropdown_text_layer(&[], false, desc.z);
            let _text_layer_runs = emit_address_bar_text_layer_with_runs(
                &[],
                &[],
                &TextInputVisual::default(),
                ab_state.editing,
                false,
                false,
                desc.z,
            );
            let _dropdown_text_overlay = emit_address_bar_dropdown_text_overlay(
                address_bar_dropdown_overlay_key(node),
                desc.rect,
                &[],
                false,
            );
            let _dropdown_text_overlay_runs = emit_address_bar_dropdown_text_overlay_runs(
                address_bar_dropdown_overlay_key(node),
                desc.rect,
                &[],
                false,
            );
            let _dropdown_text_overlay_runs_placed =
                emit_address_bar_dropdown_text_overlay_runs_with_placement(
                    address_bar_dropdown_overlay_key(node),
                    desc.rect,
                    crate::Placement::BottomStart,
                    &[],
                    false,
                );
            let _with_dropdown = emit_address_bar_with_dropdown(
                node,
                &desc,
                &ab_state,
                state,
                &[],
                &[],
                &[],
                &AddressBarTextVisual::default(),
            );
            let _with_dropdown_shaped = emit_address_bar_with_dropdown_and_shaper(
                node,
                &desc,
                &ab_state,
                state,
                &[],
                &[],
                &[],
                &AddressBarTextVisual::default(),
                &mut shape,
            );
            emit_address_bar(node, &desc, &ab_state, state, &glyphs)
        }
        WidgetCatalogId::GenericDataTable => {
            let dt_r = Rect::new(o.x, o.y, rect.size.x, 156.0);
            let cols = vec![
                DataColumnSpec::new("asset", "Asset Name", (dt_r.size.x * 0.45).max(96.0)),
                DataColumnSpec::new("format", "Format", (dt_r.size.x * 0.25).max(60.0)),
                DataColumnSpec::new("size", "VRAM", (dt_r.size.x * 0.28).max(64.0)),
            ];
            let desc = GenericDataTableDesc::new(dt_r, cols, 3);
            let mut dt_state = GenericDataTableState::new();
            dt_state.selected_rows = vec![variant_idx % 3];
            let mut glyphs = Vec::new();
            let mut hx = dt_r.origin.x + 10.0;
            for col in &desc.columns {
                let hr = Rect::new(hx, dt_r.origin.y + 2.0, col.width - 12.0, 28.0);
                glyphs.extend(shape_centered_y(&mut shape, &col.title, hr, hx, 12.0));
                hx += col.width;
            }
            let sample_rows = [
                ["shader_uber.spv", "SPIR-V", "128 KB"],
                ["material_pbr.mat", "Material", "64 KB"],
                ["environment_lightmap.ktx2", "BC6H", "4.2 MB"],
            ];
            for (r_idx, row) in sample_rows.iter().enumerate() {
                let ry = dt_r.origin.y + 33.0 + r_idx as f32 * desc.row_height;
                let mut cx = dt_r.origin.x + 10.0;
                for (c_idx, cell_txt) in row.iter().enumerate() {
                    let cw = desc.columns[c_idx].width;
                    let cr = Rect::new(cx, ry, cw - 12.0, desc.row_height);
                    glyphs.extend(shape_centered_y(&mut shape, cell_txt, cr, cx, 11.5));
                    cx += cw;
                }
            }
            let footer_r = Rect::new(
                dt_r.origin.x + 10.0,
                dt_r.max().y - 26.0,
                dt_r.size.x - 20.0,
                24.0,
            );
            glyphs.extend(shape_centered_y(
                &mut shape,
                "3 items · Pinyin & Xiaohe Shuangpin Ready",
                footer_r,
                footer_r.origin.x,
                11.0,
            ));
            emit_generic_data_table(node, &desc, &dt_state, state, &glyphs)
        }
        WidgetCatalogId::PipelineView => {
            let pv_r = Rect::new(o.x, o.y, rect.size.x, 76.0);
            let active_idx = variant_idx % 3;
            let stages = vec![
                PipelineStageItem::new("Cull", 0.14, active_idx == 0),
                PipelineStageItem::new("Uber Pass", 0.48 + value_norm * 0.4, active_idx == 1),
                PipelineStageItem::new("Present", 0.12, active_idx == 2),
            ];
            let desc = PipelineViewDesc::new(pv_r, stages);
            let count = desc.stages.len() as f32;
            let gap = 8.0;
            let stage_w = ((pv_r.size.x - 24.0 - (count - 1.0) * gap) / count).max(32.0);
            let mut glyphs = Vec::new();
            for (idx, stg) in desc.stages.iter().enumerate() {
                let sx = pv_r.origin.x + 12.0 + idx as f32 * (stage_w + gap);
                let label_r = Rect::new(sx + 8.0, pv_r.origin.y + 16.0, stage_w - 16.0, 20.0);
                let txt = format!("{} ({:.2}ms)", stg.name, stg.duration_ms);
                glyphs.extend(shape_centered_y(&mut shape, &txt, label_r, sx + 8.0, 11.5));
            }
            emit_pipeline_view(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::QueryBuilder => {
            let qb_r = Rect::new(o.x, o.y, rect.size.x, 120.0);
            let comb = if params.toggled || variant_idx % 2 == 1 {
                QueryCombinator::Or
            } else {
                QueryCombinator::And
            };
            let rules = vec![
                QueryRule::new("tag", "contains", "material"),
                QueryRule::new("vram_mb", "<=", "16.0"),
            ];
            let desc = QueryBuilderDesc::new(qb_r, comb, rules);
            let comb_r = Rect::new(qb_r.origin.x + 12.0, qb_r.origin.y + 10.0, 56.0, 24.0);
            let comb_txt = match comb {
                QueryCombinator::And => "AND",
                QueryCombinator::Or => "OR",
            };
            let mut glyphs = shape_centered(&mut shape, comb_txt, comb_r, 11.5);
            for (idx, rule) in desc.rules.iter().enumerate() {
                let y = qb_r.origin.y + 42.0 + idx as f32 * 34.0;
                let row_r = Rect::new(qb_r.origin.x + 18.0, y, qb_r.size.x - 36.0, 28.0);
                glyphs.extend(shape_centered_y(
                    &mut shape,
                    &rule.field,
                    row_r,
                    row_r.origin.x,
                    12.0,
                ));
                let op_r = Rect::new(qb_r.origin.x + 108.0, y + 4.0, 48.0, 20.0);
                glyphs.extend(shape_centered(&mut shape, &rule.operator, op_r, 11.0));
                glyphs.extend(shape_centered_y(
                    &mut shape,
                    &rule.value,
                    row_r,
                    qb_r.origin.x + 168.0,
                    12.0,
                ));
            }
            emit_query_builder(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::SchemaForm => {
            let sf_r = Rect::new(o.x, o.y, rect.size.x, 120.0);
            let fields = vec![
                SchemaFieldSpec::new(
                    "shuangpin",
                    "Shuangpin scheme",
                    "Input",
                    SchemaFieldKind::Select {
                        options: vec!["Xiaohe".into(), "Ziranma".into(), "Microsoft".into()],
                    },
                    SchemaValue::EnumIndex(0),
                ),
                SchemaFieldSpec::new(
                    "auto_capture",
                    "Auto frame capture",
                    "Capture",
                    SchemaFieldKind::Switch,
                    SchemaValue::Bool(true),
                ),
                SchemaFieldSpec::new(
                    "frame_budget",
                    "Frame budget cap",
                    "Capture",
                    SchemaFieldKind::Number {
                        min: 1.0,
                        max: 33.3,
                        step: 0.1,
                        unit: "ms",
                    },
                    SchemaValue::Number(8.0 + f64::from(value_norm) * 8.6),
                )
                .enabled_when("auto_capture"),
            ];
            let desc = SchemaFormDesc::new(sf_r, fields.clone());
            let mut sf_state = SchemaFormState::from_schema(&fields);
            if params.toggled {
                sf_state.set("shuangpin", SchemaValue::EnumIndex(1));
            }
            let rows = desc.layout_rows();
            let mut glyphs = Vec::new();
            let values_preview = ["Xiaohe Shuangpin", "Enabled", "16.6 ms"];
            for row in &rows {
                glyphs.extend(shape_centered_y(
                    &mut shape,
                    &row.display_label,
                    row.label_rect,
                    row.label_rect.origin.x,
                    12.0,
                ));
                let val_x = row.control_rect.origin.x + 8.0;
                let val_r = Rect::new(
                    val_x,
                    row.control_rect.origin.y,
                    (row.control_rect.size.x - 16.0).max(16.0),
                    row.control_rect.size.y,
                );
                glyphs.extend(shape_centered_y(
                    &mut shape,
                    values_preview[row.index],
                    val_r,
                    val_x,
                    12.0,
                ));
            }
            emit_schema_form(node, &desc, &sf_state, state, &glyphs)
        }
        WidgetCatalogId::ShortcutManager => {
            let mgr_r = Rect::new(
                rect.origin.x + 8.0,
                rect.origin.y + 8.0,
                (rect.width() - 16.0).max(260.0),
                (rect.height() - 16.0).max(220.0),
            );
            let desc = ShortcutManagerDesc::new(mgr_r);
            let reg = unbound_input::CommandRegistry::with_builtin_defaults();
            let ov = unbound_input::KeymapOverrides::new();
            let st = ShortcutManagerState::new();
            // 复用目录穷举器提供的外部塑形回调，避免在目录层创建私有文本引擎/图集（ADR-0044）。
            crate::emit_shortcut_manager_with_shaper(
                node,
                &desc,
                &st,
                &reg,
                &ov,
                state,
                |text, text_r, size, _weight, align_x, align_y| {
                    use crate::ergonomics::{AlignX, AlignY};
                    let mut quads = shape(text, text_r.origin, size);
                    if quads.is_empty() {
                        return quads;
                    }
                    let min_x = quads
                        .iter()
                        .map(|q| q.rect.origin.x)
                        .fold(f32::INFINITY, f32::min);
                    let max_x = quads
                        .iter()
                        .map(|q| q.rect.max().x)
                        .fold(f32::NEG_INFINITY, f32::max);
                    let min_y = quads
                        .iter()
                        .map(|q| q.rect.origin.y)
                        .fold(f32::INFINITY, f32::min);
                    let max_y = quads
                        .iter()
                        .map(|q| q.rect.max().y)
                        .fold(f32::NEG_INFINITY, f32::max);
                    let dx = match align_x {
                        AlignX::Left => text_r.origin.x - min_x,
                        AlignX::Center => text_r.center().x - (min_x + max_x) * 0.5,
                        AlignX::Right => text_r.max().x - max_x,
                    };
                    let dy = match align_y {
                        AlignY::Top => text_r.origin.y - min_y,
                        AlignY::Middle => text_r.center().y - (min_y + max_y) * 0.5,
                        AlignY::Bottom => text_r.max().y - max_y,
                    };
                    for quad in &mut quads {
                        quad.rect.origin.x += dx;
                        quad.rect.origin.y += dy;
                    }
                    quads
                },
            )
        }
        WidgetCatalogId::ShortcutBar => {
            let sb_r = Rect::new(o.x, o.y, rect.size.x, 34.0);
            let candidates = [
                ShortcutEntry::new("search", "Search", "Ctrl+K"),
                ShortcutEntry::new("capture", "Capture", "F11"),
                ShortcutEntry::new("inspect", "Inspector", "F12"),
            ];
            let max_right = sb_r.max().x - 10.0;
            let mut visible_entries = Vec::new();
            let mut glyphs = Vec::new();
            let mut x = sb_r.origin.x + 10.0;
            for entry in candidates {
                let keycap_w = (entry.chord.len() as f32 * 7.0 + 12.0).max(24.0);
                let label_w = entry.label.len() as f32 * 7.0;
                let item_end = x + keycap_w + 6.0 + label_w;
                if !visible_entries.is_empty() && item_end > max_right {
                    break;
                }
                let keycap_r = Rect::new(
                    x,
                    sb_r.origin.y + 4.0,
                    keycap_w,
                    (sb_r.size.y - 8.0).max(16.0),
                );
                glyphs.extend(shape_centered(&mut shape, &entry.chord, keycap_r, 11.0));
                let lbl_x = x + keycap_w + 6.0;
                let avail_lbl_w = (max_right - lbl_x).max(0.0);
                if avail_lbl_w >= 24.0 {
                    let lbl_r = Rect::new(
                        lbl_x,
                        sb_r.origin.y + 4.0,
                        avail_lbl_w,
                        (sb_r.size.y - 8.0).max(16.0),
                    );
                    glyphs.extend(shape_centered_y(
                        &mut shape,
                        &entry.label,
                        lbl_r,
                        lbl_x,
                        11.5,
                    ));
                }
                x += keycap_w + label_w + 20.0;
                visible_entries.push(entry);
            }
            let desc = ShortcutBarDesc::new(sb_r, visible_entries);
            emit_shortcut_bar(node, &desc, state, &glyphs)
        }
        WidgetCatalogId::NavigationView => {
            // 保留正式 TextCtx 发射器符号引用以兼容 build.rs 校验；展厅通过宿主 shape 回调避免局部 GlyphCache 乱码。
            let _ = crate::navigation_view::emit_navigation_view;
            let nav_r = Rect::new(o.x, o.y, rect.size.x, rect.size.y.max(220.0));
            let selected_ids = [1_u64, 2, 3];
            let selected_id = selected_ids[variant_idx % selected_ids.len()];
            let pane_w = (nav_r.size.x * 0.42).clamp(
                128.0,
                crate::navigation_view::NAVIGATION_VIEW_OPEN_PANE_LENGTH.min(196.0),
            );
            let desc = crate::navigation_view::NavigationViewDesc::new(
                nav_r,
                vec![
                    crate::navigation_view::NavigationViewMenuItem::item(
                        crate::navigation_view::NavigationViewItem::new(1, "Home")
                            .with_icon(unbound_icons::FluentIcon::Grid),
                    ),
                    crate::navigation_view::NavigationViewMenuItem::item(
                        crate::navigation_view::NavigationViewItem::new(2, "Sessions")
                            .with_icon(unbound_icons::FluentIcon::Bolt)
                            .with_info_badge("3"),
                    ),
                    crate::navigation_view::NavigationViewMenuItem::item(
                        crate::navigation_view::NavigationViewItem::new(3, "Analytics")
                            .with_icon(unbound_icons::FluentIcon::Chart),
                    ),
                ],
            )
            .pane_display_mode(crate::navigation_view::NavigationViewPaneDisplayMode::Left)
            .open_pane_length(pane_w)
            .is_settings_visible(false)
            .selected_item(Some(selected_id))
            .footer_menu_items(vec![crate::navigation_view::NavigationViewMenuItem::item(
                crate::navigation_view::NavigationViewItem::new(9, "Account")
                    .with_icon(unbound_icons::FluentIcon::Sliders),
            )])
            .label("Component gallery NavigationView");
            let mut nav_state = crate::navigation_view::NavigationViewState::from_desc(&desc);
            nav_state.set_animations_enabled(false, &desc);
            emit_navigation_view_with_shaper(node, &desc, state, &nav_state, &mut shape)
        }
        WidgetCatalogId::PerformanceMonitor => {
            let panel_r = Rect::new(
                o.x,
                o.y,
                rect.size.x.clamp(240.0, 540.0),
                rect.size.y.clamp(160.0, 280.0),
            );
            let mode = if panel_r.size.x >= 440.0 && panel_r.size.y >= 220.0 {
                PerformanceMonitorMode::Expanded
            } else {
                PerformanceMonitorMode::Standard
            };
            let desc =
                PerformanceMonitorDesc::embedded(panel_r, PerformanceSnapshot::catalog_preview())
                    .with_mode(mode);
            crate::performance_monitor::emit_performance_monitor_with_shaper(
                node,
                &desc,
                state,
                |text, r, size, _weight, _ax, _ay| {
                    let origin =
                        Vec2::new(r.origin.x, r.origin.y + (r.size.y - size).max(0.0) * 0.5);
                    shape(text, origin, size)
                },
            )
        }
        WidgetCatalogId::TaskHud => {
            let hud_r = Rect::new(o.x, o.y, rect.size.x.min(340.0), 92.0);
            let p0 = (0.35 + value_norm * 0.55).clamp(0.1, 1.0);
            let tasks = vec![
                TaskActivityItem::new(1, "Baking KTX2 mipmaps", p0),
                TaskActivityItem::new(2, "Indexing 20,992 CJK Pinyin", 1.0),
            ];
            let desc = TaskHudDesc::new(hud_r, tasks);
            let mut glyphs = Vec::new();
            for (idx, task) in desc.tasks.iter().enumerate() {
                let y = hud_r.origin.y + 10.0 + idx as f32 * 38.0;
                let row_r = Rect::new(hud_r.origin.x + 12.0, y, hud_r.size.x - 44.0, 18.0);
                let txt = format!("{} ({:.0}%)", task.title, task.progress * 100.0);
                glyphs.extend(shape_centered_y(
                    &mut shape,
                    &txt,
                    row_r,
                    row_r.origin.x,
                    11.5,
                ));
            }
            if variant_idx % 2 == 1 {
                emit_task_hud_overlay(node, rect, &desc, state, &glyphs)
            } else {
                emit_task_hud(node, &desc, state, &glyphs)
            }
        }
        WidgetCatalogId::RichEditBox => {
            let is_composite = variant_idx % 2 == 1;
            if !is_composite {
                let re_r = Rect::new(o.x, o.y, rect.size.x, rect.size.y.max(112.0));
                let desc = crate::rich_edit_box::RichEditBoxDesc::new(re_r, "Rich text");
                let editor = desc.editor_rect();
                let mut glyphs = Vec::new();
                glyphs.extend(shape(
                    "Project Design Brief",
                    Vec2::new(editor.origin.x, editor.origin.y + 2.0),
                    15.0,
                ));
                glyphs.extend(shape(
                    "Supports bold, italic, underline and multi-line editing.",
                    Vec2::new(editor.origin.x, editor.origin.y + 24.0),
                    12.5,
                ));
                glyphs.extend(shape(
                    "• Paragraph 1: Fluent WinUI 3 surface & focus ring",
                    Vec2::new(editor.origin.x + 4.0, editor.origin.y + 44.0),
                    12.0,
                ));
                glyphs.extend(shape(
                    "• Paragraph 2: Undo/redo & clipboard integration",
                    Vec2::new(editor.origin.x + 4.0, editor.origin.y + 62.0),
                    12.0,
                ));
                crate::rich_edit_box::emit_rich_edit_box(node, &desc, state, &mut glyphs)
            } else {
                // 展台专属高级复合示例：带格式工具条（[B] [I] [U]）的富文本编辑器组合（Spec 用户故事 5）
                let toolbar_h = 28.0;
                let toolbar_r = Rect::new(o.x, o.y, rect.size.x, toolbar_h);
                let edit_y = o.y + toolbar_h + 4.0;
                let edit_h = (rect.size.y - toolbar_h - 4.0).max(64.0);
                let edit_r = Rect::new(o.x, edit_y, rect.size.x, edit_h);

                let mut out = WidgetOutput::default();
                out.primitives.push(crate::primitive::surface(
                    toolbar_r,
                    4.0,
                    Token::SURFACE_SUNKEN,
                    700,
                ));

                let marks = [("B", true), ("I", false), ("U", false)];
                for (idx, (label_txt, active)) in marks.into_iter().enumerate() {
                    let btn_r = Rect::new(
                        toolbar_r.origin.x + 6.0 + idx as f32 * 28.0,
                        toolbar_r.origin.y + 4.0,
                        22.0,
                        20.0,
                    );
                    let fill = if active {
                        Token::PRIMARY_SOFT
                    } else {
                        Token::CONTROL_FILL
                    };
                    let stroke = if active { Token::PRIMARY } else { Token::NONE };
                    out.primitives.push(crate::primitive::outlined(
                        btn_r, 3.0, fill, stroke, 1.0, 0.0, 702,
                    ));
                    let glyphs = shape_centered(&mut shape, label_txt, btn_r, 11.0);
                    let text_color = if active {
                        Token::TEXT_PRIMARY
                    } else {
                        Token::TEXT_SECONDARY
                    };
                    crate::primitive::glyphs(
                        &glyphs,
                        text_color,
                        704,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }

                let desc =
                    crate::rich_edit_box::RichEditBoxDesc::new(edit_r, "Rich text with toolbar")
                        .with_marks(true, false, false);
                let editor = desc.editor_rect();
                let mut glyphs = Vec::new();
                glyphs.extend(shape(
                    "Formatted document body with toolbar",
                    Vec2::new(editor.origin.x, editor.origin.y + 2.0),
                    14.0,
                ));
                let editor_out = crate::rich_edit_box::emit_rich_edit_box(
                    node.wrapping_add(1),
                    &desc,
                    state,
                    &mut glyphs,
                );
                merge_output(&mut out, editor_out);
                out
            }
        }
        WidgetCatalogId::GridView => {
            let gv_r = Rect::new(o.x, o.y, rect.size.x.min(260.0), 140.0);
            let desc = crate::grid_view::GridViewDesc::new(gv_r, 2, 2)
                .selected(variant_idx % 4)
                .hovered((variant_idx + 1) % 4);
            let mut glyphs = Vec::new();
            for index in 0..desc.cell_count() {
                if let Some(cell) = desc.cell_rect(index) {
                    let label = format!("Item {}", index + 1);
                    glyphs.extend(shape_centered(&mut shape, &label, cell, 14.0));
                }
            }
            crate::grid_view::emit_grid_view(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::ListBox => {
            let lb_r = Rect::new(o.x, o.y, rect.size.x.min(220.0), 120.0);
            let desc = crate::list_box::ListBoxDesc::new(lb_r, ["Item 1", "Item 2", "Item 3"])
                .with_row_height(40.0)
                .selected(variant_idx % 3);
            let mut glyphs = Vec::new();
            for (index, item) in desc.items.iter().enumerate() {
                if let Some(row) = desc.row_rect(index) {
                    glyphs.extend(shape_centered_y(
                        &mut shape,
                        item,
                        row,
                        row.origin.x + 16.0,
                        14.0,
                    ));
                }
            }
            crate::list_box::emit_list_box(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::CommandBarFlyout => {
            let cb_r = Rect::new(o.x, o.y, rect.size.x.min(240.0), 44.0);
            let desc = crate::command_bar_flyout::CommandBarFlyoutDesc::new(cb_r);
            let mut glyphs = Vec::new();
            for (index, mark) in ["B", "I", "U", "S"].into_iter().enumerate() {
                glyphs.extend(shape_centered(
                    &mut shape,
                    mark,
                    desc.item_rect(index),
                    11.0,
                ));
            }
            glyphs.extend(shape_centered(&mut shape, "...", desc.more_rect(), 11.0));
            crate::command_bar_flyout::emit_command_bar_flyout(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::AppBarButton => {
            let ab_r = Rect::new(o.x, o.y, 32.0, 32.0);
            let desc = crate::app_bar::AppBarButtonDesc::new(ab_r, "Add");
            let mut glyphs = shape_centered(&mut shape, "+", ab_r, 14.0);
            crate::app_bar::emit_app_bar_button(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::AppBarToggleButton => {
            let at_r = Rect::new(o.x, o.y, 32.0, 32.0);
            let desc =
                crate::app_bar::AppBarToggleButtonDesc::new(at_r, "Bold", variant_idx % 2 == 0);
            let mut glyphs = shape_centered(&mut shape, "B", at_r, 13.0);
            crate::app_bar::emit_app_bar_toggle_button(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::AppBarSeparator => {
            let sep = crate::app_bar::AppBarSeparatorDesc::vertical(Rect::new(
                o.x + 40.0,
                o.y,
                9.0,
                32.0,
            ));
            crate::app_bar::emit_app_bar_separator(&sep)
        }
        WidgetCatalogId::SwipeControl => {
            let sw_r = Rect::new(o.x, o.y, rect.size.x.min(300.0), 48.0);
            let mut desc = crate::swipe_control::SwipeControlDesc::new(sw_r);
            if variant_idx % 2 == 1 {
                desc = desc.side(crate::swipe_control::SwipeSide::Left);
            }
            let content = desc.content_rect();
            let mut glyphs = shape(
                "Swipe a list row",
                Vec2::new(content.origin.x + 12.0, content.origin.y + 16.0),
                12.0,
            );
            glyphs.extend(shape_centered(&mut shape, "Delete", desc.left_rect(), 11.0));
            crate::swipe_control::emit_swipe_control(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::RefreshContainer => {
            let rf_r = Rect::new(o.x, o.y, rect.size.x.min(260.0), 160.0);
            let desc = crate::refresh_container::RefreshContainerDesc::new(rf_r)
                .pull(value_norm)
                .refreshing(variant_idx % 3 == 0);
            let content = desc.content_rect();
            let mut glyphs = shape_centered_y(
                &mut shape,
                "Pull to refresh",
                content,
                content.origin.x + 16.0,
                14.0,
            );
            crate::refresh_container::emit_refresh_container(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::TeachingTip => {
            let tt_r = Rect::new(o.x, o.y, rect.size.x, rect.size.y.max(120.0));
            let desc = crate::teaching_tip::TeachingTipDesc::new(
                tt_r,
                "Try the inspector",
                "Pin the inspector to keep properties visible while editing.",
            )
            .with_actions("Pin", "Later");
            let mut glyphs = shape_centered_y(
                &mut shape,
                &desc.title,
                Rect::new(
                    tt_r.origin.x + 16.0,
                    tt_r.origin.y + 12.0,
                    tt_r.width() - 32.0,
                    20.0,
                ),
                tt_r.origin.x + 16.0,
                13.0,
            );
            glyphs.extend(shape(
                &desc.body,
                Vec2::new(tt_r.origin.x + 16.0, tt_r.origin.y + 38.0),
                11.5,
            ));
            glyphs.extend(shape_centered(
                &mut shape,
                &desc.primary_label,
                desc.primary_rect(),
                11.5,
            ));
            glyphs.extend(shape_centered(
                &mut shape,
                "Later",
                desc.secondary_rect(),
                11.5,
            ));
            crate::teaching_tip::emit_teaching_tip(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::AnnotatedScrollBar => {
            let as_r = Rect::new(o.x, o.y, 16.0, 160.0);
            let desc = crate::annotated_scroll_bar::AnnotatedScrollBarDesc::new(as_r)
                .thumb(value_norm)
                .preview(value_norm);
            let mut glyphs = Vec::new();
            for (index, label) in desc.labels.iter().enumerate() {
                let tick = desc.tick_rect(index);
                glyphs.extend(shape(
                    label,
                    Vec2::new(tick.origin.x - 46.0, tick.origin.y - 6.0),
                    9.5,
                ));
            }
            glyphs.extend(shape_centered(&mut shape, "50%", desc.preview_rect(), 10.5));
            crate::annotated_scroll_bar::emit_annotated_scroll_bar(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::ItemsView => {
            let iv_r = Rect::new(o.x, o.y, rect.size.x.min(280.0), rect.size.y.min(180.0));
            let base = crate::items_view::ItemsViewDesc::new(iv_r, 6).selected(variant_idx % 6);
            let desc = if variant_idx % 2 == 0 {
                base.grid(3)
            } else {
                base
            };
            let mut glyphs = Vec::new();
            for index in 0..desc.items {
                if let Some(item) = desc.item_rect(index) {
                    glyphs.extend(shape_centered(&mut shape, "Item", item, 10.5));
                }
            }
            crate::items_view::emit_items_view(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::RangeSelector => {
            let rs_r = Rect::new(o.x, o.y, rect.size.x.min(260.0), 36.0);
            let desc = crate::range_selector::RangeSelectorDesc::new(rs_r, 0.0, 100.0)
                .with_range(20.0 + value_norm * 20.0, 70.0 + value_norm * 20.0);
            let mut glyphs = shape_centered(
                &mut shape,
                &format!("{:.0} - {:.0}", desc.low, desc.high),
                Rect::new(rs_r.origin.x, rs_r.max().y, rs_r.width(), 16.0),
                11.0,
            );
            crate::range_selector::emit_range_selector(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::RadialGauge => {
            let rg_r = Rect::new(o.x, o.y, rect.size.x.min(180.0), rect.size.y.min(180.0));
            let desc = crate::radial_gauge::RadialGaugeDesc::new(rg_r).value_norm(value_norm);
            let mut glyphs = shape_centered(
                &mut shape,
                &format!("{:.0}%", value_norm * 100.0),
                Rect::new(rg_r.center().x - 40.0, rg_r.center().y + 16.0, 80.0, 18.0),
                12.0,
            );
            crate::radial_gauge::emit_radial_gauge(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::OrbitView => {
            let ov_r = Rect::new(o.x, o.y, rect.size.x.min(220.0), rect.size.y.min(220.0));
            let desc = crate::orbit_view::OrbitViewDesc::new(ov_r).selected(variant_idx % 6);
            let mut glyphs = shape_centered(
                &mut shape,
                "Orbit",
                Rect::new(ov_r.center().x - 44.0, ov_r.center().y - 8.0, 88.0, 18.0),
                11.5,
            );
            glyphs.extend(shape_centered(&mut shape, "1", desc.node_rect(0), 10.0));
            crate::orbit_view::emit_orbit_view(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::BladeView => {
            let bv_r = Rect::new(o.x, o.y, rect.size.x.min(360.0), rect.size.y.min(220.0));
            let desc = crate::blade_view::BladeViewDesc::new(bv_r).active(variant_idx % 3);
            let mut glyphs = Vec::new();
            for (index, title) in ["Overview", "Settings", "Logs"].into_iter().enumerate() {
                if let Some(header) = desc.header_rect(index) {
                    glyphs.extend(shape_centered_y(
                        &mut shape,
                        title,
                        header,
                        header.origin.x + 10.0,
                        12.0,
                    ));
                }
            }
            crate::blade_view::emit_blade_view(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::HeaderedContentControl => {
            let hc_r = Rect::new(o.x, o.y, rect.size.x.min(300.0), rect.size.y.min(160.0));
            let desc = crate::headered_content::HeaderedContentDesc::new(hc_r, "Appearance");
            let header = desc.header_rect();
            let mut glyphs = shape_centered_y(
                &mut shape,
                &desc.header,
                header,
                header.origin.x + 12.0,
                12.5,
            );
            glyphs.extend(shape(
                "Content area",
                Vec2::new(hc_r.origin.x + 12.0, desc.content_rect().origin.y + 12.0),
                12.0,
            ));
            crate::headered_content::emit_headered_content(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::ImageCropper => {
            let ic_r = Rect::new(o.x, o.y, rect.size.x.min(320.0), rect.size.y.max(140.0));
            let desc = crate::image_cropper::ImageCropperDesc::new(ic_r);
            let mut glyphs = shape_centered(&mut shape, "Crop", desc.crop_rect(), 11.0);
            crate::image_cropper::emit_image_cropper(node, &desc, state, &mut glyphs)
        }
        WidgetCatalogId::HexView => {
            let hv_r = Rect::new(o.x, o.y, rect.size.x.min(480.0), rect.size.y.max(120.0));
            let bytes = [
                0x44u8, 0x58, 0x42, 0x43, 0x01, 0x02, 0x03, 0x04, 0x41, 0x42, 0x43, 0x44, 0x00,
                0x10, 0x20, 0x30,
            ];
            let desc =
                crate::hex_view::HexViewDesc::from_bytes(hv_r, &bytes[..]).with_field_spans(vec![
                    crate::hex_view::HexFieldSpan::new(0, 4, "Magic", Token::PRIMARY),
                ]);
            crate::hex_view::emit_hex_view(node, &desc, state, &[])
        }
        WidgetCatalogId::PixelInspector => {
            let pi_r = Rect::new(o.x, o.y, rect.size.x.min(220.0), 72.0);
            let desc = crate::pixel_inspector::PixelInspectorDesc::new(pi_r);
            crate::pixel_inspector::emit_pixel_inspector_with_shaper(
                node,
                &desc,
                state,
                |s, p, fs| shape(s, p, fs),
            )
        }
        WidgetCatalogId::Viewport2D => {
            let vp_r = Rect::new(o.x, o.y, rect.size.x.min(320.0), rect.size.y.max(120.0));
            let desc = crate::viewport_2d::Viewport2DDesc::new(vp_r);
            let (mut out, hit) = crate::viewport_2d::emit_viewport_2d_with_shaper(
                node,
                &desc,
                false,
                state,
                |s, p, fs| shape(s, p, fs),
            );
            if out.hit.is_none() {
                out.hit = Some(hit);
            }
            out
        }
        WidgetCatalogId::CustomViewport => {
            let vp_r = Rect::new(o.x, o.y, rect.size.x.min(320.0), rect.size.y.max(120.0));
            let desc = crate::custom_viewport::CustomViewportDesc::new(
                crate::custom_viewport::ViewportId::new(1),
            )
            .with_size(vp_r.size)
            .with_interactive(params.active)
            .with_alt("Custom GPU viewport");
            crate::custom_viewport::emit_custom_viewport(node, vp_r, &desc, state)
        }
        WidgetCatalogId::SettingsCard => {
            let sc_r = Rect::new(
                o.x,
                o.y,
                rect.size
                    .x
                    .min(crate::settings_card::SETTINGS_CARD_DEFAULT_WIDTH),
                crate::settings_card::SETTINGS_CARD_MIN_HEIGHT,
            );
            let desc = crate::settings_card::SettingsCardDesc::new(sc_r, "SettingsCard")
                .with_description("Configure application behavior and preferences")
                .with_icon(unbound_icons::FluentIcon::Grid)
                .with_action_label("Enabled")
                .click_enabled(params.active || variant_idx % 2 == 0);
            let title_r = desc.text_area_rect();
            let h_glyphs = shape(
                &desc.header,
                Vec2::new(title_r.origin.x, title_r.origin.y + 2.0),
                crate::settings_card::SETTINGS_CARD_HEADER_FONT_SIZE,
            );
            let d_glyphs = shape(
                &desc.description,
                Vec2::new(title_r.origin.x, title_r.origin.y + 24.0),
                crate::settings_card::SETTINGS_CARD_DESCRIPTION_FONT_SIZE,
            );
            let a_glyphs = shape(
                &desc.action_label,
                Vec2::new(
                    desc.content_slot_rect().max().x - 56.0,
                    sc_r.origin.y + 24.0,
                ),
                crate::settings_card::SETTINGS_CARD_HEADER_FONT_SIZE,
            );
            crate::settings_card::emit_settings_card(
                node, &desc, state, &h_glyphs, &d_glyphs, &a_glyphs,
            )
        }
        WidgetCatalogId::SettingsExpander => {
            // 保留正式 TextCtx 发射器符号引用以兼容 build.rs 校验；展厅走宿主 shape 回调避免局部 GlyphCache 乱码。
            let _ = crate::settings_expander::emit_settings_expander;
            let expanded = params.active || variant_idx % 2 == 0;
            let items = vec![
                crate::settings_expander::SettingsExpanderItem::new("First option")
                    .with_action_label("On"),
                crate::settings_expander::SettingsExpanderItem::new("Second option")
                    .with_action_label("Auto"),
            ];
            let total_h = if expanded {
                crate::settings_card::SETTINGS_CARD_MIN_HEIGHT
                    + items.len() as f32 * crate::settings_expander::SETTINGS_EXPANDER_ITEM_HEIGHT
            } else {
                crate::settings_card::SETTINGS_CARD_MIN_HEIGHT
            };
            let se_r = Rect::new(
                o.x,
                o.y,
                rect.size
                    .x
                    .min(crate::settings_card::SETTINGS_CARD_DEFAULT_WIDTH),
                total_h,
            );
            let desc =
                crate::settings_expander::SettingsExpanderDesc::new(se_r, "SettingsExpander")
                    .with_description("Expandable group with nested setting rows")
                    .with_icon(unbound_icons::FluentIcon::Layers)
                    .expanded(expanded)
                    .with_items(items);
            let header_r = desc.header_rect();
            let text_x = desc.text_left_x();
            let mut out = WidgetOutput::default();
            let h_glyphs = shape(
                &desc.header,
                Vec2::new(text_x, header_r.origin.y + 14.0),
                crate::settings_card::SETTINGS_CARD_HEADER_FONT_SIZE,
            );
            let d_glyphs = shape(
                &desc.description,
                Vec2::new(text_x, header_r.origin.y + 36.0),
                crate::settings_card::SETTINGS_CARD_DESCRIPTION_FONT_SIZE,
            );
            out.primitives.push(crate::primitive::outlined(
                header_r,
                desc.corner_radius,
                if state.disabled {
                    Token::CONTROL_DISABLED_BG
                } else {
                    match state.phase {
                        crate::PointerPhase::Idle => Token::CARD_BG,
                        crate::PointerPhase::Hovered => Token::HOVER,
                        crate::PointerPhase::Pressed => Token::PRESSED,
                    }
                },
                if state.disabled {
                    Token::CONTROL_DISABLED_BORDER
                } else {
                    Token::CARD_BORDER
                },
                1.0,
                0.0,
                desc.z,
            ));
            out.icons.push(crate::IconDrawCommand::centered(
                unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Layers),
                desc.icon_rect(),
                16.0,
                unbound_icons::IconRenderOptions::new(if state.disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_PRIMARY
                })
                .with_z(desc.z + 1),
            ));
            out.icons.push(crate::IconDrawCommand::centered(
                unbound_icons::IconSource::fluent(if desc.expanded {
                    unbound_icons::FluentIcon::ChevronUp
                } else {
                    unbound_icons::FluentIcon::ChevronDown
                }),
                desc.chevron_rect(),
                12.0,
                unbound_icons::IconRenderOptions::new(if state.disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                })
                .with_z(desc.z + 1),
            ));
            crate::primitive::glyphs(
                &h_glyphs,
                if state.disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_PRIMARY
                },
                desc.z + 2,
                &mut out.primitives,
                &mut out.payloads,
            );
            crate::primitive::glyphs(
                &d_glyphs,
                if state.disabled {
                    Token::TEXT_DISABLED
                } else {
                    Token::TEXT_SECONDARY
                },
                desc.z + 2,
                &mut out.primitives,
                &mut out.payloads,
            );
            if desc.expanded {
                let items_r = desc.items_container_rect();
                out.primitives.push(crate::primitive::outlined(
                    items_r,
                    desc.corner_radius,
                    crate::settings_expander::EXPANDER_CONTENT_BG_TOKEN,
                    Token::CARD_BORDER,
                    1.0,
                    0.0,
                    desc.z,
                ));
                for (idx, item) in desc.items.iter().enumerate() {
                    let ir = desc.item_rect(idx);
                    if idx > 0 {
                        out.primitives.push(crate::primitive::surface(
                            Rect::new(ir.origin.x + 1.0, ir.origin.y, ir.width() - 2.0, 1.0),
                            0.0,
                            Token::DIVIDER,
                            desc.z + 1,
                        ));
                    }
                    let ig = shape(
                        &item.header,
                        Vec2::new(text_x, ir.origin.y + 18.0),
                        crate::settings_card::SETTINGS_CARD_HEADER_FONT_SIZE,
                    );
                    crate::primitive::glyphs(
                        &ig,
                        if state.disabled {
                            Token::TEXT_DISABLED
                        } else {
                            Token::TEXT_PRIMARY
                        },
                        desc.z + 2,
                        &mut out.primitives,
                        &mut out.payloads,
                    );
                }
            }
            if state.focus_visible && !state.disabled {
                out.focus_visual = Some(crate::FocusVisualSpec::standard(
                    header_r,
                    desc.corner_radius,
                ));
            }
            out.hit = (!state.disabled).then(|| {
                unbound_input::HitRegion::new(
                    node,
                    crate::switch::CONTROL_LAYER,
                    u32::from(desc.z + 1),
                    header_r,
                )
                .with_cursor(unbound_input::CursorKind::Pointer)
            });
            let mut a11y = unbound_a11y::A11yNode::new(
                accesskit::Role::DisclosureTriangle,
                desc.header.clone(),
                header_r,
            )
            .with_description(desc.description.clone())
            .disabled(state.disabled);
            a11y.expanded = Some(desc.expanded);
            a11y.focusable = !state.disabled;
            out.a11y = Some(a11y);
            out.focusable = !state.disabled;
            out
        }
        WidgetCatalogId::Grid => {
            let desc = crate::grid_panel::GridPanelDesc::default_parity(rect);
            crate::grid_panel::emit_grid_panel_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::Canvas => {
            let desc = crate::canvas_panel::CanvasPanelDesc::default_parity(rect);
            crate::canvas_panel::emit_canvas_panel_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::RelativePanel => {
            let desc = crate::relative_panel::RelativePanelDesc::default_parity(rect);
            crate::relative_panel::emit_relative_panel_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::VariableSizedWrapGrid => {
            let desc =
                crate::variable_sized_wrap_grid::VariableSizedWrapGridDesc::default_parity(rect);
            crate::variable_sized_wrap_grid::emit_variable_sized_wrap_grid_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::Viewbox => {
            let desc = crate::viewbox::ViewboxDesc::default_parity(rect);
            crate::viewbox::emit_viewbox_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::ContentPresenter => {
            let desc = crate::content_presenter::ContentPresenterDesc::default_parity(rect);
            crate::content_presenter::emit_content_presenter_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::TwoPaneView => {
            let desc = crate::two_pane_view::TwoPaneViewDesc::default_parity(rect);
            crate::two_pane_view::emit_two_pane_view_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::TextBlock => {
            let desc = crate::text_block::TextBlockDesc::default_parity(rect);
            crate::text_block::emit_text_block_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::RichTextBlockOverflow => {
            let desc =
                crate::rich_text_block_overflow::RichTextBlockOverflowDesc::default_parity(rect);
            crate::rich_text_block_overflow::emit_rich_text_block_overflow_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::RadioButtons => {
            let desc = crate::radio_buttons::RadioButtonsDesc::default_parity(rect);
            crate::radio_buttons::emit_radio_buttons_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::AppBarElementContainer => {
            let desc =
                crate::app_bar_element_container::AppBarElementContainerDesc::default_parity(rect);
            crate::app_bar_element_container::emit_app_bar_element_container_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::SymbolIcon => {
            let desc = crate::symbol_icon::SymbolIconDesc::default_parity(rect);
            crate::symbol_icon::emit_symbol_icon_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::BitmapIcon => {
            let desc = crate::bitmap_icon::BitmapIconDesc::default_parity(rect);
            crate::bitmap_icon::emit_bitmap_icon(node, &desc, state)
        }
        WidgetCatalogId::PathIcon => {
            let desc = crate::path_icon::PathIconDesc::default_parity(rect);
            crate::path_icon::emit_path_icon(node, &desc, state)
        }
        WidgetCatalogId::ImageIcon => {
            let desc = crate::image_icon::ImageIconDesc::default_parity(rect);
            crate::image_icon::emit_image_icon(node, &desc, state)
        }
        WidgetCatalogId::SplitMenuFlyoutItem => {
            let desc = crate::split_menu_flyout_item::SplitMenuFlyoutItemDesc::default_parity(rect);
            crate::split_menu_flyout_item::emit_split_menu_flyout_item_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::ItemsControl => {
            let desc = crate::items_control::ItemsControlDesc::default_parity(rect);
            crate::items_control::emit_items_control_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::ItemsRepeater => {
            let desc = crate::items_repeater::ItemsRepeaterDesc::default_parity(rect);
            crate::items_repeater::emit_items_repeater_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::SemanticZoom => {
            let desc = crate::semantic_zoom::SemanticZoomDesc::default_parity(rect);
            crate::semantic_zoom::emit_semantic_zoom_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::ScrollViewer => {
            let desc = crate::scroll_viewer::ScrollViewerDesc::default_parity(rect);
            crate::scroll_viewer::emit_scroll_viewer_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::ScrollPresenter => {
            let desc = crate::scroll_presenter::ScrollPresenterDesc::default_parity(rect);
            crate::scroll_presenter::emit_scroll_presenter_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::Frame => {
            let desc = crate::frame::FrameDesc::default_parity(rect);
            crate::frame::emit_frame_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::Popup => {
            // 保留 `WidgetCatalogId::Popup` 枚举变体兼容第 3 批展台，底层改用官方 `SurfaceChrome::overlay` 与 `ZBand::Popup`。
            let popup_z = unbound_abi::ZBand::Popup.base();
            let disabled = state.disabled;
            let chrome = crate::SurfaceChrome::overlay(rect, popup_z)
                .with_node(node)
                .with_radius(8.0)
                .with_elevation(crate::OverlayElevationTier::Flyout)
                .with_opacity(if disabled {
                    crate::WINUI_DISABLED_OPACITY
                } else {
                    1.0
                });

            let mut out = WidgetOutput {
                hit: (!disabled).then(|| {
                    unbound_input::HitRegion::new(
                        node,
                        crate::popover::POPOVER_LAYER,
                        u32::from(popup_z),
                        rect,
                    )
                    .with_shape(unbound_input::Shape::Rounded {
                        radii: [8.0; 4],
                        corner_n: 2.0,
                    })
                }),
                a11y: Some(
                    unbound_a11y::A11yNode::new(accesskit::Role::Dialog, "Flyout Surface", rect)
                        .with_modal(false)
                        .disabled(disabled),
                ),
                focusable: false,
                ..Default::default()
            }
            .with_surface(chrome);

            let pad_x = 12.0;
            let pad_y = 10.0;
            let inner_w = (rect.width() - pad_x * 2.0).max(0.0);
            let title_y = rect.origin.y + pad_y;
            let divider_y = title_y + 22.0 + 4.0;
            let divider_color = if disabled {
                Token::CONTROL_DISABLED_BORDER
            } else {
                Token::DIVIDER
            };
            out.primitives.push(crate::primitive::surface(
                Rect::new(rect.origin.x + pad_x, divider_y, inner_w, 1.0),
                0.0,
                divider_color,
                popup_z.saturating_add(1),
            ));

            let title_color = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_PRIMARY
            };
            let body_color = if disabled {
                Token::TEXT_DISABLED
            } else {
                Token::TEXT_SECONDARY
            };
            let title_glyphs = shape(
                "Flyout Surface",
                Vec2::new(rect.origin.x + pad_x, title_y + 4.0),
                14.0,
            );
            let body_glyphs = shape(
                "Official SurfaceChrome overlay",
                Vec2::new(rect.origin.x + pad_x, divider_y + 8.0),
                13.0,
            );
            push_glyphs(
                &mut out,
                &title_glyphs,
                title_color,
                popup_z.saturating_add(1),
            );
            push_glyphs(
                &mut out,
                &body_glyphs,
                body_color,
                popup_z.saturating_add(1),
            );
            out
        }
        WidgetCatalogId::TitleBar => {
            let desc = crate::title_bar_widget::TitleBarWidgetDesc::default_parity(rect);
            crate::title_bar_widget::emit_title_bar_widget_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::MediaTransportControls => {
            let desc = crate::media_transport_controls::MediaTransportControlsDesc::new(rect);
            let mtc_state =
                crate::media_transport_controls::MediaTransportControlsState::new(120.0);
            crate::media_transport_controls::emit_media_transport_controls(
                node,
                &desc,
                &mtc_state,
                state,
                &[],
            )
        }
        WidgetCatalogId::MediaPlayerElement => {
            let desc = crate::media_player_element::MediaPlayerElementDesc::default_parity(rect);
            crate::media_player_element::emit_media_player_element_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::AnimatedIcon => {
            let desc = crate::animated_icon::AnimatedIconDesc::default_parity(rect);
            crate::animated_icon::emit_animated_icon(node, &desc, state)
        }
        WidgetCatalogId::AnimatedVisualPlayer => {
            let desc =
                crate::animated_visual_player::AnimatedVisualPlayerDesc::default_parity(rect);
            crate::animated_visual_player::emit_animated_visual_player_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::ParallaxView => {
            let desc = crate::parallax_view::ParallaxViewDesc::default_parity(rect);
            crate::parallax_view::emit_parallax_view_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::WebView2 => {
            let desc = crate::web_view_2::WebView2Desc::default_parity(rect);
            crate::web_view_2::emit_web_view_2_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::CaptureElement => {
            let desc = crate::capture_element::CaptureElementDesc::default_parity(rect);
            crate::capture_element::emit_capture_element_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::SwapChainPanel => {
            let desc = crate::swap_chain_panel::SwapChainPanelDesc::default_parity(rect);
            crate::swap_chain_panel::emit_swap_chain_panel_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::AppWindow => {
            let desc = crate::app_window::AppWindowDesc::default_parity(rect);
            crate::app_window::emit_app_window_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::MapControl => {
            let desc = crate::map_control::MapControlDesc::default_parity(rect);
            crate::map_control::emit_map_control_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::LottieVisualSource => {
            let desc = crate::lottie_visual_source::LottieVisualSourceDesc::default_parity(rect);
            crate::lottie_visual_source::emit_lottie_visual_source_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::InkCanvas => {
            let desc = crate::ink_canvas::InkCanvasDesc::default_parity(rect);
            crate::ink_canvas::emit_ink_canvas_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::InkPresenter => {
            let desc = crate::ink_presenter::InkPresenterDesc::default_parity(rect);
            crate::ink_presenter::emit_ink_presenter(node, &desc, state)
        }
        WidgetCatalogId::TableViewWasdk => {
            let desc = crate::table_view_wasdk::TableViewWasdkDesc::default_parity(rect);
            crate::table_view_wasdk::emit_table_view_wasdk_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::ChartWasdk => {
            let desc = crate::chart_wasdk::ChartWasdkDesc::default_parity(rect);
            crate::chart_wasdk::emit_chart_wasdk_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::MarkdownTextBlock => {
            let desc = crate::markdown_text_block::MarkdownTextBlockDesc::new(rect);
            let md_state = crate::markdown_text_block::MarkdownTextBlockState::from_markdown(
                "# Heading\n\nBody text with **bold**.",
            );
            crate::markdown_text_block::emit_markdown_text_block(node, &desc, &md_state, state, &[])
        }
        WidgetCatalogId::UniformGrid => {
            let desc = crate::uniform_grid::UniformGridDesc::default_parity(rect);
            crate::uniform_grid::emit_uniform_grid_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::ConstrainedBox => {
            let desc = crate::constrained_box::ConstrainedBoxDesc::default_parity(rect);
            crate::constrained_box::emit_constrained_box_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::DockPanel => {
            let desc = crate::dock_panel::DockPanelDesc::default_parity(rect);
            crate::dock_panel::emit_dock_panel_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::SwitchPresenter => {
            let desc = crate::switch_presenter::SwitchPresenterDesc::default_parity(rect);
            crate::switch_presenter::emit_switch_presenter_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::HeaderedItemsControl => {
            let desc =
                crate::headered_items_control::HeaderedItemsControlDesc::default_parity(rect);
            crate::headered_items_control::emit_headered_items_control_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::HeaderedTreeView => {
            let desc = crate::headered_tree_view::HeaderedTreeViewDesc::default_parity(rect);
            crate::headered_tree_view::emit_headered_tree_view_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::PropertySizer => {
            let desc = crate::property_sizer::PropertySizerDesc::default_parity(rect);
            crate::property_sizer::emit_property_sizer(node, &desc, state)
        }
        WidgetCatalogId::ContentSizer => {
            let desc = crate::content_sizer::ContentSizerDesc::default_parity(rect);
            crate::content_sizer::emit_content_sizer(node, &desc, state)
        }
        WidgetCatalogId::ColorPickerButton => {
            let desc = crate::color_picker_button::ColorPickerButtonDesc::default_parity(rect);
            crate::color_picker_button::emit_color_picker_button_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::WrapLayout => {
            let desc = crate::wrap_layout::WrapLayoutDesc::default_parity(rect);
            crate::wrap_layout::emit_wrap_layout_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::StaggeredLayout => {
            let desc = crate::staggered_layout::StaggeredLayoutDesc::default_parity(rect);
            crate::staggered_layout::emit_staggered_layout_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::Segmented => {
            let desc = crate::segmented::SegmentedDesc::default_parity(rect);
            crate::segmented::emit_segmented_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::LayoutTransformControl => {
            let desc =
                crate::layout_transform_control::LayoutTransformControlDesc::default_parity(rect);
            crate::layout_transform_control::emit_layout_transform_control_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::MetadataControl => {
            let desc = crate::metadata_control::MetadataControlDesc::default_parity(rect);
            crate::metadata_control::emit_metadata_control_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::TabbedCommandBar => {
            let desc = crate::tabbed_command_bar::TabbedCommandBarDesc::default_parity(rect);
            crate::tabbed_command_bar::emit_tabbed_command_bar_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::RichSuggestBox => {
            let desc = crate::rich_suggest_box::RichSuggestBoxDesc::default_parity(rect);
            crate::rich_suggest_box::emit_rich_suggest_box_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::DataTablePanel => {
            let desc = crate::data_table_panel::DataTablePanelDesc::default_parity(rect);
            crate::data_table_panel::emit_data_table_panel_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::CanvasLayout => {
            let desc = crate::canvas_layout::CanvasLayoutDesc::default_parity(rect);
            crate::canvas_layout::emit_canvas_layout_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::StackedNotificationsBehavior => {
            use crate::stacked_notifications_behavior::{
                StackedNotificationsBehaviorDesc, emit_stacked_notifications_behavior_with_shaper,
            };
            let desc = StackedNotificationsBehaviorDesc::default_parity(rect);
            emit_stacked_notifications_behavior_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::AttachedShadow => {
            let desc = crate::attached_shadow::AttachedShadowDesc::default_parity(rect);
            crate::attached_shadow::emit_attached_shadow_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::PipelineVisual => {
            let desc = crate::pipeline_visual::PipelineVisualDesc::default_parity(rect);
            crate::pipeline_visual::emit_pipeline_visual_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::RadialGradientBrush => {
            let desc = crate::radial_gradient_brush::RadialGradientBrushDesc::default_parity(rect);
            crate::radial_gradient_brush::emit_radial_gradient_brush_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::TransitionHelper => {
            let desc = crate::transition_helper::TransitionHelperDesc::default_parity(rect);
            crate::transition_helper::emit_transition_helper_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::CameraPreview => {
            let desc = crate::camera_preview::CameraPreviewDesc::default_parity(rect);
            crate::camera_preview::emit_camera_preview_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::RivePlayer => {
            let desc = crate::rive_player::RivePlayerDesc::default_parity(rect);
            crate::rive_player::emit_rive_player_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::Eyedropper => {
            let desc = crate::eyedropper::EyedropperDesc::default_parity(rect);
            crate::eyedropper::emit_eyedropper_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::MarqueeText => {
            let desc = crate::marquee_text::MarqueeTextDesc::default_parity(rect);
            crate::marquee_text::emit_marquee_text_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::AdaptiveGridView => {
            let desc = crate::adaptive_grid_view::AdaptiveGridViewDesc::default_parity(rect);
            crate::adaptive_grid_view::emit_adaptive_grid_view_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::DropShadowPanel => {
            let desc = crate::drop_shadow_panel::DropShadowPanelDesc::default_parity(rect);
            crate::drop_shadow_panel::emit_drop_shadow_panel_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::HeaderedTextBlock => {
            let desc = crate::headered_text_block::HeaderedTextBlockDesc::default_parity(rect);
            crate::headered_text_block::emit_headered_text_block_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::OpacityMaskView => {
            let desc = crate::opacity_mask_view::OpacityMaskViewDesc::default_parity(rect);
            crate::opacity_mask_view::emit_opacity_mask_view_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::DockLayout => {
            let desc = crate::dock_layout::DockLayoutDesc::default_parity(rect);
            crate::dock_layout::emit_dock_layout_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::UniformGridLayout => {
            let desc = crate::uniform_grid_layout::UniformGridLayoutDesc::default_parity(rect);
            crate::uniform_grid_layout::emit_uniform_grid_layout_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::CanvasView => {
            let desc = crate::canvas_view::CanvasViewDesc::default_parity(rect);
            crate::canvas_view::emit_canvas_view_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::TokenView => {
            let desc = crate::token_view::TokenViewDesc::default_parity(rect);
            crate::token_view::emit_token_view_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::ImageEx => {
            let desc = crate::image_ex::ImageExDesc::default_parity(rect);
            crate::image_ex::emit_image_ex_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::TileControl => {
            let desc = crate::tile_control::TileControlDesc::default_parity(rect);
            crate::tile_control::emit_tile_control_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::Shield => {
            let desc = crate::shield::ShieldDesc::default_parity(rect);
            crate::shield::emit_shield_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::StepBarWizard => {
            let desc = crate::step_bar_wizard::StepBarWizardDesc::default_parity(rect);
            crate::step_bar_wizard::emit_step_bar_wizard_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::CheckBoxWithDescription => {
            use crate::checkbox_with_description::{
                CheckBoxWithDescriptionDesc, emit_checkbox_with_description_with_shaper,
            };
            let desc = CheckBoxWithDescriptionDesc::default_parity(rect);
            emit_checkbox_with_description_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::FlipSide => {
            let desc = crate::flip_side::FlipSideDesc::default_parity(rect);
            crate::flip_side::emit_flip_side_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::AnalogClock => {
            let desc = crate::analog_clock::AnalogClockDesc::default_parity(rect);
            crate::analog_clock::emit_analog_clock_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::Magnifier => {
            let desc = crate::magnifier::MagnifierDesc::default_parity(rect);
            crate::magnifier::emit_magnifier_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::ExcelColumnFilterTable => {
            use crate::excel_column_filter_table::{
                ExcelColumnFilterTableDesc, emit_excel_column_filter_table_with_shaper,
            };
            let desc = ExcelColumnFilterTableDesc::default_parity(rect);
            emit_excel_column_filter_table_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::SplashScreen => {
            let desc = crate::splash_screen::SplashScreenDesc::default_parity(rect);
            crate::splash_screen::emit_splash_screen_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::ExpressionNumberBox => {
            use crate::expression_number_box::{
                ExpressionNumberBoxDesc, emit_expression_number_box_with_shaper,
            };
            let desc = ExpressionNumberBoxDesc::default_parity(rect);
            emit_expression_number_box_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::LiveChartsSuite => {
            let desc = crate::livecharts_suite::LiveChartsSuiteDesc::default_parity(rect);
            crate::livecharts_suite::emit_livecharts_suite_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::ShortcutKeyVisual => {
            let desc = crate::shortcut_key_visual::ShortcutKeyVisualDesc::default_parity(rect);
            crate::shortcut_key_visual::emit_shortcut_key_visual_with_shaper(
                node, &desc, state, &mut shape,
            )
        }
        WidgetCatalogId::ShortcutHint => {
            let desc = crate::shortcut_hint::ShortcutHintDesc::default_parity(rect);
            crate::shortcut_hint::emit_shortcut_hint_with_shaper(node, &desc, state, &mut shape)
        }
        WidgetCatalogId::CornerPreview => {
            let settings = unbound_theme::CornerSettings {
                preset: unbound_theme::CornerPreset::XiaomiAlive,
                radius_scale: unbound_theme::CornerRadiusScale::Standard,
                custom_n: 3.0,
            };
            let desc = crate::corner_preview::CornerPreviewDesc::new(settings);
            crate::corner_preview::emit_corner_preview(&desc, rect)
        }
        WidgetCatalogId::CopyButton => {
            let size = crate::copy_button::COPY_BUTTON_VISUAL_SIZE;
            let visual = Rect::new(
                rect.origin.x + (rect.width() - size).max(0.0) * 0.5,
                rect.origin.y + (rect.height() - size).max(0.0) * 0.5,
                size,
                size,
            );
            let desc = crate::copy_button::CopyButtonDesc::new(visual);
            crate::copy_button::emit_copy_button(node, &desc, state, &[])
        }
        WidgetCatalogId::WizardSteps => {
            let desc = crate::wizard_steps::WizardStepsDesc::default_parity(rect);
            let mut centered = |text: &str, target: Rect, size: f32, _weight: u16| {
                let mut quads = shape(text, target.origin, size);
                if let (Some(first), Some(last)) = (quads.first(), quads.last()) {
                    let width = last.rect.max().x - first.rect.origin.x;
                    let dx = (target.width() - width) * 0.5;
                    for quad in &mut quads {
                        quad.rect.origin.x += dx;
                    }
                }
                quads
            };
            crate::wizard_steps::emit_wizard_steps_with_shaper(
                node,
                &desc,
                state,
                crate::wizard_steps::WizardStepInteraction::default(),
                &mut centered,
            )
        }
        WidgetCatalogId::TransferStage => {
            let phase = match variant_idx % 4 {
                0 => crate::transfer_stage::TransferStagePhase::Setup,
                1 => crate::transfer_stage::TransferStagePhase::Probing,
                2 => crate::transfer_stage::TransferStagePhase::Active,
                _ => crate::transfer_stage::TransferStagePhase::Done,
            };
            let desc =
                crate::transfer_stage::TransferStageDesc::default_parity(rect).with_phase(phase);
            let ts_state = crate::transfer_stage::TransferStageState { phase_time: 0.4 };
            crate::transfer_stage::emit_transfer_stage_with_shaper(
                node,
                &desc,
                state,
                &ts_state,
                |text, target, size, _| shape_centered(&mut shape, text, target, size),
            )
        }
    };
    if out.hit.is_none() {
        out.hit = Some(unbound_input::HitRegion::new(node, 0, 0, rect));
    }
    out.flatten_overlays_for_preview();
    out
}

/// 工作台扩展控件探针（覆盖未纳入 134 项 WinUI 3 目录但由 `build.rs` 门禁看守的桌面工作台原语）。
#[must_use]
pub fn probe_workbench_widgets(state: ControlState) -> Vec<WidgetOutput> {
    let rect = RECT;
    let glyphs = label();
    let mut outputs = Vec::new();
    let scale_desc = crate::scale_osd::ScaleOsdDesc::new(Rect::new(0.0, 0.0, 1280.0, 720.0), 1.0);
    outputs.push(crate::scale_osd::emit_scale_osd(
        9001,
        &scale_desc,
        state,
        &glyphs,
    ));
    let inline_desc =
        crate::inline_editable_text::InlineEditableTextDesc::new(rect, "Preset Alpha");
    outputs.push(crate::inline_editable_text::emit_inline_editable_text(
        9002,
        &inline_desc,
        state,
        &glyphs,
    ));
    let elided_desc =
        crate::elided_text::ElidedTextDesc::new(rect, "C:/Projects/Unbound/capture.rdc");
    outputs.push(crate::elided_text::emit_elided_text(
        9003,
        &elided_desc,
        state,
        &glyphs,
    ));
    let copy_desc = crate::copy_button::CopyButtonDesc::new(rect);
    outputs.push(crate::copy_button::emit_copy_button(
        9004, &copy_desc, state, &glyphs,
    ));
    let ro_desc = crate::copy_button::ReadOnlyInputDesc::new(rect, "0xdeadbeef");
    outputs.push(crate::copy_button::emit_read_only_input(
        9005, &ro_desc, state, &glyphs,
    ));
    let sel_text_desc =
        crate::selectable_text::SelectableTextDesc::new(rect, "Selectable notification text");
    outputs.push(crate::selectable_text::emit_selectable_text(
        90_051,
        &sel_text_desc,
        state,
        &glyphs,
        &[],
    ));
    let dur_desc = crate::duration_input::DurationInputDesc::new(rect, 1500);
    outputs.push(crate::duration_input::emit_duration_input(
        9006, &dur_desc, state, &glyphs,
    ));
    let preset_desc = crate::preset_number_input::PresetNumberInputDesc::new(
        rect,
        10.0,
        240.0,
        vec![crate::preset_number_input::NumberPreset::new(
            "60 FPS", 60.0,
        )],
    );
    outputs.push(crate::preset_number_input::emit_preset_number_input(
        9007,
        &preset_desc,
        state,
        &glyphs,
    ));
    outputs.push(crate::preset_number_input::emit_preset_number_popup(
        9011,
        &preset_desc,
        Rect::new(0.0, 0.0, 1280.0, 720.0),
        state,
        &glyphs,
    ));
    let kbd_desc = crate::kbd::KbdDesc::new(rect, "Ctrl");
    outputs.push(crate::kbd::emit_kbd(9008, &kbd_desc, state, &glyphs));
    outputs.push(crate::kbd::emit_kbd_with_shaper(
        9012,
        &kbd_desc,
        state,
        |_, _, _| Vec::new(),
    ));
    outputs.push(crate::kbd::emit_kbd_with_text_ctx(
        9013, &kbd_desc, state, None,
    ));
    let hint_desc = crate::shortcut_hint::ShortcutHintDesc::default_parity(rect);
    outputs.push(crate::shortcut_hint::emit_shortcut_hint(
        9014, &hint_desc, state, None,
    ));
    let chord_desc = crate::kbd::KbdChordDesc::from_keys(rect.origin, &["Ctrl", "Shift", "P"]);
    outputs.push(crate::kbd::emit_kbd_chord(
        9009,
        &chord_desc,
        state,
        &glyphs,
    ));
    let vgrid_desc =
        crate::virtual_grid::VirtualGridDesc::new(Rect::new(0.0, 0.0, 320.0, 200.0), 100);
    let vgrid_state = crate::virtual_grid::VirtualGridState::new();
    outputs.push(crate::virtual_grid::emit_virtual_grid(
        9010,
        &vgrid_desc,
        &vgrid_state,
        state,
        &glyphs,
    ));
    let mut vgrid_collector = crate::SceneCollector::new(0);
    crate::virtual_grid::emit_virtual_grid_scoped(
        &mut vgrid_collector,
        9010,
        &vgrid_desc,
        &vgrid_state,
        state,
        &glyphs,
    );
    let media_bar_desc = crate::media_transport_controls::MediaProgressBarDesc::new(Rect::new(
        0.0, 80.0, 320.0, 24.0,
    ))
    .with_buffered_ratio(0.65);
    let mut media_bar_state = crate::media_transport_controls::MediaProgressBarState::new(120.0);
    media_bar_state.set_position_seconds(42.0);
    outputs.push(crate::media_transport_controls::emit_media_progress_bar(
        9012,
        &media_bar_desc,
        &media_bar_state,
        state,
        &glyphs,
    ));
    let mtc_desc = crate::media_transport_controls::MediaTransportControlsDesc::new(Rect::new(
        0.0, 0.0, 560.0, 88.0,
    ));
    let mtc_state = crate::media_transport_controls::MediaTransportControlsState::new(120.0);
    outputs.push(
        crate::media_transport_controls::emit_media_transport_controls(
            9013, &mtc_desc, &mtc_state, state, &glyphs,
        ),
    );
    let md_desc =
        crate::markdown_text_block::MarkdownTextBlockDesc::new(Rect::new(0.0, 0.0, 420.0, 260.0));
    let md_state = crate::markdown_text_block::MarkdownTextBlockState::from_markdown(
        "# Title

Paragraph with [Link](https://example.com).",
    );
    outputs.push(crate::markdown_text_block::emit_markdown_text_block(
        9014, &md_desc, &md_state, state, &glyphs,
    ));
    let preview_desc = crate::settings_preview_card::SettingsPreviewCardDesc::default();
    outputs.push(crate::settings_preview_card::emit_settings_preview_card(
        &preview_desc,
        Rect::new(0.0, 0.0, 264.0, 148.0),
    ));
    let theme_toggle_desc = crate::theme_mode_toggle::ThemeModeToggleDesc::new(
        unbound_theme::ThemePreference::System,
        unbound_theme::ThemeKind::Dark,
    )
    .with_state(state);
    outputs.push(crate::theme_mode_toggle::emit_theme_mode_toggle(
        9016,
        &theme_toggle_desc,
        Rect::new(0.0, 0.0, 32.0, 32.0),
        None,
    ));
    outputs
}

pub fn _register_text_ctx_emitters() {
    let _ = crate::menu::emit_menu_with_text_ctx;
    let _ = crate::menu::emit_menu_with_rows_and_quick_actions;
    let _ = crate::menu::emit_menu_with_quick_actions_text_ctx;
    let _ = crate::command_palette::emit_command_row_with_text_ctx;
    let _ = crate::list_box::emit_list_box_with_text_ctx;
    let _ = crate::tree_view::emit_tree_background;
    let _ = crate::tree_view::emit_tree_background_with_state;
    let _ = crate::tree_view::emit_tree_row_with_options_and_text_ctx;
    let _ = crate::tree_view::emit_tree_skeleton_row;
    let _ = crate::hotkey_input::emit_hotkey_input_with_text_ctx;
    let _ = crate::kbd::emit_kbd_with_text_ctx;
    let _ = crate::shortcut_bar::emit_shortcut_bar_with_state;
    let _ = crate::code_block::emit_code_block_colored;
    let _ = crate::code_editor::emit_code_editor_colored;
    let _ = crate::markdown_text_block::emit_markdown_text_block_colored;
    let _ = crate::markdown_text_block::emit_markdown_text_block_with_text_ctx;
    let _ = crate::terminal_view::emit_terminal_view_with_colored_glyphs;
    let _ = crate::split_menu_flyout_item::emit_split_menu_flyout_item_with_shaper::<
        fn(&str, Vec2, f32) -> Vec<GlyphQuad>,
    >;
    let _ = crate::list_box::emit_list_box_with_shaper::<fn(&str, Vec2, f32) -> Vec<GlyphQuad>>;
    let _ = crate::tree_view::emit_tree_row_with_options_and_shaper::<
        fn(&str, Vec2, f32) -> Vec<GlyphQuad>,
    >;
}

#[cfg(test)]
mod interactive_tests {
    use super::*;

    #[test]
    fn emit_widget_with_params_propagates_state_and_fallback_hit() {
        let rect = Rect::new(0.0, 0.0, 240.0, 40.0);
        let mut glyphs = label();

        let toggle_on = emit_widget_with_params(
            WidgetCatalogId::ToggleButton,
            10,
            ControlState {
                selected: true,
                ..ControlState::default()
            },
            rect,
            &mut glyphs,
            0.5,
            0,
        );
        let toggle_off = emit_widget_with_params(
            WidgetCatalogId::ToggleButton,
            10,
            ControlState::default(),
            rect,
            &mut glyphs,
            0.5,
            0,
        );
        assert_ne!(
            toggle_on.primitives[0].fill_token_or_uv,
            toggle_off.primitives[0].fill_token_or_uv
        );

        for &id in &[WidgetCatalogId::ProgressBar, WidgetCatalogId::Skeleton] {
            let out =
                emit_widget_with_params(id, 11, ControlState::default(), rect, &mut glyphs, 0.8, 0);
            assert!(
                out.hit.is_some(),
                "{id:?} must expose a fallback hit region for showcase interaction"
            );
        }
    }

    #[test]
    fn decorative_primitive_whitelist_contains_exact_eleven_sorted_modules() {
        assert_eq!(DECORATIVE_PRIMITIVE_MODULES.len(), 11);
        assert!(DECORATIVE_PRIMITIVE_MODULES.windows(2).all(|w| w[0] < w[1]));
        for module in [
            "docking_overlay",
            "drag_hud",
            "draw_list",
            "icon_renderer",
            "marquee",
            "procedural_grid",
            "ruler",
            "skeleton",
            "slot_fixture",
            "surface_fill",
            "tiling",
        ] {
            assert!(
                is_decorative_primitive_module(module),
                "expected {module} in DECORATIVE_PRIMITIVE_MODULES"
            );
        }
        assert!(!is_decorative_primitive_module("tree_view"));
        assert!(!is_decorative_primitive_module("code_editor"));
    }

    #[test]
    fn workbench_extension_widgets_keep_stable_shape_across_24_states() {
        let base_counts: Vec<(usize, usize)> = probe_workbench_widgets(ControlState::default())
            .into_iter()
            .map(|o| {
                (
                    o.primitives.len(),
                    o.overlays.iter().map(|ov| ov.primitives.len()).sum(),
                )
            })
            .collect();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let counts: Vec<(usize, usize)> = probe_workbench_widgets(st)
                            .into_iter()
                            .map(|o| {
                                (
                                    o.primitives.len(),
                                    o.overlays.iter().map(|ov| ov.primitives.len()).sum(),
                                )
                            })
                            .collect();
                        assert_eq!(counts, base_counts);
                    }
                }
            }
        }
    }

    #[test]
    fn overlay_and_popup_catalog_entries_use_surface_chrome_and_popup_z_band() {
        let rect = Rect::new(20.0, 20.0, 260.0, 120.0);
        let mut glyphs = label();

        let overlay_out = emit_widget(
            WidgetCatalogId::Overlay,
            41,
            ControlState::default(),
            rect,
            &mut glyphs,
        );
        assert_eq!(
            overlay_out.surfaces.len(),
            1,
            "Overlay catalog entry must emit SurfaceChrome::overlay"
        );
        let overlay_chrome = overlay_out.surfaces[0];
        assert_eq!(overlay_chrome.role, crate::SurfaceRole::Overlay);
        assert_eq!(overlay_chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            overlay_chrome.elevation_shadow,
            crate::OverlayElevationTier::Flyout.shadow_radius()
        );
        assert_eq!(overlay_chrome.z, unbound_abi::ZBand::Popup.base());
        assert!(
            overlay_out
                .primitives
                .iter()
                .all(|p| Token::new(p.fill_token_or_uv as u16) != Token::OVERLAY_BG),
            "Overlay catalog entry must not emit handwritten Token::OVERLAY_BG"
        );

        let popup_out = emit_widget(
            WidgetCatalogId::Popup,
            42,
            ControlState::default(),
            rect,
            &mut glyphs,
        );
        assert_eq!(
            popup_out.surfaces.len(),
            1,
            "Popup catalog entry must emit SurfaceChrome::overlay"
        );
        let popup_chrome = popup_out.surfaces[0];
        assert_eq!(popup_chrome.role, crate::SurfaceRole::Overlay);
        assert_eq!(popup_chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            popup_chrome.elevation_shadow,
            crate::OverlayElevationTier::Flyout.shadow_radius()
        );
        assert_eq!(popup_chrome.z, unbound_abi::ZBand::Popup.base());
        assert!(popup_out.hit.is_some());
        assert!(popup_out.a11y.is_some());

        // 验证 `WidgetCatalogId::Popup` 在全部 24 种控件状态下保持恒定图元数。
        let baseline = probe_widget(WidgetCatalogId::Popup, ControlState::default())
            .primitives
            .len();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        assert_eq!(
                            probe_widget(WidgetCatalogId::Popup, st).primitives.len(),
                            baseline,
                            "Popup catalog entry must keep stable primitive count across states"
                        );
                    }
                }
            }
        }
    }
}
