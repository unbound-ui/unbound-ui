//! Win11 Community Toolkit 风格设置卡片（`SettingsCard`）。
//!
//! 复刻 Windows Community Toolkit `SettingsCard` 的标准几何度量与交互状态：
//! - 左侧可选图标槽（16×16px，距左内边距 16px，与文本间距 16px）；
//! - 中间垂直堆叠的标题（14px `Body`）与副标题描述（12px `Caption`）；
//! - 右侧内容槽（可放置开关、下拉框、操作文本或自定义控件）；
//! - 支持整行可点击导航模式（`is_click_enabled = true`），右侧自动显示导航箭头
//!   `ChevronRight`，并响应悬停、按下、聚焦与禁用态；
//! - 严格遵循 Win11 `ControlCornerRadius = 4.0` 与标准内边距 `[16, 12, 16, 12]`。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_input::{CursorKind, HitRegion, KeyName};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent};
use crate::primitive::{focus_ring, glyphs as emit_glyphs, outlined};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};

use crate::IconDrawCommand;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 对齐 WinUI `ControlCornerRadius` 的卡片圆角半径（4px）。
pub const SETTINGS_CARD_RADIUS: f32 = 4.0;
/// 水平内边距（左右各 16px）。
pub const SETTINGS_CARD_PADDING_X: f32 = 16.0;
/// 垂直内边距（上下各 12px）。
pub const SETTINGS_CARD_PADDING_Y: f32 = 12.0;
/// 带描述行时的标准最小高度（68px）。
pub const SETTINGS_CARD_MIN_HEIGHT: f32 = 68.0;
/// 紧凑单行模式最小高度（56px）。
pub const SETTINGS_CARD_COMPACT_HEIGHT: f32 = 56.0;
/// 默认标准宽度（360px）。
pub const SETTINGS_CARD_DEFAULT_WIDTH: f32 = 360.0;
/// 左侧图标槽尺寸（16×16px）。
pub const SETTINGS_CARD_ICON_SIZE: f32 = 16.0;
/// 左侧图标与标题区域之间的水平间距（16px）。
pub const SETTINGS_CARD_ICON_GAP: f32 = 16.0;
/// 右侧导航箭头槽尺寸（16×16px）。
pub const SETTINGS_CARD_CHEVRON_SIZE: f32 = 16.0;
/// 右侧内容槽与导航箭头之间的间距（12px）。
pub const SETTINGS_CARD_ACTION_GAP: f32 = 12.0;
/// 标题字体大小（WinUI `BodyTextBlockStyle` = 14px）。
pub const SETTINGS_CARD_HEADER_FONT_SIZE: f32 = 14.0;
/// 描述字体大小（WinUI `CaptionTextBlockStyle` = 12px）。
pub const SETTINGS_CARD_DESCRIPTION_FONT_SIZE: f32 = 12.0;

/// [`SettingsCardDesc`] 的交互状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettingsCardState {
    /// 整行可点击模式下累计触发次数。
    pub click_count: u64,
}

impl SettingsCardState {
    /// 创建初始设置卡片状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 触发一次整行点击，返回递增后的计数。
    pub fn activate(&mut self) -> u64 {
        self.click_count = self.click_count.wrapping_add(1);
        self.click_count
    }

    /// 处理键盘按键：在可点击状态下响应 `Enter` 与 `Space`。
    pub fn handle_key(&mut self, key: KeyName, is_click_enabled: bool, disabled: bool) -> bool {
        if disabled || !is_click_enabled {
            return false;
        }
        match key {
            KeyName::Named("Enter") | KeyName::Char(' ') => {
                self.activate();
                true
            }
            _ => false,
        }
    }
}

