//! SplitButton：带下拉菜单触发器的组合操作按钮。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::button::{BUTTON_LAYER, ButtonVariant};
use crate::primitive::{curve_stroke, glyphs as emit_glyphs, instance, outlined, surface};
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use crate::shell::{WidgetIcon, push_widget_icon_command_with_motion, widget_icon_motion_action};
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 下拉触发器的固定宽度。对齐 WinUI `SplitButtonSecondaryButtonSize = 36`。
pub const DROPDOWN_WIDTH: f32 = 36.0;
/// 分裂按钮前置图标默认光学尺寸。
pub const SPLIT_BUTTON_ICON_SIZE: f32 = 16.0;
/// 分裂按钮前置图标与标签之间的水平间距。
pub const SPLIT_BUTTON_ICON_GAP: f32 = 8.0;

/// 分裂按钮描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SplitButtonDesc {
    pub rect: Rect,
    pub label: String,
    /// 可选前置统一图标（默认 [`WidgetIcon::None`]）。
    pub icon: WidgetIcon,
    pub variant: ButtonVariant,
    pub radius: f32,
    pub disabled: bool,
    /// 图标交互微动效覆写模式（默认 [`IconMotionOverride::Default`]）。
    pub icon_motion: IconMotionOverride,
}

impl SplitButtonDesc {
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            icon: WidgetIcon::None,
            // WinUI DefaultSplitButtonStyle 的底色是 ControlFillColorDefault，
            // 不是强调色；Primary 变体保留给「已选中」的 SplitButton。
            variant: ButtonVariant::Secondary,
            // WinUI SplitButton CornerRadius = ControlCornerRadius = 4。
            radius: 4.0,
            disabled: false,
            icon_motion: IconMotionOverride::Default,
        }
    }

    #[must_use]
    pub fn label(label: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, label)
    }

    /// 附加前置统一图标（支持单色、双色预设与多色图标）。
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    #[must_use]
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 覆写前置图标的交互微动效模式（默认 [`IconMotionOverride::Default`]）。
    #[must_use]
    pub const fn with_icon_motion(mut self, icon_motion: IconMotionOverride) -> Self {
        self.icon_motion = icon_motion;
        self
    }
}

/// 分裂按钮状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SplitButtonState {
    pub menu_open: bool,
    pub main_pressed: bool,
    pub arrow_pressed: bool,
}

impl SplitButtonState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// 输出分裂按钮的图元与命中区域。
#[must_use]
pub fn emit_split_button(
    node: u64,
    desc: &SplitButtonDesc,
    state: &SplitButtonState,
    control: ControlState,
) -> WidgetOutput {
    emit_split_button_with_glyphs(node, desc, state, control, &[])
}

