//! 面包屑导航（Breadcrumb）：指向当前节点的路径，从左侧折叠。
//!
//! 当空间不足时，隐藏的是*中间*部分而非末尾：首项与最后几项保持可见，
//! 隐藏的头部折叠为省略号，点击可打开与首项相同的下拉菜单。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{curve_stroke, glyphs};
use crate::shell::{WidgetIcon, icon_motion_m1_dense, push_widget_icon_command_with_motion};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, WidgetOutput};

/// 面包屑项前置图标默认光学尺寸（标准样式）。
pub const CRUMB_ICON_SIZE: f32 = 16.0;
/// 面包屑项前置图标与文本之间的水平间距。
pub const CRUMB_ICON_GAP: f32 = 6.0;

/// 单个分隔符两侧的间距。
///
/// WinUI 的 chevron 文本块 `BreadcrumbBarChevronPadding = 2,0`，叠加面包屑项
/// 自身的左右各 1px 内边距，视觉上分隔符与两侧文字相距约 8px。
pub const CRUMB_GAP: f32 = 8.0;

/// 为省略号面包屑预留的宽度。
pub const CRUMB_ELLIPSIS: f32 = 24.0;

/// Win11 页头面包屑（[`BreadcrumbStyle::PageHeader`]）分隔符两侧间距（10px）。
pub const CRUMB_PAGE_HEADER_GAP: f32 = 10.0;

/// Win11 页头面包屑字号（28px）。
pub const CRUMB_PAGE_HEADER_FONT_SIZE: f32 = 28.0;

/// Win11 页头面包屑字重（SemiBold = 600）。
pub const CRUMB_PAGE_HEADER_FONT_WEIGHT: u16 = 600;

/// 面包屑导航视觉样式变体。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BreadcrumbStyle {
    /// 标准紧凑面包屑栏（14px Regular，默认）。
    #[default]
    Standard,
    /// Win11 设置页头面包屑（28px SemiBold，父级 `TEXT_SECONDARY` 可点击，末项 `TEXT_PRIMARY` 不可点击，间距 10px）。
    PageHeader,
}

impl BreadcrumbStyle {
    /// 当前样式对应的文本字号（逻辑像素）。
    #[must_use]
    pub const fn font_size(self) -> f32 {
        match self {
            Self::Standard => 14.0,
            Self::PageHeader => CRUMB_PAGE_HEADER_FONT_SIZE,
        }
    }

    /// 当前样式对应的文本字重。
    #[must_use]
    pub const fn font_weight(self) -> u16 {
        match self {
            Self::Standard => 400,
            Self::PageHeader => CRUMB_PAGE_HEADER_FONT_WEIGHT,
        }
    }

    /// 当前样式默认的分隔符两侧间距。
    #[must_use]
    pub const fn default_gap(self) -> f32 {
        match self {
            Self::Standard => CRUMB_GAP,
            Self::PageHeader => CRUMB_PAGE_HEADER_GAP,
        }
    }

    /// 当前样式默认的分隔符宽度。
    #[must_use]
    pub const fn default_separator_width(self) -> f32 {
        match self {
            Self::Standard => 8.0,
            Self::PageHeader => 12.0,
        }
    }
}

/// 单个面包屑项。
#[derive(Clone, Debug, PartialEq)]
pub struct Crumb {
    /// 稳定标识，同时用作节点。
    pub id: u64,
    /// 可见标签文本。
    pub label: String,
    /// 可选前置统一图标（默认 [`WidgetIcon::None`]）。
    pub icon: WidgetIcon,
}

impl Crumb {
    /// 创建带标签的面包屑项。
    #[must_use]
    pub fn new(id: u64, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
            icon: WidgetIcon::None,
        }
    }

    /// 为面包屑项附加前置统一图标（支持单色、双色预设与多色图标）。
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }
}

