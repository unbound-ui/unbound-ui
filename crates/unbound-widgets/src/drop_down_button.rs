
use accesskit::Role;
use unbound_a11y::{A11yAction, A11yNode};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_input::{CursorKind, HitRegion, KeyName, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::button::BUTTON_LAYER;
use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetReduceCtx, WidgetReduceOutcome};
use crate::primitive::{chevron_down_strokes, glyphs as emit_glyphs, outlined, surface};
use unbound_anim::{EnterDelayToken, IconMotionOverride};
use crate::shell::{WidgetIcon, push_widget_icon_command_with_motion, widget_icon_motion_action};
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const DROP_DOWN_BUTTON_RADIUS: f32 = 4.0;
pub const DROP_DOWN_BUTTON_HEIGHT: f32 = 32.0;
pub const DROP_DOWN_BUTTON_CHEVRON_INSET: f32 = 18.0;
pub const DROP_DOWN_BUTTON_ICON_SIZE: f32 = 16.0;
pub const DROP_DOWN_BUTTON_ICON_GAP: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropDownButtonKey {
    Enter,
    Space,
    ArrowDown,
    Escape,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropDownButtonDesc {
    pub rect: Rect,
    pub label: String,
    pub icon: WidgetIcon,
    pub radius: f32,
    pub disabled: bool,
    pub z: u16,
}

impl DropDownButtonDesc {
    #[must_use]
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        Self {
            rect,
            label: label.into(),
            icon: WidgetIcon::None,
            radius: DROP_DOWN_BUTTON_RADIUS,
            disabled: false,
            z: 707,
        }
    }

    #[must_use]
    pub fn label(label: impl Into<String>) -> Self {
        Self::new(Rect::new(0.0, 0.0, 120.0, DROP_DOWN_BUTTON_HEIGHT), label)
    }

    #[must_use]
    pub fn with_icon(mut self, icon: impl Into<WidgetIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DropDownButtonState {
    pub open: bool,
}

impl DropDownButtonState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn handle_key(&mut self, key: DropDownButtonKey) -> bool {
        match key {
            DropDownButtonKey::Enter | DropDownButtonKey::Space => {
                self.toggle();
                true
            }
            DropDownButtonKey::ArrowDown => {
                if !self.open {
                    self.open = true;
                    true
                } else {
                    false
                }
            }
            DropDownButtonKey::Escape => {
                if self.open {
                    self.open = false;
                    true
                } else {
                    false
                }
            }
        }
    }
}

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

#[must_use]
pub fn emit_drop_down_button(
    node: u64,
    desc: &DropDownButtonDesc,
    state: &DropDownButtonState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let radii = [desc.radius; 4];
    let disabled = control.disabled || desc.disabled;
    let open = state.open || control.selected;

    let fill = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if control.phase == PointerPhase::Pressed || open {
        Token::CONTROL_PRESSED
    } else if control.phase == PointerPhase::Hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let chevron_ink = if disabled {
        Token::TEXT_DISABLED
    } else if open {
        Token::PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(6 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len() + 2);
    let mut icons = Vec::new();

    primitives.push(outlined(rect, desc.radius, fill, border, 1.0, 0.0, z));
    let suppress_bottom_elevation = disabled || control.phase == PointerPhase::Pressed;
    if !suppress_bottom_elevation {
        let bottom_line = Rect::new(
            rect.origin.x + desc.radius,
            rect.max().y - 1.0,
            (rect.width() - desc.radius * 2.0).max(0.0),
            1.0,
        );
        let mut bottom_prim = surface(
            bottom_line,
            0.0,
            Token::CONTROL_STROKE_SECONDARY,
            z + 1,
        );
        bottom_prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 1, 0.67);
        primitives.push(bottom_prim);
    } else {
        primitives.push(surface(Rect::ZERO, 0.0, Token::NONE, z + 1));
    }

    let center = Vec2::new(
        rect.max().x - DROP_DOWN_BUTTON_CHEVRON_INSET,
        rect.center().y,
    );
    chevron_down_strokes(
        center,
        4.0,
        2.0,
        1.2,
        chevron_ink,
        z + 2,
        &mut primitives,
        &mut payloads,
    );

    if desc.icon != WidgetIcon::None {
        let content_right =
            (rect.max().x - DROP_DOWN_BUTTON_CHEVRON_INSET - 8.0).max(rect.origin.x);
        let content_w = (content_right - rect.origin.x).max(0.0);
        let icon_size = DROP_DOWN_BUTTON_ICON_SIZE
            .min(content_w)
            .min(rect.height().max(0.0));
        let icon_rect = if glyphs.is_empty() {
            Rect::new(rect.origin.x, rect.origin.y, content_w, rect.height())
        } else {
            let r = Rect::new(
                rect.origin.x + 12.0,
                rect.origin.y + (rect.height() - icon_size) * 0.5,
                icon_size,
                icon_size,
            );
            let min_text_x = r.max().x + DROP_DOWN_BUTTON_ICON_GAP;
            if let Some(first_x) = glyphs.iter().map(|q| q.rect.origin.x).reduce(f32::min) {
                if first_x < min_text_x {
                    let dx = min_text_x - first_x;
                    for quad in glyphs.iter_mut() {
                        quad.rect.origin.x += dx;
                    }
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
            state.open || control.selected,
            IconMotionOverride::Default,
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

    emit_glyphs(glyphs, ink, z + 2, &mut primitives, &mut payloads);
    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.radius));

    let hit = (!disabled).then(|| {
        HitRegion::new(node, BUTTON_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded { radii, corner_n: 2.0 })
            .with_cursor(CursorKind::Pointer)
    });

    let a11y_label = if desc.label.is_empty() {
        "Menu".to_owned()
    } else {
        desc.label.clone()
    };
    let mut a11y = A11yNode::new(Role::Button, a11y_label, rect)
        .clickable()
        .disabled(disabled)
        .expanded(open);
    a11y.actions.insert(A11yAction::Expand);
    a11y.actions.insert(A11yAction::Collapse);

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        if state.open {
            out.begin_focus_scope(
                unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(
                    node ^ 0x4444_424D_4F44,
                ))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::MODAL),
            );
        }
        out.begin_focus_scope(
            unbound_input::FocusScope::new(unbound_input::ScopeId::from_raw(
                node ^ 0x4444_4244_5250,
            ))
            .with_shortcut_context(unbound_input::commands::builtin_contexts::DROPDOWN),
        );
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
        out.end_focus_scope();
        if state.open {
            out.end_focus_scope();
        }
    }
    out
}

