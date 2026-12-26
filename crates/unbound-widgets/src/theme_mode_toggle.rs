
use accesskit::{Role, Toggled};
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitRegion, KeyName, Shape};
use unbound_math::{Rect, Vec2};
use unbound_theme::{ThemeKind, ThemePreference, Token};

use crate::ergonomics::{AlignX, AlignY, TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use unbound_anim::IconMotionOverride;
use crate::shell::icon_motion_state_morph;
use crate::{ControlState, IconDrawCommand, PointerPhase, WidgetOutput};

pub const THEME_MODE_TOGGLE_DEFAULT_SIZE: f32 = 32.0;

pub const THEME_MODE_TOGGLE_RADIUS: f32 = 4.0;

pub const THEME_MODE_TOGGLE_LABEL_FONT_SIZE: f32 = 12.0;

pub const THEME_MODE_TOGGLE_PILL_PADDING_X: f32 = 10.0;

pub const THEME_MODE_TOGGLE_ICON_GAP: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeModeToggleDesc {
    pub preference: ThemePreference,
    pub resolved_kind: ThemeKind,
    pub state: ControlState,
    pub size: f32,
    pub show_label: bool,
    pub include_high_contrast: bool,
    pub z: u16,
}

impl Default for ThemeModeToggleDesc {
    fn default() -> Self {
        Self {
            preference: ThemePreference::System,
            resolved_kind: ThemeKind::Dark,
            state: ControlState::default(),
            size: THEME_MODE_TOGGLE_DEFAULT_SIZE,
            show_label: false,
            include_high_contrast: false,
            z: 700,
        }
    }
}

impl ThemeModeToggleDesc {
    #[must_use]
    pub const fn new(preference: ThemePreference, resolved_kind: ThemeKind) -> Self {
        Self {
            preference,
            resolved_kind,
            state: ControlState {
                phase: PointerPhase::Idle,
                focused: false,
                focus_visible: false,
                disabled: false,
                selected: false,
            },
            size: THEME_MODE_TOGGLE_DEFAULT_SIZE,
            show_label: false,
            include_high_contrast: false,
            z: 700,
        }
    }

    #[must_use]
    pub const fn with_state(mut self, state: ControlState) -> Self {
        self.state = state;
        self
    }

    #[must_use]
    pub fn with_size(mut self, size: f32) -> Self {
        self.size = if size.is_finite() && size > 0.0 {
            size
        } else {
            THEME_MODE_TOGGLE_DEFAULT_SIZE
        };
        self
    }

    #[must_use]
    pub const fn with_show_label(mut self, show_label: bool) -> Self {
        self.show_label = show_label;
        self
    }

    #[must_use]
    pub const fn with_include_high_contrast(mut self, include_high_contrast: bool) -> Self {
        self.include_high_contrast = include_high_contrast;
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn effective_size(&self) -> f32 {
        if self.size.is_finite() && self.size > 0.0 {
            self.size
        } else {
            THEME_MODE_TOGGLE_DEFAULT_SIZE
        }
    }

    #[must_use]
    pub const fn icon(&self) -> FluentIcon {
        match self.preference {
            ThemePreference::Light => FluentIcon::Sun,
            ThemePreference::Dark => FluentIcon::Moon,
            ThemePreference::System => FluentIcon::Desktop,
            ThemePreference::HighContrast => FluentIcon::Eye,
        }
    }

    #[must_use]
    pub const fn next_preference(&self) -> ThemePreference {
        if self.include_high_contrast {
            self.preference.cycle_four_state()
        } else {
            self.preference.cycle_three_state()
        }
    }

    fn cycle_preference(&self, state: &mut ThemePreference) {
        *state = if self.include_high_contrast {
            state.cycle_four_state()
        } else {
            state.cycle_three_state()
        };
    }

    #[must_use]
    pub const fn short_label(&self) -> &'static str {
        match self.preference {
            ThemePreference::Light => "Light",
            ThemePreference::Dark => "Dark",
            ThemePreference::System => "System",
            ThemePreference::HighContrast => "Contrast",
        }
    }

    #[must_use]
    pub const fn tooltip_text(&self) -> &'static str {
        match self.preference {
            ThemePreference::Light => "Theme: Light",
            ThemePreference::Dark => "Theme: Dark",
            ThemePreference::System => match self.resolved_kind {
                ThemeKind::Dark => "Theme: Follow system (Dark)",
                ThemeKind::Light => "Theme: Follow system (Light)",
                ThemeKind::HighContrast => "Theme: Follow system (High contrast)",
            },
            ThemePreference::HighContrast => "Theme: High contrast",
        }
    }
}

