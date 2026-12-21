//! 左上角「命名工作空间切换与管理」浮层控件（`WorkspaceSpacesFlyout`，ADR-0060 / ADR-0062 / ADR-0069 / ADR-0070）。
//!
//! 锚定于左上角工作空间按钮（或由「标签操作与搜索」浮层中的 `Manage workspaces` 入口唤起），
//! 采用 `OverlaySurface::popover`（`LayerTier::TransientPopup`）+ `place_adaptive_popup` +
//! `SurfaceChrome::overlay` 统一材质通道承载：
//! - 空间列表区：使用 `ScrollableArea(ScrollPersistence::Ephemeral)` 展示所有命名工作空间
//!   （图标、强调色点、名称、标签计数、当前激活勾选标记，以及新窗打开/编辑/删除动作）；
//! - 内联新建/编辑区：直接复用 [`InlineEditableTextState`] / [`emit_inline_editable_text`]
//!   与 [`ColorSwatchDesc`] / [`emit_color_swatch`] 实现名称编辑、图标切换与 Fluent 2 选色；
//! - 底区入口：`New workspace` 一键触发内联创建流程。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_workspace::{TabGroupColor, WorkspaceSpaceIcon, WorkspaceSpaceId};

use crate::color_swatch::{ColorSwatchDesc, emit_color_swatch};
use crate::icon_renderer::IconDrawCommand;
use crate::inline_editable_text::{
    EditTrigger, InlineEditableTextDesc, InlineEditableTextState, emit_inline_editable_text,
};
use crate::overlay::{
    AnchoredFlyoutFrame, AnchoredFlyoutStyle, FixedRowVirtualWindow, OverlayPaddingPreset,
    Placement,
};
use crate::primitive::{glyphs, outlined, surface};
use crate::selection_indicator::{SelectionIndicatorState, push_selection_indicator};
use crate::shell::{icon_motion_action, icon_motion_m1_dense};
use crate::surface_chrome::OverlayElevationTier;
use crate::{
    AlignX, AlignY, ControlState, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput,
    WidgetReduceCtx, WidgetReduceOutcome,
};
use unbound_anim::{EnterDelayToken, IconMotionOverride};

/// 浮层默认宽度（逻辑像素）。
pub const WORKSPACE_SPACES_FLYOUT_WIDTH: f32 = 340.0;
/// 浮层圆角半径（对齐 WinUI `OverlayCornerRadius`）。
pub const WORKSPACE_SPACES_FLYOUT_RADIUS: f32 = 8.0;
/// 浮层内边距（逻辑像素）。
pub const WORKSPACE_SPACES_FLYOUT_PADDING: f32 = 8.0;
/// 标题栏高度（逻辑像素）。
pub const WORKSPACE_SPACES_HEADER_HEIGHT: f32 = 30.0;
/// 单个工作空间行高度（逻辑像素）。
pub const WORKSPACE_SPACES_ROW_HEIGHT: f32 = 38.0;
/// 内联新建/编辑面板高度（逻辑像素）。
pub const WORKSPACE_SPACES_EDITOR_HEIGHT: f32 = 124.0;
/// 底区「New workspace」按钮行高度（逻辑像素）。
pub const WORKSPACE_SPACES_FOOTER_HEIGHT: f32 = 36.0;
/// 浮层应用内亚克力模糊半径（ADR-0069）。
pub const WORKSPACE_SPACES_FLYOUT_BLUR: f32 = 16.0;

/// 生成工作空间浮层 `OverlaySurface` 的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_overlay_node(base_key: u64) -> u64 {
    base_key ^ 0x5753_464C_0000_0001u64
}

/// 生成工作空间浮层 `ScrollableArea` 的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_scroll_node(base_key: u64) -> u64 {
    base_key ^ 0x5753_464C_0000_0002u64
}

/// 生成「New workspace」按钮的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_new_space_node(base_key: u64) -> u64 {
    base_key ^ 0x5753_464C_0000_0003u64
}

/// 生成内联名称输入框（`InlineEditableText`）的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_name_input_node(base_key: u64) -> u64 {
    base_key ^ 0x5753_464C_0000_0004u64
}

/// 生成内联编辑保存按钮的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_save_node(base_key: u64) -> u64 {
    base_key ^ 0x5753_464C_0000_0005u64
}

/// 生成内联编辑取消按钮的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_cancel_node(base_key: u64) -> u64 {
    base_key ^ 0x5753_464C_0000_0006u64
}

/// 生成工作空间单行主点击区（原地切换）的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_item_node(base_key: u64, space_id: u64) -> u64 {
    base_key ^ (0x5753_464C_1000_0000u64 + space_id)
}

/// 生成工作空间「在新窗口打开」按钮的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_new_win_node(base_key: u64, space_id: u64) -> u64 {
    base_key ^ (0x5753_464C_2000_0000u64 + space_id)
}

/// 生成工作空间「重命名/改色」按钮的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_edit_node(base_key: u64, space_id: u64) -> u64 {
    base_key ^ (0x5753_464C_3000_0000u64 + space_id)
}

/// 生成工作空间「删除」按钮的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_delete_node(base_key: u64, space_id: u64) -> u64 {
    base_key ^ (0x5753_464C_4000_0000u64 + space_id)
}

/// 生成工作空间内联图标选择钮的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_icon_node(base_key: u64, icon_idx: usize) -> u64 {
    base_key ^ (0x5753_464C_5000_0000u64 + icon_idx as u64)
}