/// 面包屑导航的纯描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct BreadcrumbDesc {
    /// 面包屑矩形区域。
    pub rect: Rect,
    /// 面包屑列表，根节点在前。
    pub crumbs: Vec<Crumb>,
    /// 每个分隔符两侧的间距。
    pub gap: f32,
    /// 分隔符字形的宽度。
    pub separator_width: f32,
    /// 面包屑视觉样式变体。
    pub style: BreadcrumbStyle,
    /// 绘制顺序键。
    pub z: u16,
}

impl BreadcrumbDesc {
    /// 使用默认分隔符创建面包屑导航。
    #[must_use]
    pub fn new(rect: Rect, crumbs: Vec<Crumb>) -> Self {
        Self {
            rect,
            crumbs,
            gap: CRUMB_GAP,
            separator_width: 8.0,
            style: BreadcrumbStyle::Standard,
            z: 520,
        }
    }

    /// 切换面包屑视觉样式（`PageHeader` 自动采用 10px 间距与 12px 分隔符槽宽）。
    #[must_use]
    pub const fn style(mut self, style: BreadcrumbStyle) -> Self {
        self.style = style;
        self.gap = style.default_gap();
        self.separator_width = style.default_separator_width();
        self
    }

    /// 单个已布局的槽位。
    ///
    /// 省略号槽位时 `crumb` 为 `None`。
    #[must_use]
    pub fn layout(&self, widths: &[f32]) -> Vec<CrumbSlot> {
        let count = self.crumbs.len();
        if count == 0 {
            return Vec::new();
        }
        let width_of = |index: usize| {
            widths.get(index).copied().unwrap_or_else(|| {
                let crumb = &self.crumbs[index];
                let icon_extra = if crumb.icon != WidgetIcon::None {
                    CRUMB_ICON_SIZE + CRUMB_ICON_GAP
                } else {
                    0.0
                };
                crumb.label.chars().count() as f32 * 8.0 + icon_extra
            })
        };
        let step = |crumb_width: f32| crumb_width + self.gap * 2.0 + self.separator_width;

        let total: f32 = (0..count).map(|index| step(width_of(index))).sum::<f32>()
            - self.gap * 2.0
            - self.separator_width;
        if total <= self.rect.size.x {
            let mut out = Vec::with_capacity(count);
            let mut x = self.rect.origin.x;
            for index in 0..count {
                let width = width_of(index);
                out.push(CrumbSlot {
                    crumb: Some(index),
                    rect: Rect::new(x, self.rect.origin.y, width, self.rect.size.y),
                    separator: index + 1 < count,
                });
                x += width + self.gap * 2.0 + self.separator_width;
            }
            return out;
        }

        // 从左侧折叠：优先保留最后能放下的面包屑，首项及其余隐藏项
        // 一并折叠进省略号。若连尾部也放不下，则仅显示一个省略号和最后一项。
        let mut visible = Vec::new();
        let mut used = step(CRUMB_ELLIPSIS);
        for index in (0..count).rev() {
            let needed = step(width_of(index));
            if used + needed <= self.rect.size.x || visible.is_empty() {
                visible.push(index);
                used += needed;
            } else {
                break;
            }
        }
        visible.reverse();
        if visible.len() >= count {
            return self.layout_without_overflow(widths);
        }
        let mut out = Vec::with_capacity(visible.len() + 1);
        let mut x = self.rect.origin.x;
        out.push(CrumbSlot {
            crumb: None,
            rect: Rect::new(x, self.rect.origin.y, CRUMB_ELLIPSIS, self.rect.size.y),
            separator: true,
        });
        x += CRUMB_ELLIPSIS + self.gap * 2.0 + self.separator_width;
        for (position, index) in visible.iter().enumerate() {
            let width = width_of(*index);
            out.push(CrumbSlot {
                crumb: Some(*index),
                rect: Rect::new(x, self.rect.origin.y, width, self.rect.size.y),
                separator: position + 1 < visible.len(),
            });
            x += width + self.gap * 2.0 + self.separator_width;
        }
        out
    }

