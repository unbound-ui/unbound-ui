//! ToggleSplitButton：左侧主按钮带选中态、右侧为下拉区的组合按钮。
//!
//! 左侧是「保持选中」的动作按钮，右侧只负责打开菜单；两个区域各自拥有
//! 命中区域、独立悬停/按压视觉反馈与语义节点。支持 `Secondary` 默认表面
//! 与 `Subtle` 精简命令栏风格，以及可选前置 [`WidgetIcon`] 与紧凑工具栏高度适配。

use accesskit::{Role, Toggled};
use unbound_a11y::{A11yAction, A11yNode};
use unbound_icons::FluentIcon;
use unbound_input::{CursorKind, HitRegion, KeyName, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::button::{BUTTON_LAYER, ButtonSize, ButtonVariant};
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome};
use crate::primitive::{curve_stroke, glyphs as emit_glyphs, outlined, surface};
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use crate::shell::{WidgetIcon, push_widget_icon_command_with_motion, widget_icon_motion_action};
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 右侧下拉区的固定宽度。对齐 WinUI `SplitButtonSecondaryButtonSize = 36`。
pub const TOGGLE_SPLIT_DROPDOWN_WIDTH: f32 = 36.0;
/// 紧凑工具栏模式下右侧下拉区的最小热区宽度（逻辑像素）。
pub const TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH: f32 = 28.0;
/// 圆角半径。对齐 WinUI `ControlCornerRadius = 4`。
pub const TOGGLE_SPLIT_RADIUS: f32 = 4.0;
/// 标准控件高度。对齐 WinUI `ToggleSplitButton` 的 32px。
pub const TOGGLE_SPLIT_HEIGHT: f32 = 32.0;
/// 主区前置图标的标准渲染边长（逻辑像素）。
pub const TOGGLE_SPLIT_ICON_SIZE: f32 = 16.0;
/// 主区图标与文本之间的水平间距（逻辑像素）。
pub const TOGGLE_SPLIT_ICON_GAP: f32 = 8.0;
/// 主区水平内边距（逻辑像素，对齐 WinUI `ButtonPadding` 左右 11px）。
pub const TOGGLE_SPLIT_PADDING_X: f32 = 11.0;

/// 派生左侧主操作区的子热区节点键。
#[must_use]
pub const fn toggle_split_main_node(node: u64) -> u64 {
    node ^ 0xFE
}

/// 派生右侧下拉区的子热区节点键。
#[must_use]
pub const fn toggle_split_dropdown_node(node: u64) -> u64 {
    node ^ 0xFF
}

/// 切换分裂按钮支持的键盘按键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToggleSplitKey {
    /// Enter 键。
    Enter,
    /// Space 键。
    Space,
    /// 下箭头（展开菜单）。
    ArrowDown,
    /// Escape 键（收起关闭菜单）。
    Escape,
}

/// 切换分裂按钮的两个交互分区。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToggleSplitPart {
    /// 左侧主切换操作区。
    Primary,
    /// 右侧下拉菜单触发区。
    Secondary,
}

/// 切换分裂按钮描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ToggleSplitButtonDesc {
    /// 控件矩形。
    pub rect: Rect,
    /// 无障碍标签与主按钮文本。
    pub label: String,
    /// 圆角半径。
    pub radius: f32,
    /// 右侧下拉区宽度。
    pub split_width: f32,
    /// 禁用交互。
    pub disabled: bool,
    /// 绘制顺序键。
    pub z: u16,
    /// 可选前置统一图标（支持内置矢量与外部彩色纹理）。
    pub widget_icon: Option<WidgetIcon>,
    /// 视觉角色（默认 [`ButtonVariant::Secondary`]；支持 [`ButtonVariant::Subtle`] 精简命令栏外观）。
    pub variant: ButtonVariant,
    /// 可选最小高度（逻辑像素，用于工具栏 28–32dp 紧凑高度适配）。
    pub min_height: Option<f32>,
    /// 标准尺寸档位（对齐 [`ButtonSize`]，默认 [`ButtonSize::Md`] 即 32px）。
    pub size: ButtonSize,
    /// 可选受控选中态；`Some(v)` 时每帧同步至 [`ToggleSplitButtonState::checked`]，`None` 时由控件自主切换。
    pub checked: Option<bool>,
}