#[must_use]
pub fn emit_theme_mode_toggle(
    node: u64,
    desc: &ThemeModeToggleDesc,
    rect: Rect,
    text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    let state = desc.state;
    let z = desc.z;
    let radius = if desc.show_label {
        (rect.height() * 0.5).max(THEME_MODE_TOGGLE_RADIUS)
    } else {
        THEME_MODE_TOGGLE_RADIUS
    };

    let (fill, border, border_width, icon_ink) = if state.disabled {
        (
            Token::CONTROL_DISABLED_BG,
            Token::CONTROL_DISABLED_BORDER,
            if desc.show_label { 1.0 } else { 0.0 },
            Token::TEXT_DISABLED,
        )
    } else {
        match state.phase {
            PointerPhase::Pressed => (
                Token::PRESSED,
                Token::CONTROL_STROKE,
                1.0,
                Token::TEXT_PRIMARY,
            ),
            PointerPhase::Hovered => (
                Token::CONTROL_HOVER,
                Token::CONTROL_STROKE,
                1.0,
                Token::TEXT_PRIMARY,
            ),
            PointerPhase::Idle => {
                if desc.show_label {
                    (
                        Token::CONTROL_FILL,
                        Token::CONTROL_STROKE,
                        1.0,
                        Token::TEXT_PRIMARY,
                    )
                } else {
                    (Token::NONE, Token::NONE, 0.0, Token::TEXT_PRIMARY)
                }
            }
        }
    };

    let mut primitives = Vec::with_capacity(8);
    let mut payloads = Vec::with_capacity(8);
    let mut icons = Vec::with_capacity(1);

    primitives.push(outlined(rect, radius, fill, border, border_width, 0.0, z));

    let icon_size = (rect.height() * 0.5).clamp(14.0, 20.0);
    let icon_rect = if desc.show_label {
        Rect::new(
            rect.origin.x + THEME_MODE_TOGGLE_PILL_PADDING_X,
            rect.origin.y + (rect.height() - icon_size) * 0.5,
            icon_size,
            icon_size,
        )
    } else {
        Rect::new(
            rect.origin.x + (rect.width() - icon_size) * 0.5,
            rect.origin.y + (rect.height() - icon_size) * 0.5,
            icon_size,
            icon_size,
        )
    };
    let mode_target = match desc.preference {
        ThemePreference::Light => 0.0,
        ThemePreference::Dark => 0.33,
        ThemePreference::System => 0.66,
        ThemePreference::HighContrast => 1.0,
    };
    icons.push(
        IconDrawCommand::centered(
            IconSource::fluent(desc.icon()),
            icon_rect,
            icon_size,
            IconRenderOptions::new(icon_ink)
                .with_disabled(state.disabled)
                .with_z(z + 1),
        )
        .with_motion_slot(icon_motion_state_morph(
            0,
            None,
            mode_target,
            state.disabled,
            IconMotionOverride::Default,
        )),
    );

    let dot_size = (icon_size * 0.28).clamp(3.0, 5.0);
    let dot_rect = Rect::new(
        (icon_rect.max().x - dot_size * 0.5).min(rect.max().x - dot_size - 2.0),
        (icon_rect.max().y - dot_size * 0.5).min(rect.max().y - dot_size - 2.0),
        dot_size,
        dot_size,
    );
    let dot_token = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::PRIMARY
    };
    let mut dot = surface(dot_rect, dot_size * 0.5, dot_token, z + 2);
    let dot_opacity = if desc.preference.is_follow_system() {
        1.0
    } else {
        0.0
    };
    dot.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 2, dot_opacity);
    primitives.push(dot);

    if let Some(ctx) = text_ctx.filter(|_| desc.show_label) {
        let label_x = icon_rect.max().x + THEME_MODE_TOGGLE_ICON_GAP;
        let label_w = (rect.max().x - THEME_MODE_TOGGLE_PILL_PADDING_X - label_x).max(0.0);
        if label_w > 0.0 {
            let label_rect = Rect::new(label_x, rect.origin.y, label_w, rect.height());
            let quads = ctx.shape_line_ellipsized(
                desc.short_label(),
                label_rect,
                THEME_MODE_TOGGLE_LABEL_FONT_SIZE,
                400,
                AlignX::Left,
                AlignY::Middle,
            );
            if !quads.is_empty() {
                emit_glyphs(&quads, icon_ink, z + 1, &mut primitives, &mut payloads);
            }
        }
    }

    let focus_visual = (state.focus_visible && !state.disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, radius));

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded { radii: [radius; 4], corner_n: 2.0 })
            .with_cursor(CursorKind::Pointer)
    });

    let toggled = match desc.preference {
        ThemePreference::Dark => Toggled::True,
        ThemePreference::Light => Toggled::False,
        ThemePreference::System | ThemePreference::HighContrast => Toggled::Mixed,
    };
    let mut a11y = A11yNode::new(Role::Button, desc.tooltip_text(), rect)
        .clickable()
        .disabled(state.disabled)
        .with_toggled(toggled)
        .with_value(desc.short_label());
    a11y.focusable = !state.disabled;
    if !state.disabled {
        a11y.actions = A11yActions::from_iter([A11yAction::Click, A11yAction::Focus]);
    }

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..WidgetOutput::default()
    };
    if !state.disabled {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_activation(unbound_input::ActivationPolicy::Button)
                .with_shortcut_context(unbound_input::commands::builtin_contexts::LIST),
        );
    }
    out
}