    fn layout_without_overflow(&self, widths: &[f32]) -> Vec<CrumbSlot> {
        let mut out = Vec::with_capacity(self.crumbs.len());
        let mut x = self.rect.origin.x;
        for index in 0..self.crumbs.len() {
            let width = widths.get(index).copied().unwrap_or(0.0);
            out.push(CrumbSlot {
                crumb: Some(index),
                rect: Rect::new(x, self.rect.origin.y, width, self.rect.size.y),
                separator: index + 1 < self.crumbs.len(),
            });
            x += width + self.gap * 2.0 + self.separator_width;
        }
        out
    }

    /// 所有被折叠进省略号的面包屑索引。
    #[must_use]
    pub fn hidden_indices(&self, widths: &[f32]) -> Vec<usize> {
        let visible: Vec<usize> = self
            .layout(widths)
            .into_iter()
            .filter_map(|slot| slot.crumb)
            .collect();
        (0..self.crumbs.len())
            .filter(|index| !visible.contains(index))
            .collect()
    }
}

/// 单个面包屑槽位。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrumbSlot {
    /// 面包屑索引，省略号槽位时为 `None`。
    pub crumb: Option<usize>,
    /// 槽位矩形。
    pub rect: Rect,
    /// 该槽位后是否跟随分隔符。
    pub separator: bool,
}

/// 面包屑导航的实时状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BreadcrumbState {
    /// 溢出下拉菜单是否展开。
    pub overflow_open: bool,
}

impl BreadcrumbState {
    /// 创建关闭状态的面包屑。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 切换溢出下拉菜单的展开状态。
    pub fn toggle_overflow(&mut self) -> bool {
        self.overflow_open = !self.overflow_open;
        self.overflow_open
    }

    /// 关闭溢出下拉菜单。
    pub fn close(&mut self) {
        self.overflow_open = false;
    }

    /// 归约面包屑键盘导航：支持 `ArrowLeft`/`ArrowRight`/`Home`/`End` 定位与 `Enter` 激活。
    #[must_use]
    pub fn handle_key(
        &mut self,
        desc: &BreadcrumbDesc,
        focused_index: &mut usize,
        chord: &unbound_input::KeyChord,
    ) -> crate::ergonomics::WidgetReduceOutcome {
        if desc.crumbs.is_empty()
            || chord.ctrl
            || chord.alt
            || chord.meta
        {
            return crate::ergonomics::WidgetReduceOutcome::ignored();
        }
        let max_focusable = desc.crumbs.len().saturating_sub(2);
        // shortcut-gate: allow: 兼容旧版直接按键调用，命令化入口为 handle_command
        match chord.key {
            unbound_input::KeyName::Named("ArrowLeft") => {
                *focused_index = focused_index.saturating_sub(1);
                crate::ergonomics::WidgetReduceOutcome::consumed()
            }
            unbound_input::KeyName::Named("ArrowRight") => {
                *focused_index = (*focused_index + 1).min(max_focusable);
                crate::ergonomics::WidgetReduceOutcome::consumed()
            }
            unbound_input::KeyName::Named("Home") => {
                *focused_index = 0;
                crate::ergonomics::WidgetReduceOutcome::consumed()
            }
            unbound_input::KeyName::Named("End") => {
                *focused_index = max_focusable;
                crate::ergonomics::WidgetReduceOutcome::consumed()
            }
            unbound_input::KeyName::Named("Enter") => {
                let idx = (*focused_index).min(max_focusable);
                if idx + 1 < desc.crumbs.len() {
                    let sub_key = desc.crumbs[idx].id;
                    crate::ergonomics::WidgetReduceOutcome::with_intent(
                        crate::ergonomics::WidgetIntent::Activate {
                            sub_key: Some(sub_key),
                        },
                    )
                } else {
                    crate::ergonomics::WidgetReduceOutcome::ignored()
                }
            }
            unbound_input::KeyName::Named("Escape") if self.overflow_open => {
                self.close();
                crate::ergonomics::WidgetReduceOutcome::consumed()
            }
            _ => crate::ergonomics::WidgetReduceOutcome::ignored(),
        }
    }