impl ToggleSplitButtonDesc {
    /// 使用默认度量创建切换分裂按钮。
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            radius: TOGGLE_SPLIT_RADIUS,
            split_width: TOGGLE_SPLIT_DROPDOWN_WIDTH,
            disabled: false,
            z: 708,
            widget_icon: None,
            variant: ButtonVariant::Secondary,
            min_height: None,
            size: ButtonSize::Md,
            checked: None,
        }
    }

    /// 声明式无矩形便捷构造（布局期自动按图标、文本与下拉区测量固有尺寸）。
    #[must_use]
    pub fn label(label: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, label)
    }

    /// 设置圆角半径。
    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    /// 设置下拉区分隔宽度（自动钳制不低于紧凑热区下限 [`TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH`]）。
    #[must_use]
    pub fn with_split_width(mut self, width: f32) -> Self {
        if width.is_finite() && width > 0.0 {
            self.split_width = width.max(TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH);
        }
        self
    }

    /// 设置为禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置绘制图层顺序键。
    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    /// 在主区标签前附加内置 [`FluentIcon`] 矢量图标。
    #[must_use]
    pub fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.widget_icon = Some(WidgetIcon::fluent(icon));
        self
    }

    /// 在主区标签前附加统一图标（[`WidgetIcon`]，支持内置矢量与外部彩色纹理）。
    #[must_use]
    pub fn with_widget_icon(mut self, icon: WidgetIcon) -> Self {
        self.widget_icon = (icon != WidgetIcon::None).then_some(icon);
        self
    }

    /// 设置按钮视觉角色（如 [`ButtonVariant::Secondary`] 或 [`ButtonVariant::Subtle`]）。
    #[must_use]
    pub fn with_variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// [`Self::with_variant`] 的简写别名。
    #[must_use]
    pub fn variant(self, variant: ButtonVariant) -> Self {
        self.with_variant(variant)
    }

    /// 显式指定控件最小高度（逻辑像素，如工具栏紧凑高度 `28.0`）。
    ///
    /// 非正或非有限值自动忽略。
    #[must_use]
    pub fn with_min_height(mut self, height: f32) -> Self {
        self.min_height = (height.is_finite() && height > 0.0).then_some(height);
        self
    }

    /// 设置标准尺寸档位（如 [`ButtonSize::Sm`] 对应 28px 紧凑工具栏高度）。
    #[must_use]
    pub fn with_size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// 设置受控选中态（每帧自动同步至内部状态）。
    #[must_use]
    pub fn with_checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// 返回当前生效的前置图标（忽略 [`WidgetIcon::None`]）。
    #[must_use]
    pub fn effective_widget_icon(&self) -> Option<&WidgetIcon> {
        self.widget_icon
            .as_ref()
            .filter(|icon| **icon != WidgetIcon::None)
    }

    /// 解析当前生效的下拉区宽度（始终不低于 [`TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH`]）。
    #[must_use]
    pub fn effective_split_width(&self) -> f32 {
        if self.split_width.is_finite() && self.split_width > 0.0 {
            self.split_width.max(TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH)
        } else {
            TOGGLE_SPLIT_DROPDOWN_WIDTH
        }
    }

    /// 解析当前生效的目标高度（优先 `min_height`，否则回退至 `size.height()`）。
    #[must_use]
    pub fn effective_height(&self) -> f32 {
        self.min_height
            .filter(|h| h.is_finite() && *h > 0.0)
            .unwrap_or_else(|| self.size.height())
    }

    /// 左侧主操作区矩形。
    #[must_use]
    pub fn main_rect(&self) -> Rect {
        let split_w = self.effective_split_width();
        let max_split = if self.rect.width() >= split_w + 24.0 {
            split_w
        } else {
            self.rect.width() * 0.4
        };
        let split = split_w.min(max_split).max(0.0);
        Rect::new(
            self.rect.origin.x,
            self.rect.origin.y,
            (self.rect.size.x - split).max(0.0),
            self.rect.size.y,
        )
    }

    /// 右侧下拉区矩形。
    #[must_use]
    pub fn dropdown_rect(&self) -> Rect {
        let main = self.main_rect();
        Rect::new(
            main.max().x,
            self.rect.origin.y,
            (self.rect.size.x - main.size.x).max(0.0),
            self.rect.size.y,
        )
    }

    /// 按真实文本整形结果测量控件固有尺寸（计入前置图标、图标-文字间距、分隔线与下拉区热区宽度）。
    #[must_use]
    pub fn measure_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let has_icon = self.effective_widget_icon().is_some();
        let has_label = !self.label.is_empty();
        let label_w = if has_label {
            text_ctx.measure_line(&self.label, 14.0, 400).x.ceil()
        } else {
            0.0
        };
        let icon_w = if has_icon {
            TOGGLE_SPLIT_ICON_SIZE
        } else {
            0.0
        };
        let icon_gap = if has_icon && has_label {
            TOGGLE_SPLIT_ICON_GAP
        } else {
            0.0
        };
        let pad_x = if has_icon && !has_label {
            8.0
        } else {
            TOGGLE_SPLIT_PADDING_X
        };
        let divider_w = 1.0;
        let split_w = self.effective_split_width();
        let main_w = pad_x * 2.0 + icon_w + icon_gap + label_w;
        let min_total_w = if has_label {
            64.0
        } else {
            32.0 + divider_w + split_w
        };
        let w = (main_w + divider_w + split_w)
            .max(self.rect.width())
            .max(min_total_w);
        let h = self.effective_height().max(self.rect.height());
        Vec2::new(w, h)
    }

    /// 以独立的主区与下拉区控制状态完成排版塑形并输出控件图元。
    #[must_use]
    pub fn render_laid_out_with_part_states(
        &self,
        node: u64,
        rect: Rect,
        main_control: ControlState,
        dropdown_control: ControlState,
        state: &ToggleSplitButtonState,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let main = desc.main_rect();
        let has_icon = desc.effective_widget_icon().is_some();
        let text_left = if has_icon {
            main.origin.x + TOGGLE_SPLIT_PADDING_X + TOGGLE_SPLIT_ICON_SIZE + TOGGLE_SPLIT_ICON_GAP
        } else {
            main.origin.x + TOGGLE_SPLIT_PADDING_X
        };
        let content_r = Rect::new(
            text_left,
            main.origin.y,
            (main.max().x - TOGGLE_SPLIT_PADDING_X - text_left).max(0.0),
            main.height(),
        );
        let mut glyphs = if desc.label.is_empty() {
            Vec::new()
        } else {
            let mut shaped = text_ctx.shape_line(
                &desc.label,
                content_r,
                14.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            );
            shaped.retain(|quad| quad.rect.origin.x < main.max().x - TOGGLE_SPLIT_PADDING_X);
            shaped
        };
        render_toggle_split_button_with_part_states(
            node,
            &desc,
            state,
            main_control,
            dropdown_control,
            &mut glyphs,
        )
    }
}