impl UiWidget for ThemeModeToggleDesc {
    type State = ThemePreference;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::Button };

    fn initial_state(&self) -> Self::State {
        self.preference
    }

    fn sync_state(&self, state: &mut Self::State) {
        *state = self.preference;
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let h = self.effective_size();
        if !self.show_label {
            return Vec2::new(h, h);
        }
        let icon_size = (h * 0.5).clamp(14.0, 20.0);
        let label_w = text_ctx
            .measure_line(self.short_label(), THEME_MODE_TOGGLE_LABEL_FONT_SIZE, 400)
            .x
            .ceil();
        let w = THEME_MODE_TOGGLE_PILL_PADDING_X * 2.0
            + icon_size
            + THEME_MODE_TOGGLE_ICON_GAP
            + label_w;
        Vec2::new(w.max(h), h)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.state.disabled {
            return WidgetReduceOutcome::ignored();
        }
        match event {
            WidgetInputEvent::PointerDown { .. } => {
                self.cycle_preference(state);
                WidgetReduceOutcome::with_intent(WidgetIntent::Activate { sub_key: None })
            }
            WidgetInputEvent::Command { id, .. }
                if !ctx.is_key_repeat
                    && id.as_str() == unbound_input::commands::builtin_commands::NAV_CONFIRM =>
            {
                self.cycle_preference(state);
                WidgetReduceOutcome::with_intent(WidgetIntent::Activate { sub_key: None })
            }
            WidgetInputEvent::KeyDown(chord) => {
                if ctx.is_key_repeat || chord.ctrl || chord.alt || chord.meta {
                    return WidgetReduceOutcome::ignored();
                }
                match chord.key {
                    KeyName::Named("Space") | KeyName::Char(' ') => {
                        self.cycle_preference(state);
                        WidgetReduceOutcome::with_intent(WidgetIntent::Activate { sub_key: None })
                    }
                    _ => WidgetReduceOutcome::ignored(),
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
        let mut placed = *self;
        placed.preference = *state;
        placed.state = control;
        emit_theme_mode_toggle(node, &placed, rect, Some(text_ctx))
    }
}

#[cfg(test)]
mod tests {
    use unbound_icons::FluentIcon;
    use unbound_math::Rect;
    use unbound_theme::{ThemeKind, ThemePreference, Token};

    use crate::theme_mode_toggle::{
        THEME_MODE_TOGGLE_DEFAULT_SIZE, ThemeModeToggleDesc, emit_theme_mode_toggle,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn maps_icons_and_tooltips_for_all_preferences() {
        let light = ThemeModeToggleDesc::new(ThemePreference::Light, ThemeKind::Light);
        assert_eq!(light.icon(), FluentIcon::Sun);
        assert_eq!(light.tooltip_text(), "Theme: Light");

        let dark = ThemeModeToggleDesc::new(ThemePreference::Dark, ThemeKind::Dark);
        assert_eq!(dark.icon(), FluentIcon::Moon);
        assert_eq!(dark.tooltip_text(), "Theme: Dark");

        let sys_dark = ThemeModeToggleDesc::new(ThemePreference::System, ThemeKind::Dark);
        assert_eq!(sys_dark.icon(), FluentIcon::Desktop);
        assert_eq!(sys_dark.tooltip_text(), "Theme: Follow system (Dark)");

        let sys_light = ThemeModeToggleDesc::new(ThemePreference::System, ThemeKind::Light);
        assert_eq!(sys_light.icon(), FluentIcon::Desktop);
        assert_eq!(sys_light.tooltip_text(), "Theme: Follow system (Light)");

        let hc = ThemeModeToggleDesc::new(ThemePreference::HighContrast, ThemeKind::HighContrast);
        assert_eq!(hc.icon(), FluentIcon::Eye);
        assert_eq!(hc.tooltip_text(), "Theme: High contrast");
    }

    #[test]
    fn cycles_three_state_preference_cleanly() {
        let light = ThemeModeToggleDesc::new(ThemePreference::Light, ThemeKind::Light);
        assert_eq!(light.next_preference(), ThemePreference::Dark);

        let dark = ThemeModeToggleDesc::new(ThemePreference::Dark, ThemeKind::Dark);
        assert_eq!(dark.next_preference(), ThemePreference::System);

        let system = ThemeModeToggleDesc::new(ThemePreference::System, ThemeKind::Dark);
        assert_eq!(system.next_preference(), ThemePreference::Light);

        let hc = ThemeModeToggleDesc::new(ThemePreference::HighContrast, ThemeKind::HighContrast);
        assert_eq!(hc.next_preference(), ThemePreference::Light);
        assert!(!light.include_high_contrast);
    }

    #[test]
    fn cycles_four_state_when_include_high_contrast_enabled() {
        use crate::ergonomics::{UiWidget, WidgetInputEvent, WidgetReduceCtx};
        use unbound_input::commands::{CommandId, builtin_commands};
        use unbound_input::{KeyChord, KeyName, PointerButton, TriggerPhase};
        use unbound_math::Vec2;

        let light = ThemeModeToggleDesc::new(ThemePreference::Light, ThemeKind::Light)
            .with_include_high_contrast(true);
        assert_eq!(light.next_preference(), ThemePreference::Dark);

        let dark = ThemeModeToggleDesc::new(ThemePreference::Dark, ThemeKind::Dark)
            .with_include_high_contrast(true);
        assert_eq!(dark.next_preference(), ThemePreference::System);

        let system = ThemeModeToggleDesc::new(ThemePreference::System, ThemeKind::Dark)
            .with_include_high_contrast(true);
        assert_eq!(system.next_preference(), ThemePreference::HighContrast);

        let hc = ThemeModeToggleDesc::new(ThemePreference::HighContrast, ThemeKind::HighContrast)
            .with_include_high_contrast(true);
        assert_eq!(hc.next_preference(), ThemePreference::Light);
        assert_eq!(hc.icon(), FluentIcon::Eye);
        assert_eq!(hc.short_label(), "Contrast");
        assert_eq!(hc.tooltip_text(), "Theme: High contrast");

        let rect = Rect::new(0.0, 0.0, 32.0, 32.0);
        let ctx = WidgetReduceCtx::default();
        let mut state = ThemePreference::Light;
        let click = WidgetInputEvent::PointerDown {
            pos: Vec2::new(16.0, 16.0),
            button: PointerButton::Left,
            click_count: 1,
            shift: false,
        };
        let confirm = WidgetInputEvent::Command {
            id: CommandId::new(builtin_commands::NAV_CONFIRM),
            phase: TriggerPhase::Press,
        };
        let space = WidgetInputEvent::KeyDown(KeyChord::new(KeyName::Named("Space")));

        let _ = light.reduce(&mut state, rect, &click, &ctx);
        assert_eq!(state, ThemePreference::Dark);
        let _ = light.reduce(&mut state, rect, &confirm, &ctx);
        assert_eq!(state, ThemePreference::System);
        let _ = light.reduce(&mut state, rect, &click, &ctx);
        assert_eq!(state, ThemePreference::HighContrast);
        let _ = light.reduce(&mut state, rect, &space, &ctx);
        assert_eq!(state, ThemePreference::Light);
    }

    #[test]
    fn hover_and_pressed_states_update_fill_with_constant_primitive_count() {
        let rect = Rect::new(
            0.0,
            0.0,
            THEME_MODE_TOGGLE_DEFAULT_SIZE,
            THEME_MODE_TOGGLE_DEFAULT_SIZE,
        );
        let idle = emit_theme_mode_toggle(
            1,
            &ThemeModeToggleDesc::new(ThemePreference::System, ThemeKind::Dark),
            rect,
            None,
        );
        let hovered = emit_theme_mode_toggle(
            1,
            &ThemeModeToggleDesc::new(ThemePreference::System, ThemeKind::Dark).with_state(
                ControlState {
                    phase: PointerPhase::Hovered,
                    ..ControlState::default()
                },
            ),
            rect,
            None,
        );
        let pressed = emit_theme_mode_toggle(
            1,
            &ThemeModeToggleDesc::new(ThemePreference::System, ThemeKind::Dark).with_state(
                ControlState {
                    phase: PointerPhase::Pressed,
                    ..ControlState::default()
                },
            ),
            rect,
            None,
        );

        assert_eq!(idle.primitives.len(), 2);
        assert_eq!(hovered.primitives.len(), 2);
        assert_eq!(pressed.primitives.len(), 2);
        assert_eq!(idle.icons.len(), 1);
        assert_eq!(hovered.icons.len(), 1);
        assert_eq!(pressed.icons.len(), 1);

        assert_eq!(
            idle.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(
            hovered.primitives[0].fill_token_or_uv,
            u32::from(Token::CONTROL_HOVER.raw())
        );
        assert_eq!(
            pressed.primitives[0].fill_token_or_uv,
            u32::from(Token::PRESSED.raw())
        );
        assert!(idle.hit.is_some());
        assert!(idle.focusable);
    }

    #[test]
    fn disabled_toggle_clears_hit_and_focus() {
        let rect = Rect::new(0.0, 0.0, 40.0, 40.0);
        let desc = ThemeModeToggleDesc::new(ThemePreference::Dark, ThemeKind::Dark)
            .with_size(40.0)
            .with_state(ControlState {
                disabled: true,
                ..ControlState::default()
            });
        let out = emit_theme_mode_toggle(2, &desc, rect, None);
        assert_eq!(out.primitives.len(), 2);
        assert!(out.hit.is_none());
        assert!(!out.focusable);
        assert_eq!(out.primitives[1].opacity(), 0.0);
    }
}
