use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_icons::FluentIcon;
use unbound_input::{CursorKind, HitRegion, Shape, ShortcutDisplaySpec};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::button::{BUTTON_RADIUS, ButtonVariant};
use crate::primitive::instance;
use crate::shell::{
    WidgetIcon, push_widget_icon_command_with_motion_and_opacity, widget_icon_motion_action,
};
use crate::{ControlState, FocusVisualSpec, PointerPhase, WidgetOutput};

pub const TAB_STRIP_ACTION_RADIUS: f32 = BUTTON_RADIUS;

pub const TAB_STRIP_ACTION_DIVIDER_GAP: f32 = 2.0;

pub const TAB_STRIP_ACTION_DIVIDER_W: f32 = 1.0;

pub const TAB_STRIP_ACTION_DIVIDER_H: f32 = 16.0;

pub const TAB_STRIP_ACTION_BUTTON_WIDTH: f32 = 28.0;

pub const TAB_STRIP_ACTION_BUTTON_HEIGHT: f32 = 28.0;

pub const TAB_STRIP_ACTION_GAP: f32 = 2.0;

#[derive(Clone, Debug, PartialEq)]
pub enum TabStripAction {
    NewTab {
        tooltip_shortcut: Option<ShortcutDisplaySpec>,
    },
    TabListDropdown {
        accessible_name: String,
    },
    Separator,
    IconButton {
        id: u64,
        icon: WidgetIcon,
        accessible_name: String,
        toggled: bool,
        disabled: bool,
        tooltip_shortcut: Option<ShortcutDisplaySpec>,
    },
}

impl TabStripAction {
    #[must_use]
    pub const fn new_tab() -> Self {
        Self::NewTab {
            tooltip_shortcut: None,
        }
    }

    #[must_use]
    pub const fn new_tab_with_shortcut(shortcut: ShortcutDisplaySpec) -> Self {
        Self::NewTab {
            tooltip_shortcut: Some(shortcut),
        }
    }

    #[must_use]
    pub fn tab_list_dropdown(accessible_name: impl Into<String>) -> Self {
        Self::TabListDropdown {
            accessible_name: accessible_name.into(),
        }
    }

    #[must_use]
    pub const fn separator() -> Self {
        Self::Separator
    }

    #[must_use]
    pub fn icon_button(
        id: u64,
        icon: impl Into<WidgetIcon>,
        accessible_name: impl Into<String>,
    ) -> Self {
        Self::IconButton {
            id,
            icon: icon.into(),
            accessible_name: accessible_name.into(),
            toggled: false,
            disabled: false,
            tooltip_shortcut: None,
        }
    }

    #[must_use]
    pub fn fluent_icon_button(
        id: u64,
        icon: FluentIcon,
        accessible_name: impl Into<String>,
    ) -> Self {
        Self::icon_button(id, WidgetIcon::fluent(icon), accessible_name)
    }

    #[must_use]
    pub fn with_toggled(mut self, toggled: bool) -> Self {
        if let Self::IconButton { toggled: slot, .. } = &mut self {
            *slot = toggled;
        }
        self
    }

    #[must_use]
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        if let Self::IconButton { disabled: slot, .. } = &mut self {
            *slot = disabled;
        }
        self
    }

    #[must_use]
    pub fn with_tooltip_shortcut(mut self, shortcut: ShortcutDisplaySpec) -> Self {
        match &mut self {
            Self::NewTab { tooltip_shortcut }
            | Self::IconButton {
                tooltip_shortcut, ..
            } => {
                *tooltip_shortcut = Some(shortcut);
            }
            Self::TabListDropdown { .. } | Self::Separator => {}
        }
        self
    }
}

#[derive(Clone, Debug)]
pub struct TabStripActionButtonSpec<'a> {
    pub node: u64,
    pub rect: Rect,
    pub icon: &'a WidgetIcon,
    pub icon_size: f32,
    pub accessible_name: &'a str,
    pub control: ControlState,
    pub toggled: bool,
    pub z: u16,
    pub hit_layer: unbound_input::HitLayer,
    pub opacity: f32,
    pub motion_slot: u16,
    pub trigger_node: Option<u64>,
    pub icon_color: Option<Token>,
}