/// 切换分裂按钮状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToggleSplitButtonState {
    /// 左侧主按钮是否处于选中态。
    pub checked: bool,
    /// 右侧菜单是否展开。
    pub menu_open: bool,
}

impl ToggleSplitButtonState {
    /// 创建未选中、菜单收起的状态。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 切换左侧选中态。
    pub fn toggle(&mut self) {
        self.checked = !self.checked;
    }

    /// 切换右侧菜单展开态。
    pub fn toggle_menu(&mut self) {
        self.menu_open = !self.menu_open;
    }

    /// 展开右侧菜单。
    pub fn open_menu(&mut self) {
        self.menu_open = true;
    }

    /// 收起关闭右侧菜单。
    pub fn close_menu(&mut self) {
        self.menu_open = false;
    }

    /// 处理具体分区的键盘按键交互。若状态发生改变则返回 `true`。
    pub fn handle_key(&mut self, part: ToggleSplitPart, key: ToggleSplitKey) -> bool {
        match (part, key) {
            (ToggleSplitPart::Primary, ToggleSplitKey::Enter | ToggleSplitKey::Space) => {
                self.toggle();
                true
            }
            (ToggleSplitPart::Secondary, ToggleSplitKey::Enter | ToggleSplitKey::Space) => {
                self.toggle_menu();
                true
            }
            (_, ToggleSplitKey::ArrowDown) => {
                if !self.menu_open {
                    self.menu_open = true;
                    true
                } else {
                    false
                }
            }
            (_, ToggleSplitKey::Escape) => {
                if self.menu_open {
                    self.menu_open = false;
                    true
                } else {
                    false
                }
            }
        }
    }
}

/// 将键盘激活折叠进视觉状态。
#[must_use]
pub fn keyboard_activation(state: ControlState, space_or_enter_down: bool) -> ControlState {
    if space_or_enter_down && state.focused && !state.disabled {
        ControlState {
            phase: PointerPhase::Pressed,
            ..state
        }
    } else {
        state
    }
}

/// 输出切换分裂按钮的图元、两个命中区域与语义节点。
#[must_use]
pub fn emit_toggle_split_button(
    node: u64,
    desc: &ToggleSplitButtonDesc,
    state: &ToggleSplitButtonState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    render_toggle_split_button_with_part_states(node, desc, state, control, control, glyphs)
}

