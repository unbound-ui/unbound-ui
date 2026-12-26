
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::button::BUTTON_LAYER;
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use crate::shell::{WidgetIcon, push_widget_icon_command_with_motion, widget_icon_motion_action};
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const APP_BAR_ITEM_SIZE: f32 = 32.0;
pub const APP_BAR_ICON_SIZE: f32 = 16.0;
pub const APP_BAR_RADIUS: f32 = 4.0;
pub const APP_BAR_SEPARATOR_THICKNESS: f32 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct AppBarButtonDesc {
    pub rect: Rect,
    pub label: String,
    pub icon: WidgetIcon,
    pub radius: f32,
    pub disabled: bool,
    pub z: u16,
    pub icon_motion: IconMotionOverride,
}

impl AppBarButtonDesc {
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            icon: WidgetIcon::None,
            radius: APP_BAR_RADIUS,
            disabled: false,
            z: 730,
            icon_motion: IconMotionOverride::Default,
        }
    }

    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn with_icon_motion(mut self, icon_motion: IconMotionOverride) -> Self {
        self.icon_motion = icon_motion;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppBarToggleButtonDesc {
    pub rect: Rect,
    pub label: String,
    pub checked: bool,
    pub icon: WidgetIcon,
    pub radius: f32,
    pub disabled: bool,
    pub z: u16,
    pub icon_motion: IconMotionOverride,
}

impl AppBarToggleButtonDesc {
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>, checked: bool) -> Self {
        Self {
            rect,
            label: label.into(),
            checked,
            icon: WidgetIcon::None,
            radius: APP_BAR_RADIUS,
            disabled: false,
            z: 731,
            icon_motion: IconMotionOverride::Default,
        }
    }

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

    #[must_use]
    pub const fn with_icon_motion(mut self, icon_motion: IconMotionOverride) -> Self {
        self.icon_motion = icon_motion;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppBarSeparatorDesc {
    pub rect: Rect,
    pub z: u16,
}

impl AppBarSeparatorDesc {
    #[must_use]
    pub fn vertical(rect: Rect) -> Self {
        Self { rect, z: 729 }
    }

    #[must_use]
    pub fn line_rect(&self) -> Rect {
        let inset_y = if self.rect.height() > 16.0 { 8.0 } else { 0.0 };
        Rect::new(
            (self.rect.origin.x + (self.rect.width() - APP_BAR_SEPARATOR_THICKNESS) * 0.5).round(),
            self.rect.origin.y + inset_y,
            APP_BAR_SEPARATOR_THICKNESS,
            (self.rect.height() - inset_y * 2.0).max(1.0),
        )
    }
}

#[must_use]
pub fn emit_app_bar_button(
    node: u64,
    desc: &AppBarButtonDesc,
    control: ControlState,
    label_glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let disabled = control.disabled || desc.disabled;
    let fill = app_bar_fill(control.phase, disabled);
    let ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut primitives = Vec::with_capacity(2 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());
    let mut icons = Vec::new();
    primitives.push(outlined(rect, desc.radius, fill, Token::NONE, 0.0, 0.0, z));
    if desc.icon != WidgetIcon::None {
        let icon_size = APP_BAR_ICON_SIZE
            .min(rect.width().max(0.0))
            .min(rect.height().max(0.0));
        let icon_rect = if label_glyphs.is_empty() {
            rect
        } else {
            Rect::new(
                rect.origin.x + 8.0,
                rect.origin.y + (rect.height() - icon_size) * 0.5,
                icon_size,
                icon_size,
            )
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
            z + 1,
            motion,
            &mut icons,
        );
    }
    emit_glyphs(label_glyphs, ink, z + 1, &mut primitives, &mut payloads);
    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.radius));

    WidgetOutput {
        primitives,
        payloads,
        icons,
        hit: (!disabled).then(|| {
            HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
                .with_shape(Shape::Rounded {
                    radii: [desc.radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(Role::Button, desc.label.clone(), rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_app_bar_toggle_button(
    node: u64,
    desc: &AppBarToggleButtonDesc,
    control: ControlState,
    label_glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let disabled = control.disabled || desc.disabled;
    let checked = desc.checked || control.selected;
    let fill = if disabled {
        Token::NONE
    } else if checked {
        if control.phase == PointerPhase::Pressed {
            Token::PRIMARY_PRESSED
        } else if control.phase == PointerPhase::Hovered {
            Token::PRIMARY_HOVER
        } else {
            Token::PRIMARY_SOFT
        }
    } else {
        app_bar_fill(control.phase, disabled)
    };
    let ink = if disabled {
        Token::TEXT_DISABLED
    } else if checked {
        Token::PRIMARY
    } else {
        Token::TEXT_PRIMARY
    };
    let indicator = Rect::new(
        rect.origin.x + 6.0,
        rect.max().y - 2.0,
        (rect.width() - 12.0).max(0.0),
        2.0,
    );

    let mut primitives = Vec::with_capacity(3 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());
    let mut icons = Vec::new();
    primitives.push(outlined(rect, desc.radius, fill, Token::NONE, 0.0, 0.0, z));
    primitives.push(surface(
        indicator,
        1.0,
        if checked && !disabled {
            Token::PRIMARY
        } else {
            Token::NONE
        },
        z + 1,
    ));
    if desc.icon != WidgetIcon::None {
        let icon_size = APP_BAR_ICON_SIZE
            .min(rect.width().max(0.0))
            .min(rect.height().max(0.0));
        let icon_rect = if label_glyphs.is_empty() {
            rect
        } else {
            Rect::new(
                rect.origin.x + 8.0,
                rect.origin.y + (rect.height() - icon_size) * 0.5,
                icon_size,
                icon_size,
            )
        };
        let motion = widget_icon_motion_action(
            &desc.icon,
            0,
            None,
            EnterDelayToken::Micro,
            disabled,
            checked,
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
            &mut icons,
        );
    }
    emit_glyphs(label_glyphs, ink, z + 2, &mut primitives, &mut payloads);
    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.radius));

    let mut a11y = A11yNode::new(Role::CheckBox, desc.label.clone(), rect)
        .clickable()
        .disabled(disabled);
    a11y.selected = checked;

    WidgetOutput {
        primitives,
        payloads,
        icons,
        hit: (!disabled).then(|| {
            HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
                .with_shape(Shape::Rounded {
                    radii: [desc.radius; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_app_bar_separator(desc: &AppBarSeparatorDesc) -> WidgetOutput {
    WidgetOutput {
        primitives: vec![surface(desc.line_rect(), 0.0, Token::DIVIDER, desc.z)],
        ..Default::default()
    }
}

fn app_bar_fill(phase: PointerPhase, disabled: bool) -> Token {
    if disabled {
        Token::NONE
    } else {
        match phase {
            PointerPhase::Pressed => Token::SURFACE_SUNKEN,
            PointerPhase::Hovered => Token::CONTROL_HOVER,
            PointerPhase::Idle => Token::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rect {
        Rect::new(0.0, 0.0, APP_BAR_ITEM_SIZE, APP_BAR_ITEM_SIZE)
    }

    #[test]
    fn hovering_lights_up_the_button_background() {
        let desc = AppBarButtonDesc::new(rect(), "Bold");
        let idle = emit_app_bar_button(1, &desc, ControlState::default(), &mut []);
        let hovered = emit_app_bar_button(
            1,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut [],
        );
        assert_eq!(
            idle.primitives[0].fill_token_or_uv as u16,
            Token::NONE.raw()
        );
        assert_eq!(
            hovered.primitives[0].fill_token_or_uv as u16,
            Token::CONTROL_HOVER.raw()
        );
    }

    #[test]
    fn a_checked_toggle_draws_the_primary_indicator() {
        let desc = AppBarToggleButtonDesc::new(rect(), "Italic", true);
        let output = emit_app_bar_toggle_button(1, &desc, ControlState::default(), &mut []);
        assert_eq!(
            output.primitives[1].fill_token_or_uv as u16,
            Token::PRIMARY.raw()
        );
        assert!(output.a11y.expect("reachable").selected);
    }

    #[test]
    fn a_separator_is_one_pixel_wide() {
        let desc = AppBarSeparatorDesc::vertical(Rect::new(0.0, 0.0, 9.0, 32.0));
        let output = emit_app_bar_separator(&desc);
        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.primitives[0].size[0], 1.0);
        assert!(output.hit.is_none());
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let desc = AppBarToggleButtonDesc::new(rect(), "Bold", true);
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
                        counts.push(
                            emit_app_bar_toggle_button(1, &desc, state, &mut [])
                                .primitives
                                .len(),
                        );
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn app_bar_buttons_emit_duotone_icons_with_stable_shape_across_24_states() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_icons::{DuotonePreset, IconAtlas};

        let btn = AppBarButtonDesc::new(rect(), "Copy").with_icon(DuotonePreset::Copy);
        let toggle = AppBarToggleButtonDesc::new(rect(), "Pin", true).with_icon(DuotonePreset::Pin);

        let mut atlas = IconAtlas::new();
        let mut btn_counts = Vec::new();
        let mut toggle_counts = Vec::new();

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
                        let mut b_out = emit_app_bar_button(1, &btn, control, &mut []);
                        assert_eq!(b_out.icons.len(), 1);
                        assert_eq!(b_out.icons[0].options.disabled, disabled);
                        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(&mut b_out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
                        btn_counts.push(b_out.primitives.len());

                        let mut t_out = emit_app_bar_toggle_button(2, &toggle, control, &mut []);
                        assert_eq!(t_out.icons.len(), 1);
                        assert_eq!(t_out.icons[0].options.disabled, disabled);
                        IconEmitContext::new(&mut atlas, 1.0).resolve_widget_output(&mut t_out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
                        toggle_counts.push(t_out.primitives.len());
                    }
                }
            }
        }

        assert!(
            btn_counts.windows(2).all(|pair| pair[0] == pair[1]),
            "AppBarButton 24-state primitive counts diverged: {btn_counts:?}"
        );
        assert!(
            toggle_counts.windows(2).all(|pair| pair[0] == pair[1]),
            "AppBarToggleButton 24-state primitive counts diverged: {toggle_counts:?}"
        );
        assert!(
            btn_counts[0] > 2,
            "Duotone icon must resolve into glyph layers"
        );
        assert!(
            toggle_counts[0] > 3,
            "Duotone icon must resolve into glyph layers"
        );
    }
}