/// Win11 Community Toolkit 风格 [`SettingsCard`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsCardDesc {
    /// 卡片外框矩形。
    pub rect: Rect,
    /// 主标题文本。
    pub header: String,
    /// 副标题描述文本（为空时按单行居中排版）。
    pub description: String,
    /// 左侧图标槽图标（可选）。
    pub icon: Option<FluentIcon>,
    /// 右侧内容槽辅助文本（如当前值、状态标签或快捷提示）。
    pub action_label: String,
    /// 右侧为外部子控件（如徽标或操作按钮）预留的逻辑像素宽度。
    pub trailing_width: f32,
    /// 是否启用整行可点击导航态（启用时悬停/按下变色并支持整行点击）。
    pub is_click_enabled: bool,
    /// 可点击模式下是否显示右侧导航箭头。
    pub is_action_icon_visible: bool,
    /// 卡片圆角半径（默认 `ControlCornerRadius = 4.0`）。
    pub corner_radius: f32,
    /// 四周内边距 `[left, top, right, bottom]`。
    pub padding: [f32; 4],
    /// 是否禁用卡片交互。
    pub disabled: bool,
    /// 基础绘制顺序键。
    pub z: u16,
}

impl SettingsCardDesc {
    /// 创建设置卡片描述符。
    #[must_use]
    pub fn new(rect: Rect, header: impl Into<String>) -> Self {
        Self {
            rect,
            header: header.into(),
            description: String::new(),
            icon: None,
            action_label: String::new(),
            trailing_width: 0.0,
            is_click_enabled: false,
            is_action_icon_visible: true,
            corner_radius: SETTINGS_CARD_RADIUS,
            padding: [
                SETTINGS_CARD_PADDING_X,
                SETTINGS_CARD_PADDING_Y,
                SETTINGS_CARD_PADDING_X,
                SETTINGS_CARD_PADDING_Y,
            ],
            disabled: false,
            z: 700,
        }
    }

    /// 使用标准默认矩形便捷构造带标题的设置卡片。
    #[must_use]
    pub fn labeled(header: impl Into<String>) -> Self {
        Self::new(
            Rect::new(0.0, 0.0, SETTINGS_CARD_DEFAULT_WIDTH, SETTINGS_CARD_MIN_HEIGHT),
            header,
        )
    }

    /// 设置副标题描述文本。
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// 设置左侧图标槽图标。
    #[must_use]
    pub fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 设置右侧内容槽辅助文本。
    #[must_use]
    pub fn with_action_label(mut self, action_label: impl Into<String>) -> Self {
        self.action_label = action_label.into();
        self
    }

    /// 预留右侧子控件区域宽度，防止标题与描述文本与右侧叠加控件重叠。
    #[must_use]
    pub fn with_trailing_width(mut self, width: f32) -> Self {
        self.trailing_width = width.max(0.0);
        self
    }

    /// 返回右侧为外部子控件预留的逻辑矩形区域。
    #[must_use]
    pub fn trailing_rect(&self) -> Rect {
        let show_chevron = self.is_click_enabled && self.is_action_icon_visible;
        let mut right = self.rect.max().x - self.padding[2];
        if show_chevron {
            right -= SETTINGS_CARD_CHEVRON_SIZE + SETTINGS_CARD_ACTION_GAP;
        }
        let max_w = (right - self.text_left_x()).max(0.0);
        let w = self.trailing_width.min(max_w);
        let top = self.rect.origin.y + self.padding[1];
        let h = (self.rect.height() - self.padding[1] - self.padding[3]).max(0.0);
        Rect::new(right - w, top, w, h)
    }

    /// 启用或关闭整行可点击导航模式。
    #[must_use]
    pub fn click_enabled(mut self, enabled: bool) -> Self {
        self.is_click_enabled = enabled;
        self
    }

    /// 控制可点击模式下是否显示右侧导航箭头。
    #[must_use]
    pub fn action_icon_visible(mut self, visible: bool) -> Self {
        self.is_action_icon_visible = visible;
        self
    }