/// 生成工作空间内联色块（`ColorSwatch`）的确定性节点键。
#[must_use]
pub const fn workspace_spaces_flyout_color_node(base_key: u64, color_idx: usize) -> u64 {
    base_key ^ (0x5753_464C_6000_0000u64 + color_idx as u64)
}

/// 将 [`WorkspaceSpaceIcon`] 映射为对应的 [`FluentIcon`]。
#[must_use]
pub const fn workspace_space_shell_icon(icon: WorkspaceSpaceIcon) -> FluentIcon {
    match icon {
        WorkspaceSpaceIcon::Default => FluentIcon::Layers,
        WorkspaceSpaceIcon::Folder => FluentIcon::Folder,
        WorkspaceSpaceIcon::Code => FluentIcon::Code,
        WorkspaceSpaceIcon::Globe => FluentIcon::Link,
        WorkspaceSpaceIcon::Sparkles => FluentIcon::Sparkles,
        WorkspaceSpaceIcon::Layers => FluentIcon::Grid,
        WorkspaceSpaceIcon::Bookmark => FluentIcon::Package,
    }
}

/// 将 [`TabGroupColor`] 映射为对应的主题色板 [`Token`]。
#[must_use]
pub const fn workspace_space_swatch_token(color: TabGroupColor) -> Token {
    match color {
        TabGroupColor::Blue => Token::ACCENT_SWATCH_0,
        TabGroupColor::Teal => Token::ACCENT_SWATCH_4,
        TabGroupColor::Green => Token::ACCENT_SWATCH_3,
        TabGroupColor::Yellow => Token::ACCENT_SWATCH_5,
        TabGroupColor::Orange => Token::WARNING,
        TabGroupColor::Red => Token::ACCENT_SWATCH_7,
        TabGroupColor::Purple => Token::ACCENT_SWATCH_2,
        TabGroupColor::Pink => Token::ACCENT_SWATCH_6,
        TabGroupColor::Gray => Token::ACCENT_SWATCH_9,
        TabGroupColor::Custom(_) => Token::ACCENT,
    }
}

/// 返回 [`TabGroupColor`] 预设色盘的英文标签。
#[must_use]
pub const fn workspace_space_color_label(color: TabGroupColor) -> &'static str {
    match color {
        TabGroupColor::Blue => "Blue",
        TabGroupColor::Teal => "Teal",
        TabGroupColor::Green => "Green",
        TabGroupColor::Yellow => "Yellow",
        TabGroupColor::Orange => "Orange",
        TabGroupColor::Red => "Red",
        TabGroupColor::Purple => "Purple",
        TabGroupColor::Pink => "Pink",
        TabGroupColor::Gray => "Gray",
        TabGroupColor::Custom(_) => "Custom",
    }
}

/// 浮层内单个命名工作空间的展示条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSpaceFlyoutEntry {
    /// 工作空间唯一标识。
    pub id: WorkspaceSpaceId,
    /// 工作空间名称。
    pub name: String,
    /// 工作空间图标。
    pub icon: WorkspaceSpaceIcon,
    /// 工作空间强调色。
    pub accent_color: TabGroupColor,
    /// 该空间内的标签页数量。
    pub tab_count: usize,
    /// 是否为不可删除的默认空间。
    pub is_default: bool,
    /// 是否为当前窗口正在激活显示的工作空间。
    pub is_active_in_current_window: bool,
    /// 是否已在另一独立窗口打开（单活提示）。
    pub open_in_other_window: bool,
}

/// 浮层内联新建或编辑模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceSpaceEditMode {
    /// 内联新建工作空间。
    Creating,
    /// 内联编辑已有工作空间（重命名/改色/改图标）。
    Editing(WorkspaceSpaceId),
}

/// 「命名工作空间切换与管理」浮层状态机。
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSpacesFlyoutState {
    /// 浮层是否打开。
    pub open: bool,
    /// 空间列表区滚动偏移（逻辑像素）。
    pub scroll_y: f32,
    /// 当前键盘/指针高亮行索引。
    pub highlighted_index: Option<usize>,
    /// 当前悬停的工作空间标识。
    pub hovered_space: Option<WorkspaceSpaceId>,
    /// 当前是否处于内联新建或编辑态。
    pub edit_mode: Option<WorkspaceSpaceEditMode>,
    /// 内联名称输入框状态机（复用 `InlineEditableTextState`）。
    pub name_input: InlineEditableTextState,
    /// 草稿图标选择。
    pub draft_icon: WorkspaceSpaceIcon,
    /// 草稿强调色选择。
    pub draft_color: TabGroupColor,
}

impl Default for WorkspaceSpacesFlyoutState {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceSpacesFlyoutState {
    /// 构造默认关闭的工作空间管理浮层状态机。
    #[must_use]
    pub fn new() -> Self {
        Self {
            open: false,
            scroll_y: 0.0,
            highlighted_index: None,
            hovered_space: None,
            edit_mode: None,
            name_input: InlineEditableTextState::new("New Workspace")
                .with_trigger(EditTrigger::SingleClick),
            draft_icon: WorkspaceSpaceIcon::Folder,
            draft_color: TabGroupColor::Teal,
        }
    }

    /// 打开工作空间管理浮层并重置滚动与高亮状态。
    pub fn open(&mut self) {
        self.open = true;
        self.scroll_y = 0.0;
        self.highlighted_index = Some(0);
    }

    /// 关闭工作空间管理浮层并退出内联编辑态。
    pub fn close(&mut self) {
        self.open = false;
        self.edit_mode = None;
        self.hovered_space = None;
    }