/// 输出带文本字形的分裂按钮图元与命中区域。
#[must_use]
pub fn emit_split_button_with_glyphs(
    node: u64,
    desc: &SplitButtonDesc,
    state: &SplitButtonState,
    control: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let rect = desc.rect;
    let arrow_w = DROPDOWN_WIDTH.min(rect.width() * 0.4);
    let main_w = (rect.width() - arrow_w).max(0.0);
    let z = 700u16;

    let main_rect = Rect::new(rect.origin.x, rect.origin.y, main_w, rect.height());
    let arrow_rect = Rect::new(
        rect.origin.x + main_w,
        rect.origin.y,
        arrow_w,
        rect.height(),
    );
    // 分隔线占满整列高度。WinUI 模板里它是独立的 1px 网格列。
    let divider_rect = Rect::new(
        rect.origin.x + main_w - 0.5,
        rect.origin.y,
        1.0,
        rect.height(),
    );

    let disabled = control.disabled || desc.disabled;
    // Primary 变体对应 WinUI 的 Checked 配色（强调色 + on-accent 文字），
    // 其余变体使用 DefaultSplitButtonStyle 的中性表面。
    let accent = desc.variant == ButtonVariant::Primary;
    let bg_token = if disabled {
        // SplitButtonBackgroundDisabled = ControlFillColorDisabled。
        Token::CONTROL_DISABLED_BG
    } else if accent {
        if control.phase == PointerPhase::Pressed || state.main_pressed {
            // SplitButtonBackgroundCheckedPressed = AccentFillColorTertiary。
            Token::PRIMARY_PRESSED
        } else if control.phase == PointerPhase::Hovered {
            // SplitButtonBackgroundCheckedPointerOver = AccentFillColorSecondary。
            Token::PRIMARY_HOVER
        } else {
            // SplitButtonBackgroundChecked = AccentFillColorDefault。
            Token::PRIMARY
        }
    } else if control.phase == PointerPhase::Pressed || state.main_pressed {
        // SplitButtonBackgroundPressed = ControlFillColorTertiary。
        Token::CONTROL_PRESSED
    } else if control.phase == PointerPhase::Hovered {
        // SplitButtonBackgroundPointerOver = ControlFillColorSecondary。
        Token::CONTROL_HOVER
    } else {
        // SplitButtonBackground = ControlFillColorDefault。
        Token::CONTROL_FILL
    };
    let divider_token = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if accent {
        // SplitButtonBorderBrushCheckedDivider = ControlStrokeColorOnAccentTertiary。
        Token::PRIMARY_PRESSED
    } else {
        // SplitButtonBorderBrushDivider = ControlStrokeColorDefault。
        Token::CONTROL_STROKE
    };

    // 1. 主操作按钮背景表面（仅左侧圆角）
    out.primitives.push(instance(
        main_rect,
        [desc.radius, 0.0, 0.0, desc.radius],
        bg_token,
        Token::NONE,
        0.0,
        0.0,
        unbound_gpu::data::PrimType::RoundedRect,
        unbound_gpu::data::SubElement::Background,
        z,
    ));

    // 2. 下拉触发器背景表面（仅右侧圆角）
    let arrow_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.menu_open || state.arrow_pressed {
        if accent {
            Token::PRIMARY_PRESSED
        } else {
            Token::CONTROL_PRESSED
        }
    } else {
        bg_token
    };
    out.primitives.push(instance(
        arrow_rect,
        [0.0, desc.radius, desc.radius, 0.0],
        arrow_bg,
        Token::NONE,
        0.0,
        0.0,
        unbound_gpu::data::PrimType::RoundedRect,
        unbound_gpu::data::SubElement::Background,
        z + 1,
    ));

    // 3. 分隔线
    out.primitives
        .push(surface(divider_rect, 0.0, divider_token, z + 2));

    // 4. 外框轮廓边框（SplitButtonBorderThemeThickness = 1）
    out.primitives.push(outlined(
        rect,
        desc.radius,
        Token::NONE,
        if accent && !disabled {
            Token::PRIMARY
        } else {
            Token::CONTROL_STROKE
        },
        1.0,
        0.0,
        z + 3,
    ));

    // 5. 下拉箭头与标签字形
    //
    // 箭头取 `SplitButtonForegroundSecondary`（TextFillColorSecondary），
    // 主标签取 `SplitButtonForeground`（TextFillColorPrimary）。
    let (arrow_ink, ink) = if disabled {
        (Token::TEXT_DISABLED, Token::TEXT_DISABLED)
    } else if accent {
        (Token::ON_PRIMARY, Token::ON_PRIMARY)
    } else {
        (Token::TEXT_SECONDARY, Token::TEXT_PRIMARY)
    };
    // WinUI 的下拉图标居中于 36px 触发区，中心在中心微偏 0.5px。
    let acx = arrow_rect.center().x - 0.5;
    let acy = arrow_rect.center().y;
    curve_stroke(
        [acx - 3.5, acy - 2.0],
        [acx, acy + 1.5],
        0.75,
        arrow_ink,
        z + 4,
        &mut out.primitives,
        &mut out.payloads,
    );
    curve_stroke(
        [acx, acy + 1.5],
        [acx + 3.5, acy - 2.0],
        0.75,
        arrow_ink,
        z + 4,
        &mut out.primitives,
        &mut out.payloads,
    );
    let mut shifted_glyphs: Option<Vec<GlyphQuad>> = None;
    if desc.icon != WidgetIcon::None {
        let icon_size = SPLIT_BUTTON_ICON_SIZE
            .min(main_rect.width().max(0.0))
            .min(main_rect.height().max(0.0));
        let icon_rect = if label_glyphs.is_empty() {
            main_rect
        } else {
            let r = Rect::new(
                main_rect.origin.x + 11.0,
                main_rect.origin.y + (main_rect.height() - icon_size) * 0.5,
                icon_size,
                icon_size,
            );
            let min_text_x = r.max().x + SPLIT_BUTTON_ICON_GAP;
            if let Some(first_x) = label_glyphs
                .iter()
                .map(|q| q.rect.origin.x)
                .reduce(f32::min)
            {
                if first_x < min_text_x {
                    let dx = min_text_x - first_x;
                    shifted_glyphs = Some(
                        label_glyphs
                            .iter()
                            .copied()
                            .map(|mut quad| {
                                quad.rect.origin.x += dx;
                                quad
                            })
                            .collect(),
                    );
                }
            }
            r
        };
        let motion = widget_icon_motion_action(
            &desc.icon,
            0,
            None,
            EnterDelayToken::Micro,
            disabled,
            control.selected,
            desc.icon_motion,
        );
        push_widget_icon_command_with_motion(
            &desc.icon,
            icon_rect,
            icon_size,
            ink,
            disabled,
            z + 4,
            motion,
            &mut out.icons,
        );
    }

    let final_glyphs = shifted_glyphs.as_deref().unwrap_or(label_glyphs);
    if !final_glyphs.is_empty() {
        emit_glyphs(
            final_glyphs,
            ink,
            z + 4,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    // 6. 焦点环
    if control.focus_visible && !disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(rect, desc.radius));
    }

    // 多命中区域：主操作区与下拉箭头区
    let action_node = node ^ 0xFE;
    let arrow_node = node ^ 0xFF;

    if !disabled {
        out.sub_hits.push(
            HitRegion::new(action_node, BUTTON_LAYER, u32::from(z + 4), main_rect)
                .with_shape(Shape::Rounded {
                    radii: [desc.radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer),
        );
        out.sub_hits.push(
            HitRegion::new(arrow_node, BUTTON_LAYER, u32::from(z + 4), arrow_rect)
                .with_shape(Shape::Rounded {
                    radii: [desc.radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer),
        );
        out.hit = Some(
            HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
                .with_shape(Shape::Rounded {
                    radii: [desc.radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer),
        );
    }

    let a11y_label = if desc.label.is_empty() {
        "Split action".to_owned()
    } else {
        desc.label.clone()
    };
    out.a11y = Some(
        A11yNode::new(Role::Button, a11y_label.clone(), rect)
            .clickable()
            .disabled(disabled),
    );
    out.sub_a11y.push((
        action_node,
        A11yNode::new(Role::Button, a11y_label, main_rect)
            .clickable()
            .disabled(disabled),
    ));
    let mut arrow_a11y = A11yNode::new(Role::Button, "Options", arrow_rect)
        .clickable()
        .disabled(disabled)
        .expanded(state.menu_open);
    arrow_a11y.actions.insert(A11yAction::Expand);
    arrow_a11y.actions.insert(A11yAction::Collapse);
    out.sub_a11y.push((arrow_node, arrow_a11y));
    out.focusable = !disabled;
    if !disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(action_node))
                .with_activation(unbound_input::ActivationPolicy::Button),
        );
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(arrow_node))
                .with_activation(unbound_input::ActivationPolicy::Button),
        );
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icon_renderer::IconEmitContext;
    use unbound_icons::{DuotonePreset, FluentColorIcon, IconAtlas};

    #[test]
    fn default_split_button_has_no_icon_and_keeps_baseline_primitives() {
        let desc = SplitButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 32.0), "New");
        assert_eq!(desc.icon, WidgetIcon::None);
        let out = emit_split_button(1, &desc, &SplitButtonState::new(), ControlState::default());
        assert!(out.icons.is_empty());
        assert_eq!(out.primitives.len(), 6);
    }

    #[test]
    fn split_button_emits_icon_and_keeps_24_state_stable_shape() {
        let desc = SplitButtonDesc::new(Rect::new(0.0, 0.0, 152.0, 32.0), "New")
            .with_icon(DuotonePreset::NewAdd);
        let state = SplitButtonState::new();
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
                        let mut out = emit_split_button(1, &desc, &state, control);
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
            "SplitButton 24-state primitive counts diverged: {counts:?}"
        );
        assert!(counts[0] > 6);

        let color_desc = SplitButtonDesc::new(Rect::new(0.0, 0.0, 152.0, 32.0), "Folder")
            .with_icon(FluentColorIcon::Folder);
        let mut color_out = emit_split_button(2, &color_desc, &state, ControlState::default());
        assert_eq!(color_out.icons.len(), 1);
        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(&mut color_out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
        assert_eq!(color_out.primitives.len(), 7);
    }
}