    /// 设置卡片圆角半径。
    #[must_use]
    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius.max(0.0);
        self
    }

    /// 设置卡片四周内边距 `[left, top, right, bottom]`。
    #[must_use]
    pub fn with_padding(mut self, padding: [f32; 4]) -> Self {
        self.padding = padding;
        self
    }

    /// 设置禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 卡片固有高度：有副标题时为 `68px`，无副标题时为 `56px`。
    #[must_use]
    pub fn intrinsic_height(&self) -> f32 {
        if self.description.is_empty() {
            SETTINGS_CARD_COMPACT_HEIGHT
        } else {
            SETTINGS_CARD_MIN_HEIGHT
        }
    }

    /// 左侧图标槽矩形（16×16px，垂直居中）。
    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        let left = self.rect.origin.x + self.padding[0];
        let cy = self.rect.origin.y + self.rect.height() * 0.5;
        Rect::new(
            left,
            cy - SETTINGS_CARD_ICON_SIZE * 0.5,
            SETTINGS_CARD_ICON_SIZE,
            SETTINGS_CARD_ICON_SIZE,
        )
    }

    /// 右侧导航箭头矩形（16×16px，垂直居中）。
    #[must_use]
    pub fn chevron_rect(&self) -> Rect {
        let right = self.rect.max().x - self.padding[2];
        let cy = self.rect.origin.y + self.rect.height() * 0.5;
        Rect::new(
            right - SETTINGS_CARD_CHEVRON_SIZE,
            cy - SETTINGS_CARD_CHEVRON_SIZE * 0.5,
            SETTINGS_CARD_CHEVRON_SIZE,
            SETTINGS_CARD_CHEVRON_SIZE,
        )
    }

    /// 右侧内容槽可用矩形区域（位于导航箭头左侧）。
    #[must_use]
    pub fn content_slot_rect(&self) -> Rect {
        let show_chevron = self.is_click_enabled && self.is_action_icon_visible;
        let slot_right = if show_chevron {
            self.chevron_rect().origin.x - SETTINGS_CARD_ACTION_GAP
        } else {
            self.rect.max().x - self.padding[2]
        };
        let slot_w = (slot_right - self.text_area_rect().max().x).clamp(0.0, 160.0);
        let top = self.rect.origin.y + self.padding[1];
        let h = (self.rect.height() - self.padding[1] - self.padding[3]).max(0.0);
        Rect::new(slot_right - slot_w, top, slot_w, h)
    }

    /// 文本区域左边界（包含左侧图标槽与间距）。
    #[must_use]
    pub fn text_left_x(&self) -> f32 {
        let base = self.rect.origin.x + self.padding[0];
        if self.icon.is_some() {
            base + SETTINGS_CARD_ICON_SIZE + SETTINGS_CARD_ICON_GAP
        } else {
            base
        }
    }

    /// 主标题与副标题共同占用的文本矩形区域。
    #[must_use]
    pub fn text_area_rect(&self) -> Rect {
        let left = self.text_left_x();
        let show_chevron = self.is_click_enabled && self.is_action_icon_visible;
        let mut right = self.rect.max().x - self.padding[2];
        if show_chevron {
            right -= SETTINGS_CARD_CHEVRON_SIZE + SETTINGS_CARD_ACTION_GAP;
        }
        if self.trailing_width > 0.0 {
            right -= self.trailing_width + SETTINGS_CARD_ACTION_GAP;
        } else if !self.action_label.is_empty() {
            right -= 96.0;
        }
        let top = self.rect.origin.y + self.padding[1];
        let h = (self.rect.height() - self.padding[1] - self.padding[3]).max(0.0);
        Rect::new(left, top, (right - left).max(0.0), h)
    }
}