impl UiWidget for DropDownButtonDesc {
    type State = DropDownButtonState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::OverlayHost;

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let measured = text_ctx.measure_line(&self.label, 14.0, 500);
        let icon_extra = if self.icon != WidgetIcon::None {
            DROP_DOWN_BUTTON_ICON_SIZE + DROP_DOWN_BUTTON_ICON_GAP
        } else {
            0.0
        };
        let w = (measured.x + 39.0 + icon_extra)
            .max(self.rect.width())
            .max(80.0);
        let h = DROP_DOWN_BUTTON_HEIGHT.max(self.rect.height());
        Vec2::new(w, h)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            match event {
                WidgetInputEvent::PointerDown { .. } => {
                    state.toggle();
                    true
                }
                WidgetInputEvent::Command { id, .. } => {
                    use unbound_input::commands::builtin_commands as bc;
                    let key = match id.as_str() {
                        bc::NAV_CONFIRM => Some(DropDownButtonKey::Enter),
                        bc::DROPDOWN_OPEN | bc::NAV_DOWN => Some(DropDownButtonKey::ArrowDown),
                        bc::DROPDOWN_CLOSE | bc::NAV_CANCEL => Some(DropDownButtonKey::Escape),
                        _ => None,
                    };
                    key.is_some_and(|k| state.handle_key(k))
                }
                WidgetInputEvent::KeyDown(chord) => {
                    matches!(chord.key, KeyName::Named("Space") | KeyName::Char(' '))
                        && state.handle_key(DropDownButtonKey::Space)
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let has_icon = desc.icon != WidgetIcon::None;
        let icon_offset = if has_icon {
            DROP_DOWN_BUTTON_ICON_SIZE + DROP_DOWN_BUTTON_ICON_GAP
        } else {
            0.0
        };
        let content_r = Rect::new(
            rect.origin.x + 12.0 + icon_offset,
            rect.origin.y,
            (rect.width() - 40.0 - icon_offset).max(0.0),
            rect.height(),
        );
        let mut glyphs = text_ctx.shape_line(
            &desc.label,
            content_r,
            14.0,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        let clip_x = if has_icon {
            rect.max().x - DROP_DOWN_BUTTON_CHEVRON_INSET - 8.0
        } else {
            rect.origin.x + 84.0
        };
        glyphs.retain(|quad| quad.rect.origin.x < clip_x);
        emit_drop_down_button(node, &desc, state, control, &mut glyphs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> DropDownButtonDesc {
        DropDownButtonDesc::new(
            Rect::new(0.0, 0.0, 150.0, DROP_DOWN_BUTTON_HEIGHT),
            "Options",
        )
    }

    #[test]
    fn opening_the_menu_changes_the_background_slot() {
        let closed = emit_drop_down_button(
            1,
            &desc(),
            &DropDownButtonState::new(),
            ControlState::default(),
            &mut [],
        );
        let open = emit_drop_down_button(
            1,
            &desc(),
            &DropDownButtonState { open: true },
            ControlState::default(),
            &mut [],
        );
        assert_ne!(closed.primitives[0], open.primitives[0]);
        assert_eq!(
            open.primitives[0].fill_token_or_uv as u16,
            Token::CONTROL_PRESSED.raw()
        );
        let node = open.a11y.expect("reachable");
        assert_eq!(node.role, Role::Button);
        assert_eq!(node.expanded, Some(true));
        assert!(!node.selected);
        assert!(node.actions.contains(A11yAction::Expand));
        assert!(node.actions.contains(A11yAction::Collapse));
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
    fn the_primitive_count_is_constant_across_states() {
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
                            emit_drop_down_button(
                                1,
                                &desc(),
                                &DropDownButtonState::new(),
                                state,
                                &mut [],
                            )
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
    fn toggling_and_key_handling_drive_open_state() {
        let mut state = DropDownButtonState::new();
        assert!(!state.open);
        state.toggle();
        assert!(state.open);
        state.close();
        assert!(!state.open);
        state.open();
        assert!(state.open);

        assert!(state.handle_key(DropDownButtonKey::Escape));
        assert!(!state.open);
        assert!(state.handle_key(DropDownButtonKey::ArrowDown));
        assert!(state.open);
        assert!(state.handle_key(DropDownButtonKey::Space));
        assert!(!state.open);
        assert!(state.handle_key(DropDownButtonKey::Enter));
        assert!(state.open);
    }

    #[test]
    fn drop_down_button_emits_icon_and_keeps_24_state_stable_shape() {
        use crate::icon_renderer::IconEmitContext;
        use unbound_icons::{DuotonePreset, IconAtlas};

        let d = desc().with_icon(DuotonePreset::Sort);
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
                        let mut out = emit_drop_down_button(
                            1,
                            &d,
                            &DropDownButtonState::new(),
                            control,
                            &mut [],
                        );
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
            "DropDownButton 24-state primitive counts diverged: {counts:?}"
        );
        assert!(counts[0] >= 5);
    }

    #[test]
    fn single_primitive_background_carries_fill_and_border_without_inset() {
        let d = desc();
        let out = emit_drop_down_button(
            1,
            &d,
            &DropDownButtonState::new(),
            ControlState::default(),
            &mut [],
        );
        assert_eq!(out.primitives.len(), 4);
        let bg = &out.primitives[0];
        assert_eq!(bg.local_pos, [d.rect.origin.x, d.rect.origin.y]);
        assert_eq!(bg.size, [d.rect.size.x, d.rect.size.y]);
        assert_eq!(bg.radii(), [d.radius; 4]);
        assert_eq!(bg.fill_token_or_uv, u32::from(Token::CONTROL_FILL.raw()));
        assert_eq!(
            bg.border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );
        assert_eq!(bg.border_width(), 1.0);
    }
}