/// 使用独立的主区与下拉区控制状态输出切换分裂按钮的图元、图标、命中区域与语义节点。
#[must_use]
pub fn render_toggle_split_button_with_part_states(
    node: u64,
    desc: &ToggleSplitButtonDesc,
    state: &ToggleSplitButtonState,
    main_control: ControlState,
    dropdown_control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let radius = desc.radius;
    let z = desc.z;
    let disabled = main_control.disabled || dropdown_control.disabled || desc.disabled;
    let checked = state.checked || main_control.selected || dropdown_control.selected;
    let subtle = matches!(desc.variant, ButtonVariant::Subtle | ButtonVariant::Icon);
    let main_rect = desc.main_rect();
    let arrow_rect = desc.dropdown_rect();
    let divider_rect = Rect::new(
        main_rect.max().x - 0.5,
        rect.origin.y + 1.0,
        1.0,
        (rect.height() - 2.0).max(0.0),
    );
    let any_active = main_control.phase != PointerPhase::Idle
        || dropdown_control.phase != PointerPhase::Idle
        || state.menu_open;

    // 左侧主区填充：`checked` 收敛为克制 Fluent 2 柔底（`PRIMARY_SOFT`）+ 2px 指示条；
    // 未选中时 `Subtle` 静息透明、`Secondary` 沿用中性控件表面。
    let main_fill = if disabled {
        if subtle && !checked {
            Token::NONE
        } else {
            Token::CONTROL_DISABLED_BG
        }
    } else if checked {
        match main_control.phase {
            PointerPhase::Pressed => Token::CONTROL_PRESSED,
            PointerPhase::Hovered => Token::CONTROL_HOVER,
            PointerPhase::Idle => Token::PRIMARY_SOFT,
        }
    } else if subtle {
        match main_control.phase {
            PointerPhase::Pressed => Token::PRESSED,
            PointerPhase::Hovered => Token::HOVER,
            PointerPhase::Idle => Token::NONE,
        }
    } else {
        match main_control.phase {
            PointerPhase::Pressed => Token::CONTROL_PRESSED,
            PointerPhase::Hovered => Token::CONTROL_HOVER,
            PointerPhase::Idle => Token::CONTROL_FILL,
        }
    };

    // 右侧下拉区独立响应悬停/按下与菜单展开态，避免悬停一侧时错误连带高亮另一侧。
    let arrow_fill = if disabled {
        if subtle && !checked {
            Token::NONE
        } else {
            Token::CONTROL_DISABLED_BG
        }
    } else if state.menu_open {
        if subtle && !checked {
            Token::PRESSED
        } else {
            Token::CONTROL_PRESSED
        }
    } else if checked {
        match dropdown_control.phase {
            PointerPhase::Pressed => Token::CONTROL_PRESSED,
            PointerPhase::Hovered => Token::CONTROL_HOVER,
            PointerPhase::Idle => Token::PRIMARY_SOFT,
        }
    } else if subtle {
        match dropdown_control.phase {
            PointerPhase::Pressed => Token::PRESSED,
            PointerPhase::Hovered => Token::HOVER,
            PointerPhase::Idle => Token::NONE,
        }
    } else {
        match dropdown_control.phase {
            PointerPhase::Pressed => Token::CONTROL_PRESSED,
            PointerPhase::Hovered => Token::CONTROL_HOVER,
            PointerPhase::Idle => Token::CONTROL_FILL,
        }
    };

    let divider = if disabled {
        if subtle && !checked {
            Token::NONE
        } else {
            Token::CONTROL_DISABLED_BORDER
        }
    } else if checked {
        Token::CONTROL_STROKE
    } else if subtle {
        if any_active {
            Token::CONTROL_STROKE_SUBTLE
        } else {
            Token::NONE
        }
    } else {
        Token::CONTROL_STROKE
    };

    let border = if subtle {
        Token::NONE
    } else if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };

    let main_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let arrow_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(9 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len() + 2);
    let mut icons = Vec::with_capacity(usize::from(desc.effective_widget_icon().is_some()));

    // 1. 左侧主区背景（左圆角）与 2. 右侧下拉区背景（右圆角），图元数严格恒定为 2。
    primitives.push(instance_rounded(
        main_rect,
        [radius, 0.0, 0.0, radius],
        main_fill,
        z,
    ));
    primitives.push(instance_rounded(
        arrow_rect,
        [0.0, radius, radius, 0.0],
        arrow_fill,
        z + 1,
    ));
    // 3. 中间分隔线与 4. 外框轮廓（Subtle 态使用 Token::NONE 占位，保证 24 态图元数恒定）。
    primitives.push(surface(divider_rect, 0.0, divider, z + 2));
    primitives.push(outlined(rect, radius, Token::NONE, border, 1.0, 0.0, z + 3));

    // 5. 底边浮起高光线（Subtle 或禁用态以透明占位图元保持 Stable Shape）。
    if !disabled && !subtle {
        let bottom_line = Rect::new(
            rect.origin.x + radius,
            rect.max().y - 1.0,
            (rect.width() - radius * 2.0).max(0.0),
            1.0,
        );
        primitives.push(surface(
            bottom_line,
            0.0,
            Token::CONTROL_STROKE_SECONDARY,
            z + 3,
        ));
    } else {
        primitives.push(surface(Rect::ZERO, 0.0, Token::NONE, z + 3));
    }
    // 6. 主区底部 2px 克制强调指示条（未选中或禁用态以透明占位保持 Stable Shape）。
    let indicator_inset = 6.0_f32.min(main_rect.width() * 0.25);
    let indicator_rect = Rect::new(
        main_rect.origin.x + indicator_inset,
        main_rect.max().y - 2.0,
        (main_rect.width() - indicator_inset * 2.0).max(0.0),
        2.0,
    );
    let indicator_fill = if checked && !disabled {
        Token::PRIMARY
    } else {
        Token::NONE
    };
    primitives.push(surface(indicator_rect, 1.0, indicator_fill, z + 3));

    // 主区可选前置图标（延迟图标通道渲染，不改变图元池数量）。
    if let Some(icon) = desc.effective_widget_icon() {
        let icon_left = if desc.label.is_empty() {
            main_rect.center().x - TOGGLE_SPLIT_ICON_SIZE * 0.5
        } else {
            main_rect.origin.x + TOGGLE_SPLIT_PADDING_X
        };
        let icon_rect = Rect::new(
            icon_left,
            main_rect.center().y - TOGGLE_SPLIT_ICON_SIZE * 0.5,
            TOGGLE_SPLIT_ICON_SIZE,
            TOGGLE_SPLIT_ICON_SIZE,
        );
        let motion = widget_icon_motion_action(
            icon,
            0,
            Some(toggle_split_main_node(node)),
            EnterDelayToken::Micro,
            disabled,
            checked,
            IconMotionOverride::Default,
        );
        push_widget_icon_command_with_motion(
            icon,
            icon_rect,
            TOGGLE_SPLIT_ICON_SIZE,
            main_ink,
            disabled,
            z + 4,
            motion,
            &mut icons,
        );
    }

    // 6-7. 下拉箭头 `▾`（两条解析矢量描边）。
    let acx = arrow_rect.center().x;
    let acy = arrow_rect.center().y + 0.5;
    curve_stroke(
        [acx - 3.0, acy - 1.5],
        [acx, acy + 1.5],
        0.75,
        arrow_ink,
        z + 4,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [acx, acy + 1.5],
        [acx + 3.0, acy - 1.5],
        0.75,
        arrow_ink,
        z + 4,
        &mut primitives,
        &mut payloads,
    );
    emit_glyphs(glyphs, main_ink, z + 4, &mut primitives, &mut payloads);

    // 8. 声明式键盘焦点视觉（由统一 Focus Adorner Pass 绘制双层高对比度焦点框）。
    let any_focus_visible =
        (main_control.focus_visible || dropdown_control.focus_visible) && !disabled;
    let focus_visual =
        any_focus_visible.then(|| crate::FocusVisualSpec::standard(rect, radius));

    let main_node = toggle_split_main_node(node);
    let arrow_node = toggle_split_dropdown_node(node);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        focus_visual,
        ..Default::default()
    };
    if !disabled {
        out.hit = Some(
            HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
                .with_shape(Shape::Rounded { radii: [radius; 4], corner_n: 2.0 })
                .with_cursor(CursorKind::Pointer),
        );
        out.sub_hits.push(
            HitRegion::new(main_node, BUTTON_LAYER, u32::from(z + 4), main_rect)
                .with_shape(Shape::Rounded {
                    radii: [radius, 0.0, 0.0, radius],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer),
        );
        out.sub_hits.push(
            HitRegion::new(arrow_node, BUTTON_LAYER, u32::from(z + 4), arrow_rect)
                .with_shape(Shape::Rounded {
                    radii: [0.0, radius, radius, 0.0],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer),
        );
    }

    let toggled = if checked {
        Toggled::True
    } else {
        Toggled::False
    };
    let a11y_label = if desc.label.is_empty() {
        "Toggle".to_owned()
    } else {
        desc.label.clone()
    };
    let root = A11yNode::new(Role::Button, a11y_label.clone(), rect)
        .clickable()
        .disabled(disabled)
        .with_toggled(toggled);
    out.a11y = Some(root);
    let main_a11y = A11yNode::new(Role::Button, a11y_label, main_rect)
        .clickable()
        .disabled(disabled)
        .with_toggled(toggled);
    out.sub_a11y.push((main_node, main_a11y));
    let mut arrow_a11y = A11yNode::new(Role::Button, "More options", arrow_rect)
        .clickable()
        .disabled(disabled)
        .expanded(state.menu_open);
    arrow_a11y.actions.insert(A11yAction::Expand);
    arrow_a11y.actions.insert(A11yAction::Collapse);
    out.sub_a11y.push((arrow_node, arrow_a11y));
    if state.menu_open {
        out.begin_focus_scope(
            unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(
                node ^ 0x5453_424D_4F44,
            ))
            .with_shortcut_context(unbound_input::commands::builtin_contexts::MODAL),
        );
    }
    out.begin_focus_scope(
        unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(
            node ^ 0x5453_4244_5250,
        ))
        .with_shortcut_context(unbound_input::commands::builtin_contexts::DROPDOWN),
    );
    out.push_focus_node(
        unbound_input::FocusNode::new(unbound_input::FocusId::new(main_node))
            .with_enabled(!disabled)
            .with_activation(unbound_input::ActivationPolicy::Button)
            .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
    );
    out.push_focus_node(
        unbound_input::FocusNode::new(unbound_input::FocusId::new(arrow_node))
            .with_enabled(!disabled)
            .with_activation(unbound_input::ActivationPolicy::Button)
            .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
    );
    out.end_focus_scope();
    if state.menu_open {
        out.end_focus_scope();
    }
    out.focusable = !disabled;
    out
}