    /// 归约面包屑命令事件（左右导航、首末项、确认激活与取消关闭溢出）。
    #[must_use]
    pub fn handle_command(
        &mut self,
        desc: &BreadcrumbDesc,
        focused_index: &mut usize,
        id: &unbound_input::CommandId,
    ) -> crate::ergonomics::WidgetReduceOutcome {
        if desc.crumbs.is_empty() {
            return crate::ergonomics::WidgetReduceOutcome::ignored();
        }
        let max_focusable = desc.crumbs.len().saturating_sub(2);
        let cmd = id.as_str();
        if cmd == unbound_input::commands::builtin_commands::NAV_LEFT {
            *focused_index = focused_index.saturating_sub(1);
            crate::ergonomics::WidgetReduceOutcome::consumed()
        } else if cmd == unbound_input::commands::builtin_commands::NAV_RIGHT {
            *focused_index = (*focused_index + 1).min(max_focusable);
            crate::ergonomics::WidgetReduceOutcome::consumed()
        } else if cmd == unbound_input::commands::builtin_commands::NAV_HOME {
            *focused_index = 0;
            crate::ergonomics::WidgetReduceOutcome::consumed()
        } else if cmd == unbound_input::commands::builtin_commands::NAV_END {
            *focused_index = max_focusable;
            crate::ergonomics::WidgetReduceOutcome::consumed()
        } else if cmd == unbound_input::commands::builtin_commands::NAV_CONFIRM {
            let idx = (*focused_index).min(max_focusable);
            if idx + 1 < desc.crumbs.len() {
                let sub_key = desc.crumbs[idx].id;
                crate::ergonomics::WidgetReduceOutcome::with_intent(
                    crate::ergonomics::WidgetIntent::Activate {
                        sub_key: Some(sub_key),
                    },
                )
            } else {
                crate::ergonomics::WidgetReduceOutcome::ignored()
            }
        } else if cmd == unbound_input::commands::builtin_commands::NAV_CANCEL && self.overflow_open {
            self.close();
            crate::ergonomics::WidgetReduceOutcome::consumed()
        } else {
            crate::ergonomics::WidgetReduceOutcome::ignored()
        }
    }
}

/// 构造面包屑导航栏的声明式 [`unbound_input::FocusScope`]（水平 `ManualActivate` 漫游）。
#[must_use]
pub const fn breadcrumb_focus_scope(node: u64) -> unbound_input::FocusScope {
    unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(node))
        .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST)
        .with_navigation(unbound_input::TabNavigationMode::Once)
        .with_roving(
            unbound_input::RovingPolicy::linear(
                unbound_input::RovingOrientation::Horizontal,
                false,
            )
            .with_activation(unbound_input::RovingActivation::ManualActivate),
        )
}

/// 面包屑绘制使用的颜色槽位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BreadcrumbTokens {
    /// 面包屑文本颜色。
    pub text: Token,
    /// 最后一项（当前节点）文本颜色。
    pub text_current: Token,
    /// 分隔符颜色。
    pub separator: Token,
    /// 省略号文本颜色。
    pub ellipsis: Token,
    /// 键盘焦点环颜色。
    pub focus_ring: Token,
}

impl BreadcrumbTokens {
    /// 标准配色方案。
    #[must_use]
    pub fn standard() -> Self {
        Self {
            // `BreadcrumbBarNormalForegroundBrush` = TextFillColorPrimary。
            text: Token::TEXT_PRIMARY,
            // `BreadcrumbBarCurrentNormalForegroundBrush` = TextFillColorPrimary。
            text_current: Token::TEXT_PRIMARY,
            // chevron 使用 `BreadcrumbBarNormalForegroundBrush`（TextFillColorPrimary）。
            separator: Token::TEXT_PRIMARY,
            ellipsis: Token::TEXT_SECONDARY,
            focus_ring: Token::FOCUS_RING,
        }
    }