/// 发射 `SettingsCard` 图元、命中区域与无障碍语义。
///
/// 在任何 [`ControlState`] 组合下保持图元数量恒定，确保局部修补不触发全量重建。
#[must_use]
pub fn emit_settings_card(
    node: u64,
    desc: &SettingsCardDesc,
    control: ControlState,
    header_glyphs: &[GlyphQuad],
    description_glyphs: &[GlyphQuad],
    action_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let disabled = control.disabled || desc.disabled;
    let rect = desc.rect;
    let z = desc.z;

    // Community Toolkit 的 SettingsCard 禁用态只衰减文字，卡片面与描边仍是
    // CardBackgroundFillColorDefault / CardStrokeColorDefault，不能换成通用禁用底板。
    let (bg_token, border_token) = if desc.is_click_enabled && !disabled {
        match control.phase {
            PointerPhase::Idle => (Token::CARD_BG, Token::CARD_BORDER),
            PointerPhase::Hovered => (Token::HOVER, Token::CARD_BORDER),
            PointerPhase::Pressed => (Token::PRESSED, Token::CARD_BORDER),
        }
    } else {
        (Token::CARD_BG, Token::CARD_BORDER)
    };

    let mut primitives = Vec::with_capacity(
        16 + header_glyphs.len() + description_glyphs.len() + action_glyphs.len(),
    );
    let mut payloads =
        Vec::with_capacity(header_glyphs.len() + description_glyphs.len() + action_glyphs.len() + 8);
    let mut icons = Vec::with_capacity(2);

    // 1. 卡片背景与 1px Win11 边框
    primitives.push(outlined(
        rect,
        desc.corner_radius,
        bg_token,
        border_token,
        1.0,
        0.0,
        z,
    ));

    // 2. 左侧图标槽（仅在配置图标时绘制真实矢量图标，避免无图标卡片出现多余占位）
    let icon_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    if let Some(icon) = desc.icon {
        let icon_rect = desc.icon_rect();
        let optical_size = icon_rect.width().min(icon_rect.height()).clamp(12.0, 20.0);
        icons.push(IconDrawCommand::centered(
            IconSource::fluent(icon),
            icon_rect,
            optical_size,
            IconRenderOptions::new(icon_ink).with_z(z + 1),
        ));
    }

    // 3. 右侧导航箭头（仅在可点击且显示操作图标时发射延迟图标指令）
    if desc.is_click_enabled && desc.is_action_icon_visible {
        let chevron_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_SECONDARY
        };
        let chevron_rect = desc.chevron_rect();
        let chevron_size = chevron_rect
            .width()
            .min(chevron_rect.height())
            .clamp(12.0, 16.0);
        icons.push(IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::ChevronRight),
            chevron_rect,
            chevron_size,
            IconRenderOptions::new(chevron_ink).with_z(z + 1),
        ));
    }

    // 4. 文本字形（主标题 + 副标题描述 + 右侧内容文本）
    let header_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let desc_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    if !header_glyphs.is_empty() {
        emit_glyphs(
            header_glyphs,
            header_ink,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
    }
    if !description_glyphs.is_empty() {
        emit_glyphs(
            description_glyphs,
            desc_ink,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
    }
    if !action_glyphs.is_empty() {
        // 右侧值在社区模板里是主文本色，不随副标题走次级文本画笔。
        let action_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        emit_glyphs(
            action_glyphs,
            action_ink,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
    }

    // 5. 键盘焦点环（始终输出，未聚焦或禁用时透明度为 0）
    primitives.push(focus_ring(
        rect.inflate(1.0),
        desc.corner_radius + 1.0,
        Token::FOCUS_RING,
        2.0,
        z + 10,
        control.focused && !disabled && desc.is_click_enabled,
    ));

    let hit = (!disabled && desc.is_click_enabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z + 1), rect).with_cursor(CursorKind::Pointer)
    });

    let role = if desc.is_click_enabled {
        Role::Button
    } else {
        Role::Group
    };
    let mut a11y = A11yNode::new(role, desc.header.clone(), rect)
        .with_description(desc.description.clone())
        .with_value(desc.action_label.clone())
        .disabled(disabled);
    a11y.focusable = desc.is_click_enabled && !disabled;
    if desc.is_click_enabled && !disabled {
        a11y.actions = A11yActions::from_iter([A11yAction::Click, A11yAction::Focus]);
    }

    WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: desc.is_click_enabled && !disabled,
        ..Default::default()
    }
}