    /// 进入内联新建工作空间模式。
    pub fn begin_create(&mut self, suggested_name: impl Into<String>) {
        let name = suggested_name.into();
        self.edit_mode = Some(WorkspaceSpaceEditMode::Creating);
        self.name_input = InlineEditableTextState::new(name).with_trigger(EditTrigger::SingleClick);
        let _ = self.name_input.begin_edit();
        self.draft_icon = WorkspaceSpaceIcon::Folder;
        self.draft_color = TabGroupColor::Teal;
    }

    /// 进入内联编辑已有工作空间模式（重命名/改色/改图标）。
    pub fn begin_edit(&mut self, entry: &WorkspaceSpaceFlyoutEntry) {
        self.edit_mode = Some(WorkspaceSpaceEditMode::Editing(entry.id));
        self.name_input =
            InlineEditableTextState::new(entry.name.clone()).with_trigger(EditTrigger::SingleClick);
        let _ = self.name_input.begin_edit();
        self.draft_icon = entry.icon;
        self.draft_color = entry.accent_color;
    }

    /// 取消内联新建或编辑。
    pub fn cancel_edit(&mut self) {
        self.edit_mode = None;
        let _ = self.name_input.cancel();
    }
}

/// 工作空间浮层计算几何布局。
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSpacesFlyoutGeometry {
    /// 浮层外框矩形。
    pub popup_rect: Rect,
    /// 自适应定位最终选定的落位方向（贴底翻转时为 `Placement::TopStart`）。
    pub chosen_placement: Placement,
    /// 顶区标题栏矩形。
    pub header_rect: Rect,
    /// 列表滚动视口矩形。
    pub list_viewport: Rect,
    /// 内联新建/编辑区域矩形（仅在编辑态存在）。
    pub editor_rect: Option<Rect>,
    /// 底区「New workspace」按钮矩形。
    pub new_space_rect: Rect,
}

/// 「命名工作空间切换与管理」浮层控件。
#[derive(Clone, Debug)]
pub struct WorkspaceSpacesFlyoutWidget {
    /// 壳层根键前缀。
    pub base_key: u64,
    /// 触发按钮锚点矩形。
    pub anchor_rect: Rect,
    /// 当前窗口逻辑视口矩形。
    pub viewport: Rect,
    /// 当前是否处于暗色主题。
    pub dark_mode: bool,
    /// 浮层交互状态。
    pub state: WorkspaceSpacesFlyoutState,
    /// 所有可展示的工作空间列表。
    pub spaces: Vec<WorkspaceSpaceFlyoutEntry>,
}

impl WorkspaceSpacesFlyoutWidget {
    /// 计算浮层各区域精确几何矩形。
    #[must_use]
    pub fn compute_geometry(&self) -> WorkspaceSpacesFlyoutGeometry {
        let pad = WORKSPACE_SPACES_FLYOUT_PADDING;
        let editor_h = if self.state.edit_mode.is_some() {
            WORKSPACE_SPACES_EDITOR_HEIGHT + 6.0
        } else {
            0.0
        };
        let list_rows_h = (self.spaces.len().max(1) as f32) * WORKSPACE_SPACES_ROW_HEIGHT;
        let fixed_h = pad * 2.0
            + WORKSPACE_SPACES_HEADER_HEIGHT
            + editor_h
            + WORKSPACE_SPACES_FOOTER_HEIGHT
            + 8.0;
        let natural_h = fixed_h + list_rows_h;
        let min_h = (fixed_h + WORKSPACE_SPACES_ROW_HEIGHT).min(natural_h);

        let frame = AnchoredFlyoutFrame::place_adaptive(
            self.anchor_rect,
            Vec2::new(WORKSPACE_SPACES_FLYOUT_WIDTH, natural_h),
            Vec2::new(WORKSPACE_SPACES_FLYOUT_WIDTH, min_h),
            self.viewport,
            Placement::BottomStart,
            crate::overlay::TOOLTIP_VIEWPORT_MARGIN,
            workspace_spaces_flyout_style(),
        );
        let popup_rect = frame.popup_rect();
        let inner_x = frame.inner_rect.origin.x;
        let inner_w = frame.inner_rect.width();
        let mut cursor_y = frame.inner_rect.origin.y;

        let header_rect = Rect::new(inner_x, cursor_y, inner_w, WORKSPACE_SPACES_HEADER_HEIGHT);
        cursor_y += WORKSPACE_SPACES_HEADER_HEIGHT + 4.0;

        let list_viewport_h =
            (popup_rect.max().y - pad - WORKSPACE_SPACES_FOOTER_HEIGHT - 4.0 - editor_h - cursor_y)
                .max(38.0);
        let list_viewport = Rect::new(inner_x, cursor_y, inner_w, list_viewport_h);
        cursor_y += list_viewport_h + 4.0;

        let editor_rect = if self.state.edit_mode.is_some() {
            let r = Rect::new(inner_x, cursor_y, inner_w, WORKSPACE_SPACES_EDITOR_HEIGHT);
            cursor_y += WORKSPACE_SPACES_EDITOR_HEIGHT + 6.0;
            Some(r)
        } else {
            None
        };

        let new_space_rect = Rect::new(inner_x, cursor_y, inner_w, WORKSPACE_SPACES_FOOTER_HEIGHT);

        WorkspaceSpacesFlyoutGeometry {
            popup_rect,
            chosen_placement: frame.placed.chosen_placement,
            header_rect,
            list_viewport,
            editor_rect,
            new_space_rect,
        }
    }
}

impl UiWidget for WorkspaceSpacesFlyoutWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::OverlayHost;

    fn initial_state(&self) -> Self::State {}

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::ZERO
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
        _rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        if !self.state.open {
            return out;
        }