    /// Win11 设置页头面包屑配色（父级 `TEXT_SECONDARY`，当前末项 `TEXT_PRIMARY`）。
    #[must_use]
    pub fn page_header() -> Self {
        Self {
            text: Token::TEXT_SECONDARY,
            text_current: Token::TEXT_PRIMARY,
            separator: Token::TEXT_SECONDARY,
            ellipsis: Token::TEXT_SECONDARY,
            focus_ring: Token::FOCUS_RING,
        }
    }

    /// 按 [`BreadcrumbStyle`] 返回对应默认配色方案。
    #[must_use]
    pub fn for_style(style: BreadcrumbStyle) -> Self {
        match style {
            BreadcrumbStyle::Standard => Self::standard(),
            BreadcrumbStyle::PageHeader => Self::page_header(),
        }
    }
}

/// 发射两个槽位之间的分隔符。
#[must_use]
pub fn emit_crumb_separator(
    desc: &BreadcrumbDesc,
    slot: &CrumbSlot,
    tokens: BreadcrumbTokens,
) -> WidgetOutput {
    if !slot.separator {
        return WidgetOutput::default();
    }
    let x = slot.rect.max().x + desc.gap;
    let y = slot.rect.origin.y + slot.rect.size.y * 0.5;
    let (arm, stroke_w) = match desc.style {
        BreadcrumbStyle::Standard => (desc.separator_width * 0.25, 1.5),
        BreadcrumbStyle::PageHeader => (5.0, 2.0),
    };
    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::with_capacity(2);
    for (start, end) in [
        ([x, y - arm], [x + arm * 1.4, y]),
        ([x + arm * 1.4, y], [x, y + arm]),
    ] {
        curve_stroke(
            start,
            end,
            stroke_w,
            tokens.separator,
            desc.z,
            &mut primitives,
            &mut payloads,
        );
    }
    WidgetOutput {
        primitives,
        payloads,
        ..WidgetOutput::default()
    }
}

/// 发射单个面包屑项。
#[must_use]
pub fn emit_crumb(
    desc: &BreadcrumbDesc,
    slot: &CrumbSlot,
    control: ControlState,
    label: &[GlyphQuad],
    tokens: BreadcrumbTokens,
) -> WidgetOutput {
    let Some(index) = slot.crumb else {
        return WidgetOutput::default();
    };
    let Some(crumb) = desc.crumbs.get(index) else {
        return WidgetOutput::default();
    };
    let current = index + 1 == desc.crumbs.len();
    let disabled = control.disabled;
    let mut primitives = Vec::with_capacity(2 + label.len());
    let mut payloads = Vec::with_capacity(label.len());
    let mut icons = Vec::new();
    let text_color = if current {
        tokens.text_current
    } else {
        tokens.text
    };
    let icon_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        text_color
    };

    if crumb.icon != WidgetIcon::None {
        let base_icon_size = match desc.style {
            BreadcrumbStyle::Standard => CRUMB_ICON_SIZE,
            BreadcrumbStyle::PageHeader => 20.0,
        };
        let icon_size = base_icon_size
            .min(slot.rect.height().max(0.0))
            .min(slot.rect.width().max(0.0));
        let icon_rect = if label.is_empty() {
            slot.rect
        } else {
            Rect::new(
                slot.rect.origin.x,
                slot.rect.origin.y + (slot.rect.height() - icon_size) * 0.5,
                icon_size,
                icon_size,
            )
        };
        push_widget_icon_command_with_motion(
            &crumb.icon,
            icon_rect,
            icon_size,
            icon_color,
            disabled,
            desc.z,
            Some(icon_motion_m1_dense(
                index as u16,
                None,
                disabled || current,
                false,
            )),
            &mut icons,
        );
    }

    glyphs(label, text_color, desc.z, &mut primitives, &mut payloads);
    let focus_visual = (control.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(slot.rect, 3.0));

    let hit = (!disabled)
        .then(|| {
            HitRegion::new(crumb.id, CONTROL_LAYER, u32::from(desc.z), slot.rect)
                .with_cursor(CursorKind::Pointer)
        })
        .filter(|_| !current);
    let mut a11y = A11yNode::new(Role::Link, crumb.label.clone(), slot.rect).disabled(disabled);
    a11y.selected = current;

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !disabled && !current,
        focus_visual,
        ..Default::default()
    };
    if !disabled && !current {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(crumb.id))
                .with_activation(unbound_input::ActivationPolicy::Link)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}