/// 整形文本并直接发射 `SettingsCard` 输出。
#[must_use]
pub fn shape_and_emit_settings_card(
    node: u64,
    desc: &SettingsCardDesc,
    control: ControlState,
    text_ctx: &mut TextCtx<'_>,
) -> WidgetOutput {
    let text_area = desc.text_area_rect();
    let has_desc = !desc.description.is_empty();

    let header_rect = if has_desc {
        // WinUI 模板的标题基线比“padding 顶边”低 4px（参考字形从 y=38 起）。
        Rect::new(
            text_area.origin.x,
            text_area.origin.y + 4.0,
            text_area.width(),
            20.0,
        )
    } else {
        text_area
    };
    let header_quads = text_ctx.shape_line_ellipsized(
        &desc.header,
        header_rect,
        SETTINGS_CARD_HEADER_FONT_SIZE,
        400,
        AlignX::Left,
        if has_desc {
            AlignY::Top
        } else {
            AlignY::Middle
        },
    );

    let description_quads = if has_desc {
        let desc_rect = Rect::new(
            text_area.origin.x,
            text_area.origin.y + 24.0,
            text_area.width(),
            (text_area.height() - 24.0).max(16.0),
        );
        text_ctx.shape_line_ellipsized(
            &desc.description,
            desc_rect,
            SETTINGS_CARD_DESCRIPTION_FONT_SIZE,
            400,
            AlignX::Left,
            AlignY::Top,
        )
    } else {
        Vec::new()
    };

    let action_quads = if !desc.action_label.is_empty() {
        let show_chevron = desc.is_click_enabled && desc.is_action_icon_visible;
        let action_right = if show_chevron {
            desc.chevron_rect().origin.x - SETTINGS_CARD_ACTION_GAP
        } else {
            desc.rect.max().x - desc.padding[2]
        };
        let action_left = (action_right - 120.0).max(text_area.origin.x);
        let action_rect = Rect::new(
            action_left,
            desc.rect.origin.y + desc.padding[1] + 1.0,
            (action_right - action_left).max(0.0),
            (desc.rect.height() - desc.padding[1] - desc.padding[3]).max(0.0),
        );
        text_ctx.shape_line_ellipsized(
            &desc.action_label,
            action_rect,
            SETTINGS_CARD_HEADER_FONT_SIZE,
            400,
            AlignX::Right,
            AlignY::Middle,
        )
    } else {
        Vec::new()
    };

    emit_settings_card(
        node,
        desc,
        control,
        &header_quads,
        &description_quads,
        &action_quads,
    )
}

impl UiWidget for SettingsCardDesc {
    type State = SettingsCardState;

    fn intrinsic_size(&self, _text: &mut TextCtx<'_>) -> Vec2 {
        let w = if self.rect.width() > 0.0 {
            self.rect.width()
        } else {
            SETTINGS_CARD_DEFAULT_WIDTH
        };
        Vec2::new(w, self.intrinsic_height())
    }

    fn reduce(&self, state: &mut Self::State, _rect: Rect, event: &WidgetInputEvent) -> bool {
        if self.disabled || !self.is_click_enabled {
            return false;
        }
        match event {
            WidgetInputEvent::PointerDown { .. } => {
                state.activate();
                true
            }
            WidgetInputEvent::KeyDown(chord) => {
                state.handle_key(chord.key, self.is_click_enabled, false)
            }
            _ => false,
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut placed = self.clone();
        placed.rect = rect;
        shape_and_emit_settings_card(node, &placed, control, text)
    }
}