impl UiWidget for ToggleSplitButtonDesc {
    type State = ToggleSplitButtonState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::OverlayHost;

    fn initial_state(&self) -> Self::State {
        ToggleSplitButtonState {
            checked: self.checked.unwrap_or(false),
            menu_open: false,
        }
    }

    fn sync_state(&self, state: &mut Self::State) {
        if let Some(checked) = self.checked {
            state.checked = checked;
        }
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.measure_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        let mut desc = self.clone();
        desc.rect = rect;
        let main_r = desc.main_rect();
        let dropdown_r = desc.dropdown_rect();
        match event {
            WidgetInputEvent::PointerDown { pos, .. } => {
                if dropdown_r.contains_point(*pos) {
                    state.toggle_menu();
                    WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(state.menu_open))
                } else if main_r.contains_point(*pos) {
                    state.toggle();
                    WidgetReduceOutcome::with_intent(WidgetIntent::Toggle(state.checked))
                } else {
                    WidgetReduceOutcome::ignored()
                }
            }
            WidgetInputEvent::Command { id, .. } if !ctx.is_key_repeat => {
                use unbound_input::commands::builtin_commands as bc;
                let key = match id.as_str() {
                    bc::NAV_CONFIRM => Some(ToggleSplitKey::Enter),
                    bc::DROPDOWN_OPEN | bc::NAV_DOWN => Some(ToggleSplitKey::ArrowDown),
                    bc::DROPDOWN_CLOSE | bc::NAV_CANCEL => Some(ToggleSplitKey::Escape),
                    _ => None,
                };
                let Some(k) = key else {
                    return WidgetReduceOutcome::ignored();
                };
                let part = if ctx.active_sub_key == Some(toggle_split_dropdown_node(ctx.host_key)) {
                    ToggleSplitPart::Secondary
                } else {
                    ToggleSplitPart::Primary
                };
                let prev_checked = state.checked;
                let prev_open = state.menu_open;
                if !state.handle_key(part, k) {
                    return WidgetReduceOutcome::ignored();
                }
                if state.checked != prev_checked {
                    WidgetReduceOutcome::with_intent(WidgetIntent::Toggle(state.checked))
                } else if state.menu_open != prev_open {
                    WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(state.menu_open))
                } else {
                    WidgetReduceOutcome::consumed()
                }
            }
            // shortcut-gate: allow: Space 无对应 CommandId，保持空格触发语义
            WidgetInputEvent::KeyDown(chord) => {
                if ctx.is_key_repeat || chord.ctrl || chord.alt || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                // shortcut-gate: allow: WAI-ARIA Space 激活无对应内置 CommandId
                let Some(k) = matches!(chord.key, KeyName::Named("Space") | KeyName::Char(' '))
                    .then_some(ToggleSplitKey::Space)
                else {
                    return WidgetReduceOutcome::ignored();
                };
                let part = if ctx.active_sub_key == Some(toggle_split_dropdown_node(ctx.host_key)) {
                    ToggleSplitPart::Secondary
                } else {
                    ToggleSplitPart::Primary
                };
                let prev_checked = state.checked;
                let prev_open = state.menu_open;
                if !state.handle_key(part, k) {
                    return WidgetReduceOutcome::ignored();
                }
                if state.checked != prev_checked {
                    WidgetReduceOutcome::with_intent(WidgetIntent::Toggle(state.checked))
                } else if state.menu_open != prev_open {
                    WidgetReduceOutcome::with_intent(WidgetIntent::Expanded(state.menu_open))
                } else {
                    WidgetReduceOutcome::consumed()
                }
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        self.render_laid_out_with_part_states(node, rect, control, control, state, text_ctx)
    }
}