/// 发射用于展开隐藏头部的省略号。
#[must_use]
pub fn emit_crumb_ellipsis(
    node: u64,
    desc: &BreadcrumbDesc,
    slot: &CrumbSlot,
    state: &BreadcrumbState,
    control: ControlState,
    tokens: BreadcrumbTokens,
) -> WidgetOutput {
    if slot.crumb.is_some() {
        return WidgetOutput::default();
    }
    let mut primitives = Vec::with_capacity(3);
    let cy = slot.rect.origin.y + slot.rect.size.y * 0.5;
    for offset in [-1.0f32, 0.0, 1.0] {
        let dot = Rect::new(
            slot.rect.origin.x + CRUMB_ELLIPSIS * 0.5 + offset * 6.0 - 1.5,
            cy - 1.5,
            3.0,
            3.0,
        );
        primitives.push(crate::primitive::surface(dot, 1.5, tokens.ellipsis, desc.z));
    }
    let focus_visual = (control.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(slot.rect, 3.0));

    let hit = (!control.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), slot.rect)
            .with_shape(Shape::Rounded { radii: [4.0; 4], corner_n: 2.0 })
            .with_cursor(CursorKind::Pointer)
    });
    let mut a11y = A11yNode::new(Role::Button, "Show full path", slot.rect)
        .clickable()
        .disabled(control.disabled);
    a11y.expanded = Some(state.overflow_open);

    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        hit,
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    }
}

