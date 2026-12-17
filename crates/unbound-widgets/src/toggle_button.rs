//! ToggleButton：选中后保持按下状态的双态切换按钮。

use accesskit::{Role, Toggled};
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::button::{BUTTON_LAYER, ink_bounds};
use crate::primitive::{glyphs as emit_glyphs, outlined};
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use crate::shell::{WidgetIcon, push_widget_icon_command_with_motion, widget_icon_motion_action};
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 切换按钮前置图标默认光学尺寸。
pub const TOGGLE_BUTTON_ICON_SIZE: f32 = 16.0;
/// 切换按钮前置图标与标签之间的水平间距。
pub const TOGGLE_BUTTON_ICON_GAP: f32 = 8.0;

/// 切换按钮描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ToggleButtonDesc {
    pub rect: Rect,
    pub label: String,
    pub checked: bool,
    /// 可选前置统一图标（默认 [`WidgetIcon::None`]）。
    pub icon: WidgetIcon,
    pub radius: f32,
    pub disabled: bool,
    /// 图标交互微动效覆写模式（默认 [`IconMotionOverride::Default`]）。
    pub icon_motion: IconMotionOverride,
}

impl ToggleButtonDesc {
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>, checked: bool) -> Self {
        Self {
            rect,
            label: label.into(),
            checked,
            icon: WidgetIcon::None,
            // WinUI ToggleButton CornerRadius = ControlCornerRadius = 4。
            radius: 4.0,
            disabled: false,
            icon_motion: IconMotionOverride::Default,
        }
    }

    #[must_use]
    pub fn label(label: impl Into<String>) -> Self {
        Self::new(Rect::ZERO, label, false)
    }

    /// 附加前置统一图标（支持单色、双色预设与多色图标）。
    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    #[must_use]
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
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

/// 切换按钮状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToggleButtonState {
    pub checked: bool,
}

impl ToggleButtonState {
    #[must_use]
    pub fn new(checked: bool) -> Self {
        Self { checked }
    }

    pub fn toggle(&mut self) {
        self.checked = !self.checked;
    }
}

/// 输出切换按钮的图元与命中区域。
#[must_use]
pub fn emit_toggle_button(
    node: u64,
    desc: &ToggleButtonDesc,
    state: &ToggleButtonState,
    control: ControlState,
) -> WidgetOutput {
    emit_toggle_button_with_glyphs(node, desc, state, control, &[])
}