        let geom = self.compute_geometry();
        let overlay_key = workspace_spaces_flyout_overlay_node(self.base_key);
        // 1. 浮层应用内亚克力半透明底板与描边。
        let mut overlay =
            AnchoredFlyoutFrame::from_rect(geom.popup_rect, workspace_spaces_flyout_style())
                .build_popover_surface(overlay_key)
                .with_placement(geom.chosen_placement);

        // 2. 顶区标题与空间数量摘要。
        let title_r = Rect::new(
            geom.header_rect.origin.x + 6.0,
            geom.header_rect.origin.y,
            (geom.header_rect.width() - 80.0).max(40.0),
            geom.header_rect.height(),
        );
        let shaped_title = text_ctx.shape_line_ellipsized(
            "Workspaces",
            title_r,
            13.0,
            600,
            AlignX::Left,
            AlignY::Middle,
        );
        glyphs(
            &shaped_title,
            Token::TEXT_PRIMARY,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
        let count_text = format!("{} spaces", self.spaces.len());
        let count_r = Rect::new(
            geom.header_rect.max().x - 74.0,
            geom.header_rect.origin.y,
            68.0,
            geom.header_rect.height(),
        );
        let shaped_count = text_ctx.shape_line_ellipsized(
            &count_text,
            count_r,
            11.0,
            400,
            AlignX::Right,
            AlignY::Middle,
        );
        glyphs(
            &shaped_count,
            Token::TEXT_SECONDARY,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );

        // 3. 空间列表滚动区域：通过 FixedRowVirtualWindow 显式注册 ScrollPersistence::Ephemeral（ADR-0062）并裁剪视口。
        let row_h = WORKSPACE_SPACES_ROW_HEIGHT;
        let window = FixedRowVirtualWindow::new(
            geom.list_viewport,
            row_h,
            self.spaces.len(),
            self.state.scroll_y,
        );
        let scroll_node = workspace_spaces_flyout_scroll_node(self.base_key);
        window.register_popup_ephemeral_scroll(scroll_node, geom.popup_rect, &mut out);

        let list_clip_idx = window.push_viewport_clip(&mut overlay);
        let list_prim_start = overlay.primitives.len();
        let list_icon_start = overlay.icons.len();
        for (offset, entry) in self.spaces[window.visible_range()].iter().enumerate() {
            let idx = window.first_visible + offset;
            let row_rect = window.row_rect_with_height(idx, row_h - 2.0);
            if !window.is_row_visible(row_rect) {
                continue;
            }

            let is_highlighted = self.state.highlighted_index == Some(idx)
                || self.state.hovered_space == Some(entry.id);
            let row_bg = if entry.is_active_in_current_window {
                Token::NAV_SELECTED
            } else if is_highlighted {
                Token::HOVER
            } else {
                Token::NONE
            };
            overlay.primitives.push(surface(row_rect, 6.0, row_bg, 1));
            // 空间列表不跟踪单行按压态，传 pressed = false 避免按压非活动行误微缩活动行竖条。
            push_selection_indicator(
                &mut overlay.primitives,
                row_rect,
                SelectionIndicatorState::new(
                    entry.is_active_in_current_window,
                    false,
                    control.disabled,
                    false,
                ),
                2,
            );

            // 左侧强调色圆点 + 图标（圆点距左侧 x+2..5px 指示条保留 5px >= 4px 净空）。
            let dot_rect = Rect::new(row_rect.origin.x + 10.0, row_rect.origin.y + 14.0, 8.0, 8.0);
            let dot = surface(
                dot_rect,
                4.0,
                workspace_space_swatch_token(entry.accent_color),
                2,
            );
            overlay.primitives.push(dot);

            let icon_rect = Rect::new(
                row_rect.origin.x + 24.0,
                row_rect.origin.y + 10.0,
                16.0,
                16.0,
            );
            overlay.icons.push(IconDrawCommand::centered(
                IconSource::fluent(workspace_space_shell_icon(entry.icon)),
                icon_rect,
                16.0,
                IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(3),
            ));

            // 右侧动作按钮布局（新窗打开 / 编辑 / 删除 + 激活勾选标记）。
            let btn_size = 22.0_f32;
            let mut right_cursor = row_rect.max().x - 6.0;

            if !entry.is_default {
                right_cursor -= btn_size;
                let del_r = Rect::new(right_cursor, row_rect.origin.y + 7.0, btn_size, btn_size);
                let del_node = workspace_spaces_flyout_delete_node(self.base_key, entry.id.raw());
                overlay.icons.push(
                    IconDrawCommand::centered(
                        IconSource::fluent(FluentIcon::Close),
                        del_r,
                        12.0,
                        IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(4),
                    )
                    .with_motion_slot(icon_motion_m1_dense(
                        100_u16.saturating_add((entry.id.raw() as u16).wrapping_mul(4)),
                        Some(del_node),
                        false,
                        false,
                    )),
                );
                overlay.hits.push(
                    HitRegion::new(del_node, HitLayer::TransientPopup, 10, del_r)
                        .with_cursor(CursorKind::Pointer),
                );
                overlay.a11y.push((
                    del_node,
                    A11yNode::new(
                        Role::Button,
                        format!("Delete workspace {}", entry.name),
                        del_r,
                    )
                    .clickable(),
                ));
                right_cursor -= 2.0;
            }

            right_cursor -= btn_size;
            let edit_r = Rect::new(right_cursor, row_rect.origin.y + 7.0, btn_size, btn_size);
            let edit_node = workspace_spaces_flyout_edit_node(self.base_key, entry.id.raw());
            overlay.icons.push(
                IconDrawCommand::centered(
                    IconSource::fluent(FluentIcon::Sliders),
                    edit_r,
                    14.0,
                    IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(4),
                )
                .with_motion_slot(icon_motion_m1_dense(
                    101_u16.saturating_add((entry.id.raw() as u16).wrapping_mul(4)),
                    Some(edit_node),
                    false,
                    false,
                )),
            );
            overlay.hits.push(
                HitRegion::new(edit_node, HitLayer::TransientPopup, 10, edit_r)
                    .with_cursor(CursorKind::Pointer),
            );
            overlay.a11y.push((
                edit_node,
                A11yNode::new(
                    Role::Button,
                    format!("Edit workspace {}", entry.name),
                    edit_r,
                )
                .clickable(),
            ));
            right_cursor -= 2.0;

            right_cursor -= btn_size;
            let win_r = Rect::new(right_cursor, row_rect.origin.y + 7.0, btn_size, btn_size);
            let win_node = workspace_spaces_flyout_new_win_node(self.base_key, entry.id.raw());
            overlay.icons.push(
                IconDrawCommand::centered(
                    IconSource::fluent(FluentIcon::ArrowRight),
                    win_r,
                    14.0,
                    IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(4),
                )
                .with_motion_slot(icon_motion_m1_dense(
                    102_u16.saturating_add((entry.id.raw() as u16).wrapping_mul(4)),
                    Some(win_node),
                    false,
                    false,
                )),
            );
            overlay.hits.push(
                HitRegion::new(win_node, HitLayer::TransientPopup, 10, win_r)
                    .with_cursor(CursorKind::Pointer),
            );
            overlay.a11y.push((
                win_node,
                A11yNode::new(
                    Role::Button,
                    format!("Open workspace {} in new window", entry.name),
                    win_r,
                )
                .clickable(),
            ));
            right_cursor -= 4.0;

            if entry.is_active_in_current_window {
                let check_r = Rect::new(right_cursor - 14.0, row_rect.origin.y + 11.0, 14.0, 14.0);
                overlay.icons.push(IconDrawCommand::centered(
                    IconSource::fluent(FluentIcon::Check),
                    check_r,
                    14.0,
                    IconRenderOptions::new(Token::PRIMARY).with_z(4),
                ));
                right_cursor -= 18.0;
            }

            // 标签计数胶囊文字。
            let tab_label = if entry.tab_count == 1 {
                "1 tab".to_owned()
            } else {
                format!("{} tabs", entry.tab_count)
            };
            let count_w = 46.0_f32;
            let tab_count_r = Rect::new(
                (right_cursor - count_w).max(row_rect.origin.x + 80.0),
                row_rect.origin.y,
                count_w,
                row_rect.height(),
            );
            let shaped_tabs = text_ctx.shape_line_ellipsized(
                &tab_label,
                tab_count_r,
                11.0,
                400,
                AlignX::Right,
                AlignY::Middle,
            );
            glyphs(
                &shaped_tabs,
                Token::TEXT_SECONDARY,
                3,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );

            // 空间名称文字。
            let name_x = row_rect.origin.x + 46.0;
            let name_w = (tab_count_r.origin.x - 6.0 - name_x).max(24.0);
            let name_r = Rect::new(name_x, row_rect.origin.y, name_w, row_rect.height());
            let shaped_name = text_ctx.shape_line_ellipsized(
                &entry.name,
                name_r,
                13.0,
                if entry.is_active_in_current_window {
                    600
                } else {
                    400
                },
                AlignX::Left,
                AlignY::Middle,
            );
            glyphs(
                &shaped_name,
                Token::TEXT_PRIMARY,
                3,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );

            // 整行主切换点击命中（z 低于右侧动作按钮）。
            let row_main_r = Rect::new(
                row_rect.origin.x,
                row_rect.origin.y,
                (right_cursor - row_rect.origin.x).max(40.0),
                row_rect.height(),
            );
            let item_node = workspace_spaces_flyout_item_node(self.base_key, entry.id.raw());
            overlay.hits.push(
                HitRegion::new(item_node, HitLayer::TransientPopup, 5, row_main_r)
                    .with_cursor(CursorKind::Pointer),
            );
            overlay.a11y.push((
                item_node,
                A11yNode::new(
                    Role::MenuItem,
                    format!("Switch to workspace {}", entry.name),
                    row_main_r,
                )
                .clickable(),
            ));
            overlay.push_focus_node(unbound_input::FocusNode::new(unbound_input::FocusId::new(
                item_node,
            )));
        }
        window.apply_viewport_clip(&mut overlay, list_prim_start, list_clip_idx);
        if let Some(icon_slice) = overlay.icons.get_mut(list_icon_start..) {
            for cmd in icon_slice {
                if cmd.clip_idx == unbound_gpu::CLIP_NONE {
                    cmd.clip_idx = list_clip_idx;
                }
            }
        }

        // 4. 可选内联新建/编辑区：复用 InlineEditableText + ColorSwatch。
        if let Some(editor_r) = geom.editor_rect {
            overlay.primitives.push(outlined(
                editor_r,
                6.0,
                Token::CARD_BG,
                Token::CARD_BORDER,
                1.0,
                0.0,
                2,
            ));

            let input_r = Rect::new(
                editor_r.origin.x + 8.0,
                editor_r.origin.y + 8.0,
                (editor_r.width() - 16.0).max(40.0),
                28.0,
            );
            let input_node = workspace_spaces_flyout_name_input_node(self.base_key);
            let edit_desc = InlineEditableTextDesc::from_state(input_r, &self.state.name_input)
                .with_label("Workspace name")
                .with_placeholder("Workspace name");
            let label_glyphs = text_ctx.shape_line_ellipsized(
                self.state.name_input.display_text(),
                Rect::new(
                    input_r.origin.x + 8.0,
                    input_r.origin.y,
                    (input_r.width() - 28.0).max(16.0),
                    input_r.height(),
                ),
                12.5,
                400,
                AlignX::Left,
                AlignY::Middle,
            );
            let edit_out = emit_inline_editable_text(
                input_node,
                &edit_desc,
                ControlState {
                    focused: self.state.name_input.is_editing(),
                    ..ControlState::default()
                },
                &label_glyphs,
            );
            overlay.append_child_output(input_node, edit_out);

            // 图标选择行。
            let icon_y = editor_r.origin.y + 42.0;
            for (idx, icon) in WorkspaceSpaceIcon::presets().iter().enumerate() {
                let icon_btn_r = Rect::new(
                    editor_r.origin.x + 8.0 + idx as f32 * 28.0,
                    icon_y,
                    24.0,
                    24.0,
                );
                let selected = self.state.draft_icon == *icon;
                if selected {
                    overlay.primitives.push(outlined(
                        icon_btn_r,
                        4.0,
                        Token::PRIMARY_SOFT,
                        Token::PRIMARY,
                        1.5,
                        0.0,
                        4,
                    ));
                }
                let icon_node = workspace_spaces_flyout_icon_node(self.base_key, idx);
                let pick_src = IconSource::fluent(workspace_space_shell_icon(*icon));
                overlay.icons.push(
                    IconDrawCommand::centered(
                        pick_src.clone(),
                        icon_btn_r,
                        16.0,
                        IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(5),
                    )
                    .with_motion_slot(icon_motion_action(
                        50_u16.saturating_add(idx as u16),
                        &pick_src,
                        Some(icon_node),
                        EnterDelayToken::Intent,
                        false,
                        false,
                        IconMotionOverride::Default,
                    )),
                );
                overlay.hits.push(
                    HitRegion::new(icon_node, HitLayer::TransientPopup, 8, icon_btn_r)
                        .with_cursor(CursorKind::Pointer),
                );
                overlay.a11y.push((
                    icon_node,
                    A11yNode::new(Role::Button, format!("Icon {}", icon.label()), icon_btn_r)
                        .clickable(),
                ));
            }

            // 颜色选择行：复用 ColorSwatchDesc + emit_color_swatch。
            let swatch_y = editor_r.origin.y + 72.0;
            for (idx, preset) in TabGroupColor::presets().iter().enumerate() {
                let swatch_r = Rect::new(
                    editor_r.origin.x + 8.0 + idx as f32 * 24.0,
                    swatch_y,
                    18.0,
                    18.0,
                );
                let swatch_desc = ColorSwatchDesc::new(
                    swatch_r,
                    workspace_space_swatch_token(*preset),
                    workspace_space_color_label(*preset),
                )
                .selected(self.state.draft_color == *preset);
                let swatch_node = workspace_spaces_flyout_color_node(self.base_key, idx);
                let swatch_out =
                    emit_color_swatch(swatch_node, &swatch_desc, ControlState::default());
                overlay.append_child_output(swatch_node, swatch_out);
            }

            // 确认 / 取消按钮。
            let action_y = editor_r.origin.y + 96.0;
            let save_r = Rect::new(editor_r.max().x - 132.0, action_y, 60.0, 22.0);
            let cancel_r = Rect::new(editor_r.max().x - 68.0, action_y, 60.0, 22.0);

            overlay
                .primitives
                .push(surface(save_r, 4.0, Token::PRIMARY, 4));
            let save_label = match self.state.edit_mode {
                Some(WorkspaceSpaceEditMode::Creating) => "Create",
                _ => "Save",
            };
            let shaped_save = text_ctx.shape_line_ellipsized(
                save_label,
                save_r,
                11.5,
                600,
                AlignX::Center,
                AlignY::Middle,
            );
            glyphs(
                &shaped_save,
                Token::ON_PRIMARY,
                5,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
            let save_node = workspace_spaces_flyout_save_node(self.base_key);
            overlay.hits.push(
                HitRegion::new(save_node, HitLayer::TransientPopup, 10, save_r)
                    .with_cursor(CursorKind::Pointer),
            );
            overlay.a11y.push((
                save_node,
                A11yNode::new(Role::Button, save_label.to_owned(), save_r).clickable(),
            ));

            overlay.primitives.push(outlined(
                cancel_r,
                4.0,
                Token::CONTROL_FILL,
                Token::CONTROL_STROKE,
                1.0,
                0.0,
                4,
            ));
            let shaped_cancel = text_ctx.shape_line_ellipsized(
                crate::BuiltinWidgetLabels::current().cancel,
                cancel_r,
                11.5,
                400,
                AlignX::Center,
                AlignY::Middle,
            );
            glyphs(
                &shaped_cancel,
                Token::TEXT_PRIMARY,
                5,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
            let cancel_node = workspace_spaces_flyout_cancel_node(self.base_key);
            overlay.hits.push(
                HitRegion::new(cancel_node, HitLayer::TransientPopup, 10, cancel_r)
                    .with_cursor(CursorKind::Pointer),
            );
            overlay.a11y.push((
                cancel_node,
                A11yNode::new(
                    Role::Button,
                    crate::BuiltinWidgetLabels::current().cancel.to_owned(),
                    cancel_r,
                )
                .clickable(),
            ));
        }

        // 5. 底区「New workspace」入口按钮。
        let new_btn_node = workspace_spaces_flyout_new_space_node(self.base_key);
        overlay.primitives.push(outlined(
            geom.new_space_rect,
            6.0,
            Token::CONTROL_FILL,
            Token::CONTROL_STROKE,
            1.0,
            0.0,
            2,
        ));
        let plus_r = Rect::new(
            geom.new_space_rect.origin.x + 12.0,
            geom.new_space_rect.origin.y + 10.0,
            16.0,
            16.0,
        );
        let plus_src = IconSource::fluent(FluentIcon::Plus);
        overlay.icons.push(
            IconDrawCommand::centered(
                plus_src.clone(),
                plus_r,
                16.0,
                IconRenderOptions::new(Token::PRIMARY).with_z(3),
            )
            .with_motion_slot(icon_motion_action(
                1,
                &plus_src,
                Some(new_btn_node),
                EnterDelayToken::Intent,
                false,
                false,
                IconMotionOverride::Default,
            )),
        );
        let new_label_r = Rect::new(
            geom.new_space_rect.origin.x + 34.0,
            geom.new_space_rect.origin.y,
            (geom.new_space_rect.width() - 42.0).max(40.0),
            geom.new_space_rect.height(),
        );
        let shaped_new = text_ctx.shape_line_ellipsized(
            "New workspace",
            new_label_r,
            12.5,
            500,
            AlignX::Left,
            AlignY::Middle,
        );
        glyphs(
            &shaped_new,
            Token::TEXT_PRIMARY,
            3,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
        overlay.hits.push(
            HitRegion::new(
                new_btn_node,
                HitLayer::TransientPopup,
                8,
                geom.new_space_rect,
            )
            .with_cursor(CursorKind::Pointer),
        );
        overlay.a11y.push((
            new_btn_node,
            A11yNode::new(
                Role::Button,
                "New workspace".to_owned(),
                geom.new_space_rect,
            )
            .clickable(),
        ));
        overlay.push_focus_node(unbound_input::FocusNode::new(unbound_input::FocusId::new(
            new_btn_node,
        )));

        out.overlays.push(overlay);
        out
    }
}

#[must_use]
fn workspace_spaces_flyout_style() -> AnchoredFlyoutStyle {
    AnchoredFlyoutStyle::default()
        .with_padding_preset(OverlayPaddingPreset::Compact)
        .with_elevation(OverlayElevationTier::Flyout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scroll::ScrollPersistence;

    fn sample_entries() -> Vec<WorkspaceSpaceFlyoutEntry> {
        vec![
            WorkspaceSpaceFlyoutEntry {
                id: WorkspaceSpaceId::new(1),
                name: "Default Window".to_owned(),
                icon: WorkspaceSpaceIcon::Default,
                accent_color: TabGroupColor::Blue,
                tab_count: 3,
                is_default: true,
                is_active_in_current_window: true,
                open_in_other_window: false,
            },
            WorkspaceSpaceFlyoutEntry {
                id: WorkspaceSpaceId::new(2),
                name: "Design".to_owned(),
                icon: WorkspaceSpaceIcon::Sparkles,
                accent_color: TabGroupColor::Purple,
                tab_count: 5,
                is_default: false,
                is_active_in_current_window: false,
                open_in_other_window: false,
            },
        ]
    }

    #[test]
    fn flyout_emits_popover_acrylic_backdrop_and_ephemeral_scroll() {
        let mut state = WorkspaceSpacesFlyoutState::new();
        state.open();
        let widget = WorkspaceSpacesFlyoutWidget {
            base_key: 0x1000,
            anchor_rect: Rect::new(4.0, 4.0, 26.0, 26.0),
            viewport: Rect::new(0.0, 0.0, 1280.0, 800.0),
            dark_mode: true,
            state,
            spaces: sample_entries(),
        };
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut tctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = widget.emit_laid_out(
            0x1000,
            widget.viewport,
            ControlState::default(),
            &(),
            &mut tctx,
        );

        assert_eq!(out.overlays.len(), 1);
        assert!(out.overlays[0].surface_chrome.is_some());
        assert_eq!(out.scroll_areas.len(), 1);
        assert_eq!(
            out.scroll_areas[0].persistence,
            ScrollPersistence::Ephemeral
        );
    }

    #[test]
    fn flyout_inline_create_and_edit_emits_name_input_and_color_swatches() {
        let mut state = WorkspaceSpacesFlyoutState::new();
        state.open();
        let entries = sample_entries();
        state.begin_edit(&entries[1]);
        assert_eq!(
            state.edit_mode,
            Some(WorkspaceSpaceEditMode::Editing(WorkspaceSpaceId::new(2)))
        );
        assert_eq!(state.name_input.display_text(), "Design");

        let widget = WorkspaceSpacesFlyoutWidget {
            base_key: 0x2000,
            anchor_rect: Rect::new(4.0, 4.0, 26.0, 26.0),
            viewport: Rect::new(0.0, 0.0, 1280.0, 800.0),
            dark_mode: false,
            state,
            spaces: entries,
        };
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut tctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = widget.emit_laid_out(
            0x2000,
            widget.viewport,
            ControlState::default(),
            &(),
            &mut tctx,
        );
        let overlay = &out.overlays[0];

        let save_node = workspace_spaces_flyout_save_node(0x2000);
        let first_swatch = workspace_spaces_flyout_color_node(0x2000, 0);
        assert!(overlay.hits.iter().any(|h| h.node == save_node));
        assert!(overlay.hits.iter().any(|h| h.node == first_swatch));
    }

    #[test]
    fn flyout_surface_chrome_responds_to_surface_style_and_high_contrast() {
        use crate::SceneCollector;
        use crate::surface_chrome::{SurfaceContext, SurfaceRole, SurfaceStyle};
        use unbound_theme::ThemeKind;

        let mut state = WorkspaceSpacesFlyoutState::new();
        state.open();
        let widget = WorkspaceSpacesFlyoutWidget {
            base_key: 0x3100,
            anchor_rect: Rect::new(4.0, 4.0, 26.0, 26.0),
            viewport: Rect::new(0.0, 0.0, 1280.0, 800.0),
            dark_mode: true,
            state,
            spaces: sample_entries(),
        };
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut tctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = widget.emit_laid_out(
            0x3100,
            widget.viewport,
            ControlState::default(),
            &(),
            &mut tctx,
        );
        assert_eq!(out.overlays.len(), 1);
        assert!(out.overlays[0].backdrop.is_none());
        let chrome = out.overlays[0]
            .surface_chrome
            .expect("WorkspaceSpacesFlyout must emit SurfaceChrome::overlay");
        assert_eq!(chrome.role, SurfaceRole::Overlay);

        let mut acrylic = SceneCollector::default();
        acrylic.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        acrylic.push(0x3100, out.clone());
        assert_eq!(acrylic.backdrops.len(), 1);
        assert!(acrylic.primitives[0].opacity() < 1.0);

        let mut flat = SceneCollector::default();
        flat.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Flat,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        flat.push(0x3100, out.clone());
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].opacity(), 1.0);
        assert_eq!(flat.primitives[0].shadow_blur, 0);

        let mut hc = SceneCollector::default();
        hc.set_surface_context(SurfaceContext {
            theme: ThemeKind::HighContrast,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        hc.push(0x3100, out);
        assert!(hc.backdrops.is_empty());
        assert_eq!(hc.primitives[0].opacity(), 1.0);
    }

    #[test]
    fn flyout_emits_constant_selection_indicator_and_preserves_check_with_left_clearance() {
        use crate::selection_indicator::{
            SELECTION_INDICATOR_HEIGHT, SELECTION_INDICATOR_RADIUS, SELECTION_INDICATOR_WIDTH,
        };

        let mut state = WorkspaceSpacesFlyoutState::new();
        state.open();
        state.hovered_space = Some(WorkspaceSpaceId::new(2));

        let spaces_a = sample_entries();
        let mut spaces_b = sample_entries();
        spaces_b[0].is_active_in_current_window = false;
        spaces_b[1].is_active_in_current_window = true;

        let emit = |spaces: Vec<WorkspaceSpaceFlyoutEntry>| {
            let widget = WorkspaceSpacesFlyoutWidget {
                base_key: 0x4100,
                anchor_rect: Rect::new(4.0, 4.0, 26.0, 26.0),
                viewport: Rect::new(0.0, 0.0, 1280.0, 800.0),
                dark_mode: true,
                state: state.clone(),
                spaces,
            };
            let mut engine = unbound_text::TextEngine::new();
            let mut cache = unbound_text::GlyphCache::new();
            let mut tctx = TextCtx {
                engine: &mut engine,
                cache: &mut cache,
                atlas_clock: 1,
                raster_scale: 1.0,
                caret_blink_visible: true,
            };
            widget.emit_laid_out(
                0x4100,
                widget.viewport,
                ControlState::default(),
                &(),
                &mut tctx,
            )
        };

        let out_a = emit(spaces_a);
        let out_b = emit(spaces_b);
        let overlay = &out_a.overlays[0];

        assert_eq!(
            out_a.overlays[0].primitives.len(),
            out_b.overlays[0].primitives.len(),
            "switching active space row must keep total primitive slot count constant"
        );
        assert!(
            overlay
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::NAV_SELECTED.raw()))
        );

        let indicators: Vec<_> = overlay
            .primitives
            .iter()
            .filter(|p| {
                p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                    && (p.size[0] - SELECTION_INDICATOR_WIDTH).abs() < 1e-4
                    && (p.radii()[0] - SELECTION_INDICATOR_RADIUS).abs() < 1e-4
            })
            .collect();
        assert_eq!(
            indicators.len(),
            2,
            "each visible space row must emit a constant indicator slot"
        );
        let visible: Vec<_> = indicators.iter().filter(|p| p.opacity() > 0.5).collect();
        assert_eq!(
            visible.len(),
            1,
            "only active space row may show indicator; hovered row must stay hidden"
        );
        assert!((visible[0].size[1] - SELECTION_INDICATOR_HEIGHT).abs() < 1e-4);

        // 保留右侧 FluentIcon::Check 语义补充。
        assert!(
            overlay
                .icons
                .iter()
                .any(|cmd| cmd.source == IconSource::fluent(FluentIcon::Check))
        );

        // 左侧强调色圆点（8×8）与指示条右缘至少保持 4px 间距。
        let pill_right = visible[0].local_pos[0] + visible[0].size[0];
        let dots: Vec<_> = overlay
            .primitives
            .iter()
            .filter(|p| (p.size[0] - 8.0).abs() < 1e-4 && (p.size[1] - 8.0).abs() < 1e-4)
            .collect();
        assert_eq!(dots.len(), 2);
        for dot in dots {
            assert!(
                dot.local_pos[0] - pill_right >= 4.0 - 1e-4,
                "leading dot clearance from indicator is less than 4px: {}",
                dot.local_pos[0] - pill_right
            );
        }
    }
}