#[must_use]
pub fn emit_tab_strip_action_button(spec: &TabStripActionButtonSpec<'_>) -> WidgetOutput {
    let disabled = spec.control.disabled;
    let active_toggle = !disabled && (spec.toggled || spec.control.selected);
    let btn_tokens = ButtonVariant::Icon.tokens();
    let opacity = spec.opacity.clamp(0.0, 1.0);

    let fill = if disabled {
        btn_tokens.fill_disabled
    } else if spec.control.phase == PointerPhase::Pressed {
        btn_tokens.fill_pressed
    } else if spec.control.phase == PointerPhase::Hovered || active_toggle {
        btn_tokens.fill_hover
    } else {
        btn_tokens.fill
    };

    let fg = if disabled {
        Token::TEXT_DISABLED
    } else if active_toggle {
        Token::PRIMARY
    } else {
        spec.icon_color.unwrap_or(btn_tokens.label)
    };

    let mut bg = instance(
        spec.rect,
        [TAB_STRIP_ACTION_RADIUS; 4],
        fill,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        spec.z,
    );
    bg.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(spec.z, opacity);

    let mut icons = Vec::with_capacity(1);
    let motion = widget_icon_motion_action(
        spec.icon,
        spec.motion_slot,
        spec.trigger_node,
        EnterDelayToken::Micro,
        disabled,
        active_toggle,
        IconMotionOverride::Default,
    );
    push_widget_icon_command_with_motion_and_opacity(
        spec.icon,
        spec.rect,
        spec.icon_size,
        fg,
        opacity,
        disabled,
        spec.z.saturating_add(1),
        motion,
        &mut icons,
    );

    let focus_visual = (spec.control.focus_visible && !disabled)
        .then(|| FocusVisualSpec::standard(spec.rect, 3.0));

    let hit = (!disabled).then(|| {
        HitRegion::new(spec.node, spec.hit_layer, u32::from(spec.z), spec.rect)
            .with_shape(Shape::Rounded {
                radii: [TAB_STRIP_ACTION_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });

    WidgetOutput {
        primitives: vec![bg],
        icons,
        hit,
        a11y: Some(
            A11yNode::new(Role::Button, spec.accessible_name, spec.rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[must_use]
pub fn emit_tab_strip_divider(rect: Rect, z: u16, opacity: f32) -> GpuPrimitiveInstance {
    let mut div = instance(
        rect,
        [0.0; 4],
        Token::DIVIDER,
        Token::NONE,
        0.0,
        0.0,
        PrimType::Line,
        SubElement::Background,
        z,
    );
    div.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity.clamp(0.0, 1.0));
    div
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::switch::CONTROL_LAYER;

    #[test]
    fn action_button_keeps_24_state_stable_shape_and_full_4px_radii() {
        let icon = WidgetIcon::fluent(FluentIcon::Plus);
        let rect = Rect::new(10.0, 8.0, 28.0, 28.0);
        let mut counts = Vec::with_capacity(24);
        for toggled in [false, true] {
            for phase in [
                PointerPhase::Idle,
                PointerPhase::Hovered,
                PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected: false,
                        };
                        let out = emit_tab_strip_action_button(&TabStripActionButtonSpec {
                            node: 101,
                            rect,
                            icon: &icon,
                            icon_size: 12.0,
                            accessible_name: "New tab",
                            control,
                            toggled,
                            z: 620,
                            hit_layer: CONTROL_LAYER,
                            opacity: 1.0,
                            motion_slot: 0,
                            trigger_node: Some(101),
                            icon_color: None,
                        });
                        counts.push(out.primitives.len());
                        assert_eq!(out.primitives.len(), 1);
                        assert_eq!(out.primitives[0].radii(), [TAB_STRIP_ACTION_RADIUS; 4]);
                        assert_eq!(out.icons.len(), 1);
                        assert!(out.icons[0].motion_slot.is_some());
                        if disabled {
                            assert!(out.hit.is_none());
                            assert!(!out.focusable);
                        } else {
                            let hit = out.hit.as_ref().expect("enabled button hit");
                            assert_eq!(
                                hit.shape,
                                Shape::Rounded {
                                    radii: [TAB_STRIP_ACTION_RADIUS; 4],
                                    corner_n: 2.0,
                                }
                            );
                        }
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn action_button_reuses_button_variant_icon_state_tokens() {
        let icon = WidgetIcon::fluent(FluentIcon::ChevronDown);
        let rect = Rect::new(0.0, 0.0, 24.0, 28.0);
        let btn_tokens = ButtonVariant::Icon.tokens();
        let emit = |phase: PointerPhase, disabled: bool, toggled: bool| {
            emit_tab_strip_action_button(&TabStripActionButtonSpec {
                node: 202,
                rect,
                icon: &icon,
                icon_size: 12.0,
                accessible_name: "Tab actions",
                control: ControlState {
                    phase,
                    disabled,
                    ..ControlState::default()
                },
                toggled,
                z: 620,
                hit_layer: CONTROL_LAYER,
                opacity: 1.0,
                motion_slot: 1,
                trigger_node: Some(202),
                icon_color: None,
            })
        };

        let idle = emit(PointerPhase::Idle, false, false);
        let hovered = emit(PointerPhase::Hovered, false, false);
        let pressed = emit(PointerPhase::Pressed, false, false);
        let toggled = emit(PointerPhase::Idle, false, true);
        let disabled = emit(PointerPhase::Hovered, true, true);

        assert_eq!(
            idle.primitives[0].fill_token_or_uv,
            u32::from(btn_tokens.fill.raw())
        );
        assert_eq!(
            hovered.primitives[0].fill_token_or_uv,
            u32::from(btn_tokens.fill_hover.raw())
        );
        assert_eq!(
            pressed.primitives[0].fill_token_or_uv,
            u32::from(btn_tokens.fill_pressed.raw())
        );
        assert_eq!(
            toggled.primitives[0].fill_token_or_uv,
            u32::from(btn_tokens.fill_hover.raw())
        );
        assert_eq!(toggled.icons[0].options.color, Token::PRIMARY);
        assert_eq!(
            disabled.primitives[0].fill_token_or_uv,
            u32::from(btn_tokens.fill_disabled.raw())
        );
        assert_eq!(disabled.icons[0].options.color, Token::TEXT_DISABLED);
    }
}