fn instance_rounded(
    rect: Rect,
    radii: [f32; 4],
    fill: Token,
    z: u16,
) -> unbound_gpu::data::GpuPrimitiveInstance {
    crate::primitive::instance(
        rect,
        radii,
        fill,
        Token::NONE,
        0.0,
        0.0,
        unbound_gpu::data::PrimType::RoundedRect,
        unbound_gpu::data::SubElement::Background,
        z,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> ToggleSplitButtonDesc {
        ToggleSplitButtonDesc::new(Rect::new(0.0, 0.0, 180.0, TOGGLE_SPLIT_HEIGHT), "Bold")
    }

    fn with_text_ctx<R>(f: impl FnOnce(&mut TextCtx<'_>) -> R) -> R {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        f(&mut text_ctx)
    }

    #[test]
    fn the_two_halves_have_separate_hit_regions() {
        let out = emit_toggle_split_button(
            1,
            &desc(),
            &ToggleSplitButtonState::new(),
            ControlState::default(),
            &mut [],
        );
        assert_eq!(out.sub_hits.len(), 2);
        assert!(out.sub_hits[0].bounds.max().x <= out.sub_hits[1].bounds.origin.x + 0.5);
        assert_eq!(out.sub_hits[0].node, toggle_split_main_node(1));
        assert_eq!(out.sub_hits[1].node, toggle_split_dropdown_node(1));
        assert_eq!(
            out.focus_emits
                .iter()
                .filter(|emit| matches!(emit, crate::FocusEmit::Node(_)))
                .count(),
            2
        );
    }

    #[test]
    fn checking_the_main_half_uses_restrained_soft_fill_and_indicator() {
        let out = emit_toggle_split_button(
            1,
            &desc(),
            &ToggleSplitButtonState {
                checked: true,
                menu_open: false,
            },
            ControlState::default(),
            &mut [],
        );
        assert_eq!(
            out.primitives[0].fill_token_or_uv as u16,
            Token::PRIMARY_SOFT.raw()
        );
        assert_eq!(
            out.primitives[1].fill_token_or_uv as u16,
            Token::PRIMARY_SOFT.raw()
        );
        assert_eq!(
            out.primitives[5].fill_token_or_uv as u16,
            Token::PRIMARY.raw()
        );
        assert!((out.primitives[5].size[1] - 2.0).abs() < 1e-3);
        let node = out.sub_a11y[0].1.clone();
        assert_eq!(node.toggled, Some(Toggled::True));
        assert!(!node.selected);
    }

    #[test]
    fn subtle_variant_is_transparent_at_rest_and_highlights_parts_independently() {
        let subtle_desc = desc().with_variant(ButtonVariant::Subtle);
        let rest = emit_toggle_split_button(
            1,
            &subtle_desc,
            &ToggleSplitButtonState::new(),
            ControlState::default(),
            &mut [],
        );
        // 未选中静息态：主区、下拉区、分隔线与外框均为透明。
        assert_eq!(
            rest.primitives[0].fill_token_or_uv as u16,
            Token::NONE.raw()
        );
        assert_eq!(
            rest.primitives[1].fill_token_or_uv as u16,
            Token::NONE.raw()
        );
        assert_eq!(
            rest.primitives[2].fill_token_or_uv as u16,
            Token::NONE.raw()
        );
        assert_eq!(
            rest.primitives[3].border_token_or_tex as u16,
            Token::NONE.raw()
        );

        // 仅悬停主区：主区呈悬停薄纱、下拉区保持透明、分隔线显露微妙描边。
        let hovered_main = render_toggle_split_button_with_part_states(
            1,
            &subtle_desc,
            &ToggleSplitButtonState::new(),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            ControlState::default(),
            &mut [],
        );
        assert_eq!(
            hovered_main.primitives[0].fill_token_or_uv as u16,
            Token::HOVER.raw()
        );
        assert_eq!(
            hovered_main.primitives[1].fill_token_or_uv as u16,
            Token::NONE.raw()
        );
        assert_eq!(
            hovered_main.primitives[2].fill_token_or_uv as u16,
            Token::CONTROL_STROKE_SUBTLE.raw()
        );

        // 仅按下下拉区：主区保持透明、下拉区呈按下底色。
        let pressed_dropdown = render_toggle_split_button_with_part_states(
            1,
            &subtle_desc,
            &ToggleSplitButtonState::new(),
            ControlState::default(),
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &mut [],
        );
        assert_eq!(
            pressed_dropdown.primitives[0].fill_token_or_uv as u16,
            Token::NONE.raw()
        );
        assert_eq!(
            pressed_dropdown.primitives[1].fill_token_or_uv as u16,
            Token::PRESSED.raw()
        );

        // 选中态：主区与下拉区采用克制柔底，主区底部带 2px 强调指示条。
        let checked = emit_toggle_split_button(
            1,
            &subtle_desc,
            &ToggleSplitButtonState {
                checked: true,
                menu_open: false,
            },
            ControlState::default(),
            &mut [],
        );
        assert_eq!(
            checked.primitives[0].fill_token_or_uv as u16,
            Token::PRIMARY_SOFT.raw()
        );
        assert_eq!(
            checked.primitives[1].fill_token_or_uv as u16,
            Token::PRIMARY_SOFT.raw()
        );
        assert_eq!(
            checked.primitives[5].fill_token_or_uv as u16,
            Token::PRIMARY.raw()
        );
    }

    #[test]
    fn widget_icon_emits_icon_command_and_expands_measured_width() {
        let plain = ToggleSplitButtonDesc::label("Filter").with_min_height(28.0);
        let with_icon = ToggleSplitButtonDesc::label("Filter")
            .with_icon(FluentIcon::Filter)
            .with_min_height(28.0);
        let icon_only = ToggleSplitButtonDesc::label("")
            .with_widget_icon(WidgetIcon::fluent(FluentIcon::Filter))
            .with_split_width(28.0)
            .with_min_height(28.0);

        let (plain_sz, icon_sz, only_sz) = with_text_ctx(|ctx| {
            (
                plain.intrinsic_size(ctx),
                with_icon.intrinsic_size(ctx),
                icon_only.intrinsic_size(ctx),
            )
        });

        assert_eq!(plain_sz.y, 28.0);
        assert_eq!(icon_sz.y, 28.0);
        assert_eq!(only_sz.y, 28.0);
        assert!(
            (icon_sz.x - plain_sz.x - (TOGGLE_SPLIT_ICON_SIZE + TOGGLE_SPLIT_ICON_GAP)).abs() < 0.5,
            "icon width + gap must be included: plain={}, with_icon={}",
            plain_sz.x,
            icon_sz.x
        );
        assert!(only_sz.x >= 32.0 + 1.0 + TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH);

        let laid_out = with_text_ctx(|ctx| {
            with_icon.emit_laid_out(
                10,
                Rect::new(0.0, 0.0, icon_sz.x, icon_sz.y),
                ControlState::default(),
                &ToggleSplitButtonState::new(),
                ctx,
            )
        });
        assert_eq!(laid_out.icons.len(), 1);
        assert!(laid_out.sub_hits[1].bounds.width() >= TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH);
    }

    #[test]
    fn compact_toolbar_height_and_dropdown_hotzone_are_preserved() {
        let compact = ToggleSplitButtonDesc::label("Snap")
            .with_size(ButtonSize::Sm)
            .with_split_width(20.0);
        assert_eq!(compact.effective_height(), 28.0);
        assert_eq!(
            compact.effective_split_width(),
            TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH
        );
        let rect = Rect::new(0.0, 0.0, 72.0, 28.0);
        let mut sized = compact;
        sized.rect = rect;
        assert!(sized.dropdown_rect().width() >= TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH);
    }

    #[test]
    fn disabled_button_ignores_reduce_and_emits_no_hits() {
        let disabled_desc = desc().disabled(true);
        let mut state = ToggleSplitButtonState::new();
        let rect = disabled_desc.rect;
        let main_click = WidgetInputEvent::PointerDown {
            button: unbound_input::PointerButton::Left,
            pos: disabled_desc.main_rect().center(),
            click_count: 1,
            shift: false,
        };
        let drop_click = WidgetInputEvent::PointerDown {
            button: unbound_input::PointerButton::Left,
            pos: disabled_desc.dropdown_rect().center(),
            click_count: 1,
            shift: false,
        };
        assert!(!disabled_desc.reduce(&mut state, rect, &main_click, &crate::WidgetReduceCtx::default()).is_consumed());
        assert!(!disabled_desc.reduce(&mut state, rect, &drop_click, &crate::WidgetReduceCtx::default()).is_consumed());
        assert!(!state.checked);
        assert!(!state.menu_open);

        let out =
            emit_toggle_split_button(1, &disabled_desc, &state, ControlState::default(), &mut []);
        assert!(out.hit.is_none());
        assert!(out.sub_hits.is_empty());
        assert!(!out.focusable);
    }

    #[test]
    fn keyboard_activation_collapses_to_pressed() {
        let focused = ControlState {
            focused: true,
            ..ControlState::default()
        };
        let active = keyboard_activation(focused, true);
        assert_eq!(active.phase, PointerPhase::Pressed);

        let inactive = keyboard_activation(focused, false);
        assert_eq!(inactive.phase, PointerPhase::Idle);
    }

    #[test]
    fn keyboard_keys_drive_checked_and_menu_open_states() {
        let mut state = ToggleSplitButtonState::new();
        assert!(!state.checked);
        assert!(!state.menu_open);

        // 主操作区触发 Space / Enter 切换 checked
        assert!(state.handle_key(ToggleSplitPart::Primary, ToggleSplitKey::Space));
        assert!(state.checked);
        assert!(state.handle_key(ToggleSplitPart::Primary, ToggleSplitKey::Enter));
        assert!(!state.checked);

        // 下拉区触发 Space / Enter 切换 menu_open
        assert!(state.handle_key(ToggleSplitPart::Secondary, ToggleSplitKey::Space));
        assert!(state.menu_open);

        // Escape 关闭菜单
        assert!(state.handle_key(ToggleSplitPart::Secondary, ToggleSplitKey::Escape));
        assert!(!state.menu_open);

        // ArrowDown 展开菜单
        assert!(state.handle_key(ToggleSplitPart::Primary, ToggleSplitKey::ArrowDown));
        assert!(state.menu_open);
    }

    #[test]
    fn the_primitive_count_is_constant_across_states_for_secondary_and_subtle() {
        for candidate in [
            desc(),
            desc().with_variant(ButtonVariant::Subtle),
            desc()
                .with_variant(ButtonVariant::Subtle)
                .with_icon(FluentIcon::Filter),
        ] {
            let mut counts = Vec::new();
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        for selected in [false, true] {
                            let state = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let split = ToggleSplitButtonState {
                                checked: selected,
                                menu_open: focused,
                            };
                            counts.push(
                                emit_toggle_split_button(1, &candidate, &split, state, &mut [])
                                    .primitives
                                    .len(),
                            );
                        }
                    }
                }
            }
            assert!(
                counts.windows(2).all(|pair| pair[0] == pair[1]),
                "variant={:?} counts={counts:?}",
                candidate.variant
            );
        }
    }

    #[test]
    fn checked_hover_press_menu_open_and_disabled_preserve_restrained_tokens() {
        for variant in [ButtonVariant::Secondary, ButtonVariant::Subtle] {
            let d = desc().with_variant(variant);
            // 悬停主区：主区呈 CONTROL_HOVER，下拉区保持 PRIMARY_SOFT，指示条保持 PRIMARY。
            let hovered_main = render_toggle_split_button_with_part_states(
                1,
                &d,
                &ToggleSplitButtonState {
                    checked: true,
                    menu_open: false,
                },
                ControlState {
                    phase: PointerPhase::Hovered,
                    ..ControlState::default()
                },
                ControlState::default(),
                &mut [],
            );
            assert_eq!(
                hovered_main.primitives[0].fill_token_or_uv as u16,
                Token::CONTROL_HOVER.raw()
            );
            assert_eq!(
                hovered_main.primitives[1].fill_token_or_uv as u16,
                Token::PRIMARY_SOFT.raw()
            );
            assert_eq!(
                hovered_main.primitives[5].fill_token_or_uv as u16,
                Token::PRIMARY.raw()
            );

            // 菜单展开态：下拉区呈 CONTROL_PRESSED，主区保持 PRIMARY_SOFT，焦点环按契约发射。
            let menu_open = render_toggle_split_button_with_part_states(
                1,
                &d,
                &ToggleSplitButtonState {
                    checked: true,
                    menu_open: true,
                },
                ControlState {
                    focused: true,
                    focus_visible: true,
                    ..ControlState::default()
                },
                ControlState::default(),
                &mut [],
            );
            assert_eq!(
                menu_open.primitives[0].fill_token_or_uv as u16,
                Token::PRIMARY_SOFT.raw()
            );
            assert_eq!(
                menu_open.primitives[1].fill_token_or_uv as u16,
                Token::CONTROL_PRESSED.raw()
            );
            assert!(menu_open.focus_visual.is_some());

            // 禁用态：主区与下拉区为 CONTROL_DISABLED_BG，指示条透明，无焦点环。
            let disabled = emit_toggle_split_button(
                1,
                &d.clone().disabled(true),
                &ToggleSplitButtonState {
                    checked: true,
                    menu_open: false,
                },
                ControlState {
                    focused: true,
                    focus_visible: true,
                    disabled: true,
                    ..ControlState::default()
                },
                &mut [],
            );
            assert_eq!(
                disabled.primitives[0].fill_token_or_uv as u16,
                Token::CONTROL_DISABLED_BG.raw()
            );
            assert_eq!(
                disabled.primitives[5].fill_token_or_uv as u16,
                Token::NONE.raw()
            );
            assert!(disabled.focus_visual.is_none());
        }
    }
}