/// 发射完整的 Win11 页头面包屑（28px SemiBold，父级 `TEXT_SECONDARY` 可点击，末项 `TEXT_PRIMARY` 不可点击，`10px` 间距与 `>` 矢量分隔符）。
#[must_use]
pub fn emit_breadcrumb_header(
    desc: &BreadcrumbDesc,
    control: ControlState,
    text_ctx: &mut crate::ergonomics::TextCtx<'_>,
) -> WidgetOutput {
    let header_desc = if desc.style == BreadcrumbStyle::PageHeader {
        desc.clone()
    } else {
        desc.clone().style(BreadcrumbStyle::PageHeader)
    };
    let tokens = BreadcrumbTokens::for_style(header_desc.style);
    let font_size = header_desc.style.font_size();
    let font_weight = header_desc.style.font_weight();

    let header_icon_size = 20.0_f32;
    let widths: Vec<f32> = header_desc
        .crumbs
        .iter()
        .map(|crumb| {
            let icon_extra = if crumb.icon != WidgetIcon::None {
                header_icon_size + CRUMB_ICON_GAP
            } else {
                0.0
            };
            text_ctx
                .measure_line(&crumb.label, font_size, font_weight)
                .x
                .ceil()
                + icon_extra
        })
        .collect();
    let slots = header_desc.layout(&widths);
    let mut out = WidgetOutput::default();
    let ellipsis_state = BreadcrumbState::new();

    for slot in &slots {
        if let Some(index) = slot.crumb {
            if let Some(crumb) = header_desc.crumbs.get(index) {
                let text_rect = if crumb.icon != WidgetIcon::None {
                    let offset = header_icon_size + CRUMB_ICON_GAP;
                    Rect::new(
                        slot.rect.origin.x + offset,
                        slot.rect.origin.y,
                        (slot.rect.width() - offset).max(0.0),
                        slot.rect.height(),
                    )
                } else {
                    slot.rect
                };
                let quads = text_ctx.shape_line_ellipsized(
                    &crumb.label,
                    text_rect,
                    font_size,
                    font_weight,
                    crate::ergonomics::AlignX::Left,
                    crate::ergonomics::AlignY::Middle,
                );
                let mut item_out = emit_crumb(&header_desc, slot, control, &quads, tokens);
                let hit = item_out.hit.take();
                let a11y = item_out.a11y.take();
                out.append_child_primitives(item_out);
                if let Some(hit) = hit {
                    out.sub_hits.push(hit);
                }
                if let Some(a11y) = a11y {
                    out.sub_a11y.push((crumb.id, a11y));
                }
            }
        } else {
            let ellipsis_id = header_desc
                .crumbs
                .first()
                .map_or(0, |c| c.id.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 1);
            let mut el_out = emit_crumb_ellipsis(
                ellipsis_id,
                &header_desc,
                slot,
                &ellipsis_state,
                control,
                tokens,
            );
            let hit = el_out.hit.take();
            let a11y = el_out.a11y.take();
            out.append_child_primitives(el_out);
            if let Some(hit) = hit {
                out.sub_hits.push(hit);
            }
            if let Some(a11y) = a11y {
                out.sub_a11y.push((ellipsis_id, a11y));
            }
        }
        if slot.separator {
            let sep_out = emit_crumb_separator(&header_desc, slot, tokens);
            out.append_child_primitives(sep_out);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PointerPhase;

    fn desc() -> BreadcrumbDesc {
        BreadcrumbDesc::new(
            Rect::new(0.0, 0.0, 400.0, 24.0),
            vec![
                Crumb::new(1, "Root"),
                Crumb::new(2, "src"),
                Crumb::new(3, "widgets"),
                Crumb::new(4, "button.rs"),
            ],
        )
    }

    fn widths() -> Vec<f32> {
        vec![40.0, 30.0, 60.0, 80.0]
    }

    #[test]
    fn a_path_that_fits_shows_every_crumb() {
        let desc = desc();
        let slots = desc.layout(&widths());
        assert_eq!(slots.len(), 4);
        assert!(slots.iter().all(|slot| slot.crumb.is_some()));
        assert!(desc.hidden_indices(&widths()).is_empty());
    }

    #[test]
    fn a_long_path_collapses_its_head_into_an_ellipsis() {
        let mut desc = desc();
        desc.rect.size.x = 190.0;
        let slots = desc.layout(&widths());
        assert_eq!(slots[0].crumb, None, "the head folds into the ellipsis");
        let shown: Vec<usize> = slots.iter().filter_map(|slot| slot.crumb).collect();
        assert_eq!(shown.last().copied(), Some(3), "the tail always stays");
        assert!(!desc.hidden_indices(&widths()).is_empty());
    }

    #[test]
    fn the_last_crumb_is_never_hidden() {
        let mut desc = desc();
        desc.rect.size.x = 10.0;
        let slots = desc.layout(&widths());
        let shown: Vec<usize> = slots.iter().filter_map(|slot| slot.crumb).collect();
        assert_eq!(shown, vec![3]);
    }

    #[test]
    fn separators_follow_every_slot_except_the_last() {
        let desc = desc();
        let slots = desc.layout(&widths());
        assert!(slots[0].separator);
        assert!(slots[1].separator);
        assert!(slots[2].separator);
        assert!(!slots[3].separator);
    }

    #[test]
    fn the_overflow_dropdown_toggles() {
        let mut state = BreadcrumbState::new();
        assert!(!state.overflow_open);
        assert!(state.toggle_overflow());
        assert!(state.overflow_open);
        state.close();
        assert!(!state.overflow_open);
    }

    #[test]
    fn the_ellipsis_is_pickable_and_reports_expansion() {
        let mut desc = desc();
        desc.rect.size.x = 190.0;
        let slots = desc.layout(&widths());
        let mut state = BreadcrumbState::new();
        state.toggle_overflow();
        let output = emit_crumb_ellipsis(
            99,
            &desc,
            &slots[0],
            &state,
            ControlState::default(),
            BreadcrumbTokens::standard(),
        );
        let hit = output.hit.expect("the ellipsis is pickable");
        assert_eq!(hit.node, 99);
        let a11y = output.a11y.expect("the ellipsis is reachable");
        assert_eq!(a11y.expanded, Some(true));
    }

    #[test]
    fn the_current_crumb_is_not_a_link() {
        let desc = desc();
        let slots = desc.layout(&widths());
        let output = emit_crumb(
            &desc,
            &slots[3],
            ControlState::default(),
            &[],
            BreadcrumbTokens::standard(),
        );
        assert!(output.hit.is_none());
        assert!(!output.focusable);
        assert!(output.a11y.expect("reachable").selected);
    }

    #[test]
    fn an_ancestor_crumb_is_pickable() {
        let desc = desc();
        let slots = desc.layout(&widths());
        let output = emit_crumb(
            &desc,
            &slots[1],
            ControlState::default(),
            &[],
            BreadcrumbTokens::standard(),
        );
        let hit = output.hit.expect("an ancestor is pickable");
        assert_eq!(hit.node, 2);
        assert!(output.a11y.expect("reachable").role == Role::Link);
    }

    #[test]
    fn a_hovered_crumb_keeps_its_text_token() {
        let desc = desc();
        let slots = desc.layout(&widths());
        let tokens = BreadcrumbTokens::standard();
        let output = emit_crumb(
            &desc,
            &slots[0],
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
            tokens,
        );
        // 字形列表为空且焦点框改由声明式 FocusVisualSpec 承担，本地不产生僵尸图元。
        assert_eq!(output.primitives.len(), 0);
    }

    #[test]
    fn page_header_style_uses_28px_semibold_and_10px_gap() {
        let d = desc().style(BreadcrumbStyle::PageHeader);
        assert_eq!(d.style, BreadcrumbStyle::PageHeader);
        assert_eq!(d.gap, 10.0);
        assert_eq!(d.style.font_size(), 28.0);
        assert_eq!(d.style.font_weight(), 600);
        let tokens = BreadcrumbTokens::for_style(d.style);
        assert_eq!(tokens.text, Token::TEXT_SECONDARY);
        assert_eq!(tokens.text_current, Token::TEXT_PRIMARY);
    }

    #[test]
    fn crumb_emits_leading_widget_icon_and_keeps_24_state_stable_shape() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_icons::{FluentColorIcon, IconAtlas};

        let d = BreadcrumbDesc::new(
            Rect::new(0.0, 0.0, 400.0, 24.0),
            vec![
                Crumb::new(1, "Home").with_icon(FluentColorIcon::Home),
                Crumb::new(2, "Documents").with_icon(FluentColorIcon::FolderDocuments),
            ],
        );
        let slots = d.layout(&[80.0, 120.0]);
        let tokens = BreadcrumbTokens::standard();
        let mut atlas = IconAtlas::new();
        let mut counts = Vec::new();

        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let mut out = emit_crumb(&d, &slots[0], control, &[], tokens);
                        assert_eq!(out.icons.len(), 1);
                        assert_eq!(out.icons[0].options.disabled, disabled);
                        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(&mut out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
                        counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "Crumb 24-state primitive counts diverged: {counts:?}"
        );
        assert_eq!(counts[0], 1);
    }
}