/// 输出带文本字形的切换按钮图元与命中区域。
#[must_use]
pub fn emit_toggle_button_with_glyphs(
    node: u64,
    desc: &ToggleButtonDesc,
    state: &ToggleButtonState,
    control: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let rect = desc.rect;
    let is_checked = state.checked || desc.checked;
    let z = 700u16;

    let disabled = control.disabled || desc.disabled;
    let (bg_token, border_token) = if disabled {
        if is_checked {
            // WinUI ToggleButtonBackgroundCheckedDisabled = AccentFillColorDisabled；
            // ToggleButtonBorderBrushCheckedDisabled = ControlFillColorTransparent。
            (Token::PRIMARY_SOFT, Token::NONE)
        } else {
            // ToggleButtonBackgroundDisabled = ControlFillColorDisabled；
            // ToggleButtonBorderBrushDisabled = ControlStrokeColorDefault。
            (Token::CONTROL_DISABLED_BG, Token::CONTROL_STROKE)
        }
    } else if is_checked {
        // Checked = AccentFillColorDefault，CheckedPointerOver = AccentFillColorSecondary，
        // CheckedPressed = AccentFillColorTertiary；按下态边框为透明。
        if control.phase == PointerPhase::Pressed {
            (Token::PRIMARY_PRESSED, Token::NONE)
        } else if control.phase == PointerPhase::Hovered {
            (Token::PRIMARY_HOVER, Token::PRIMARY)
        } else {
            (Token::PRIMARY, Token::PRIMARY)
        }
    } else if control.phase == PointerPhase::Pressed {
        // ToggleButtonBackgroundPressed = ControlFillColorTertiary；
        // ToggleButtonBorderBrushPressed = ControlStrokeColorDefault。
        (Token::CONTROL_PRESSED, Token::CONTROL_STROKE)
    } else if control.phase == PointerPhase::Hovered {
        // ToggleButtonBackgroundPointerOver = ControlFillColorSecondary。
        (Token::CONTROL_HOVER, Token::CONTROL_STROKE)
    } else {
        // ToggleButtonBackground = ControlFillColorDefault；
        // ToggleButtonBorderBrush = ControlElevationBorderBrush。
        (Token::CONTROL_FILL, Token::CONTROL_STROKE)
    };

    // 1. 表面与 1px 边框（WinUI ToggleButtonBorderThemeThickness = 1）合并为单个背景图元，
    // 复用 `uber.frag` 互斥分环公式消除半透明描边叠亮；无边框态由 `primitive::instance` 自动将有效线宽归零。
    out.primitives.push(outlined(
        rect,
        desc.radius,
        bg_token,
        border_token,
        1.0,
        0.0,
        z,
    ));

    let ink = if disabled {
        if is_checked {
            // ToggleButtonForegroundCheckedDisabled = TextOnAccentFillColorDisabled。
            Token::ON_DISABLED
        } else {
            // ToggleButtonForegroundDisabled = TextFillColorDisabled。
            Token::TEXT_DISABLED
        }
    } else if is_checked {
        // ToggleButtonForegroundChecked = TextOnAccentFillColorPrimary。
        Token::ON_PRIMARY
    } else if control.phase == PointerPhase::Pressed {
        // ToggleButtonForegroundPressed = TextFillColorSecondary。
        Token::TEXT_SECONDARY
    } else {
        // ToggleButtonForeground = TextFillColorPrimary。
        Token::TEXT_PRIMARY
    };

    let mut shifted_glyphs: Option<Vec<GlyphQuad>> = None;
    if desc.icon != WidgetIcon::None {
        let icon_size = TOGGLE_BUTTON_ICON_SIZE
            .min(rect.width().max(0.0))
            .min(rect.height().max(0.0));
        let icon_rect = if let Some(bounds) = ink_bounds(label_glyphs) {
            let group_w = icon_size + TOGGLE_BUTTON_ICON_GAP + bounds.width();
            let group_x = (rect.origin.x + (rect.width() - group_w) * 0.5).max(rect.origin.x + 8.0);
            let target_label_x = group_x + icon_size + TOGGLE_BUTTON_ICON_GAP;
            let dx = target_label_x - bounds.origin.x;
            if dx.abs() > 0.01 {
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
            Rect::new(
                group_x,
                rect.origin.y + (rect.height() - icon_size) * 0.5,
                icon_size,
                icon_size,
            )
        } else {
            rect
        };
        let motion = widget_icon_motion_action(
            &desc.icon,
            0,
            None,
            EnterDelayToken::Micro,
            disabled,
            is_checked,
            desc.icon_motion,
        );
        push_widget_icon_command_with_motion(
            &desc.icon,
            icon_rect,
            icon_size,
            ink,
            disabled,
            z + 2,
            motion,
            &mut out.icons,
        );
    }

    let final_glyphs = shifted_glyphs.as_deref().unwrap_or(label_glyphs);
    if !final_glyphs.is_empty() {
        emit_glyphs(
            final_glyphs,
            ink,
            z + 2,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    // 3. 焦点环
    if control.focus_visible && !disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(rect, desc.radius));
    }

    out.hit = (!disabled).then(|| {
        HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii: [desc.radius; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });

    let a11y_label = if desc.label.is_empty() {
        "Toggle".to_owned()
    } else {
        desc.label.clone()
    };
    let a11y = A11yNode::new(Role::Button, a11y_label, rect)
        .clickable()
        .disabled(disabled)
        .with_toggled(if is_checked {
            Toggled::True
        } else {
            Toggled::False
        });
    out.a11y = Some(a11y);
    out.focusable = !disabled;
    if !disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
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
    fn default_toggle_button_has_no_icon_and_keeps_baseline_primitives() {
        let desc = ToggleButtonDesc::new(Rect::new(0.0, 0.0, 96.0, 32.0), "Pin", false);
        assert_eq!(desc.icon, WidgetIcon::None);
        let out = emit_toggle_button(
            1,
            &desc,
            &ToggleButtonState::default(),
            ControlState::default(),
        );
        assert!(out.icons.is_empty());
        assert_eq!(out.primitives.len(), 1);
    }

    #[test]
    fn toggle_button_emits_icon_and_keeps_24_state_stable_shape() {
        let desc = ToggleButtonDesc::new(Rect::new(0.0, 0.0, 112.0, 32.0), "Pin", true)
            .with_icon(DuotonePreset::Pin);
        let state = ToggleButtonState::new(true);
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
                        let mut out = emit_toggle_button(1, &desc, &state, control);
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
            "ToggleButton 24-state primitive counts diverged: {counts:?}"
        );
        assert!(counts[0] > 1);

        let color_desc = ToggleButtonDesc::new(Rect::new(0.0, 0.0, 112.0, 32.0), "Settings", false)
            .with_icon(FluentColorIcon::Settings);
        let mut color_out = emit_toggle_button(
            2,
            &color_desc,
            &ToggleButtonState::default(),
            ControlState::default(),
        );
        assert_eq!(color_out.icons.len(), 1);
        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(&mut color_out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
        assert_eq!(color_out.primitives.len(), 2);
    }

    #[test]
    fn single_primitive_background_carries_fill_and_border_and_zeros_width_when_none() {
        let desc = ToggleButtonDesc::new(Rect::new(8.0, 12.0, 96.0, 32.0), "Pin", false);
        let out = emit_toggle_button(
            1,
            &desc,
            &ToggleButtonState::default(),
            ControlState::default(),
        );
        assert_eq!(out.primitives.len(), 1);
        let bg = &out.primitives[0];
        assert_eq!(bg.local_pos, [desc.rect.origin.x, desc.rect.origin.y]);
        assert_eq!(bg.size, [desc.rect.size.x, desc.rect.size.y]);
        assert_eq!(bg.radii(), [desc.radius; 4]);
        assert_eq!(bg.fill_token_or_uv, u32::from(Token::CONTROL_FILL.raw()));
        assert_eq!(
            bg.border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );
        assert_eq!(bg.border_width(), 1.0);

        let checked_pressed = emit_toggle_button(
            1,
            &ToggleButtonDesc::new(desc.rect, "Pin", true),
            &ToggleButtonState::new(true),
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
        );
        assert_eq!(checked_pressed.primitives.len(), 1);
        let cp_bg = &checked_pressed.primitives[0];
        assert_eq!(
            cp_bg.fill_token_or_uv,
            u32::from(Token::PRIMARY_PRESSED.raw())
        );
        assert_eq!(cp_bg.border_token_or_tex, u32::from(Token::NONE.raw()));
        assert_eq!(cp_bg.border_width(), 0.0);
    }

    #[test]
    fn toggle_button_exposes_button_role_and_toggled_state() {
        let rect = Rect::new(0.0, 0.0, 88.0, 32.0);
        let off = emit_toggle_button(
            1,
            &ToggleButtonDesc::new(rect, "Mute", false),
            &ToggleButtonState::default(),
            ControlState::default(),
        );
        let off_a11y = off.a11y.expect("toggle button a11y");
        assert_eq!(off_a11y.role, Role::Button);
        assert_eq!(off_a11y.toggled, Some(Toggled::False));
        assert!(!off_a11y.selected);

        let on = emit_toggle_button(
            1,
            &ToggleButtonDesc::new(rect, "Mute", true),
            &ToggleButtonState::default(),
            ControlState::default(),
        );
        let on_a11y = on.a11y.expect("toggle button a11y");
        assert_eq!(on_a11y.toggled, Some(Toggled::True));
    }
}
