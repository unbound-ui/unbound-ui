use unbound_backdrop::{
    BackdropDegradationReason, BackdropInputs, BackdropPlan, BackdropSelection, BackdropSource,
    FallbackReason, MaterialKind, PixelRect, UnavailableReason, primary_screen_rect,
    primary_screen_scale,
};
use unbound_math::{Color, Rect};
use unbound_settings_core::BackdropPreference;
use unbound_theme::{
    BackgroundMode, BackgroundSettings, ThemeKind, compute_readability_scrim,
    resolve_effective_backdrop_preference_layered,
};

use crate::appearance::AppearanceCaps;
use crate::backdrop::MicaBackdrop;
use crate::{AppEventSender, ViewBuilder, mix_key};

#[must_use]
pub const fn backdrop_preference_to_selection(preference: BackdropPreference) -> BackdropSelection {
    match preference {
        BackdropPreference::None | BackdropPreference::Transparent => {
            BackdropSelection::new(MaterialKind::None, BackdropSource::Auto)
        }
        BackdropPreference::System => {
            BackdropSelection::new(MaterialKind::FollowSystem, BackdropSource::Auto)
        }
        BackdropPreference::Mica => {
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::Auto)
        }
        BackdropPreference::Tabbed => {
            BackdropSelection::new(MaterialKind::MicaAlt, BackdropSource::Auto)
        }
        BackdropPreference::Acrylic => {
            BackdropSelection::new(MaterialKind::Acrylic, BackdropSource::Auto)
        }
    }
}

#[must_use]
pub fn derive_backdrop_degradation_reason(
    requested_preference: BackdropPreference,
    background: &BackgroundSettings,
    theme: ThemeKind,
    system_transparency_enabled: bool,
    premultiplied_alpha_supported: bool,
    plan: &BackdropPlan,
) -> Option<BackdropDegradationReason> {
    if matches!(
        requested_preference,
        BackdropPreference::None | BackdropPreference::Transparent
    ) {
        return None;
    }
    if matches!(theme, ThemeKind::HighContrast) {
        return Some(BackdropDegradationReason::HighContrast);
    }
    if !system_transparency_enabled {
        return Some(BackdropDegradationReason::SystemTransparencyDisabled);
    }
    if !matches!(background.mode, BackgroundMode::None)
        && background.clamped_opacity() >= 1.0 - f32::EPSILON
    {
        return Some(BackdropDegradationReason::OccludedByOpaqueContent);
    }
    if matches!(
        plan.unavailable,
        Some(UnavailableReason::PremultipliedAlphaUnsupported)
    ) || (!premultiplied_alpha_supported && plan.source != BackdropSource::SelfDrawn)
    {
        return Some(BackdropDegradationReason::PremultipliedAlphaUnavailable);
    }
    match plan.fallback {
        Some(FallbackReason::NoSelfDrawnVariant { .. }) => {
            Some(BackdropDegradationReason::NoSelfDrawnVariant)
        }
        Some(FallbackReason::NativeUnavailable { .. }) => {
            Some(BackdropDegradationReason::NativeUnavailable)
        }
        None => {
            if plan.unavailable.is_some() {
                Some(BackdropDegradationReason::NativeUnavailable)
            } else {
                None
            }
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub struct LayeredBackgroundInputs<'a> {
    pub backdrop_preference: BackdropPreference,
    pub backdrop_strength: f32,
    pub background: &'a BackgroundSettings,
    pub theme: ThemeKind,
    pub system_transparency_enabled: bool,
    pub caps: AppearanceCaps,
    pub window_screen_rect: Option<PixelRect>,
    pub window_active: bool,
    pub force_active_appearance: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayeredBackgroundFrame {
    pub effective_backdrop: BackdropPreference,
    pub plan: BackdropPlan,
    pub root_background_transparent: bool,
    pub live_motion_active: bool,
    pub solid_overlay: Option<([u8; 4], f32)>,
    pub readability_scrim: Option<(Color, f32)>,
    pub degradation_reason: Option<BackdropDegradationReason>,
}

#[derive(Debug, Default)]
pub struct LayeredBackgroundHost {
    mica: MicaBackdrop,
    last_plan: Option<BackdropPlan>,
}

impl LayeredBackgroundHost {
    #[must_use]
    pub fn new() -> Self {
        Self {
            mica: MicaBackdrop::new(),
            last_plan: None,
        }
    }

    #[must_use]
    pub fn mica(&self) -> &MicaBackdrop {
        &self.mica
    }

    pub fn mica_mut(&mut self) -> &mut MicaBackdrop {
        &mut self.mica
    }

    #[must_use]
    pub fn evaluate(&self, inputs: LayeredBackgroundInputs<'_>) -> LayeredBackgroundFrame {
        let opacity = inputs.background.clamped_opacity();
        let effective_backdrop = resolve_effective_backdrop_preference_layered(
            inputs.background.mode,
            opacity,
            inputs.backdrop_preference,
            inputs.theme,
            inputs.system_transparency_enabled,
        );
        let selection = backdrop_preference_to_selection(effective_backdrop);
        let effective_active = inputs.window_active || inputs.force_active_appearance;
        let plan = BackdropPlan::derive(BackdropInputs {
            selection,
            windows_build: inputs.caps.windows_build,
            premultiplied_alpha_supported: inputs.caps.premultiplied_alpha_supported,
            accent_policy_export: inputs.caps.accent_policy_export,
            accent_tint_argb: 0,
            window_screen_rect: inputs.window_screen_rect,
            primary_screen_rect: primary_screen_rect(),
            primary_screen_scale: primary_screen_scale(),
            dark: matches!(inputs.theme, ThemeKind::Dark | ThemeKind::HighContrast),
            self_drawn_ready: self.mica.visible(),
            strength: inputs.backdrop_strength,
            window_active: effective_active,
        });

        let live_motion_active =
            inputs.background.mode == BackgroundMode::LiveMotion && opacity > 0.001;
        let root_background_transparent = plan.root_background_transparent || live_motion_active;

        let solid_overlay =
            if inputs.background.mode == BackgroundMode::SolidColor && opacity > 0.001 {
                let rgb = inputs.background.solid_color & 0x00FF_FFFF;
                Some((
                    [
                        ((rgb >> 16) & 0xFF) as u8,
                        ((rgb >> 8) & 0xFF) as u8,
                        (rgb & 0xFF) as u8,
                        255,
                    ],
                    opacity,
                ))
            } else {
                None
            };

        let scrim_strength = inputs.background.effective_scrim_strength();
        let readability_scrim = if scrim_strength > 0.001 {
            Some(compute_readability_scrim(
                inputs.theme,
                inputs.system_transparency_enabled,
                scrim_strength,
            ))
        } else {
            None
        };

        let degradation_reason = derive_backdrop_degradation_reason(
            inputs.backdrop_preference,
            inputs.background,
            inputs.theme,
            inputs.system_transparency_enabled,
            inputs.caps.premultiplied_alpha_supported,
            &plan,
        );

        LayeredBackgroundFrame {
            effective_backdrop,
            plan,
            root_background_transparent,
            live_motion_active,
            solid_overlay,
            readability_scrim,
            degradation_reason,
        }
    }

    pub fn sync(
        &mut self,
        inputs: LayeredBackgroundInputs<'_>,
        event_sender: Option<AppEventSender>,
    ) -> LayeredBackgroundFrame {
        let frame = self.evaluate(inputs);
        self.mica.set_strength(frame.plan.self_drawn_opacity);
        self.mica
            .sync(frame.plan.texture, frame.plan.uv, event_sender);
        self.last_plan = Some(frame.plan.clone());
        frame
    }

    pub fn draw_mica_layer(&mut self, view: &mut ViewBuilder<'_>, root_key: u64) -> bool {
        self.mica.draw(view, mix_key(root_key, 0x4D49_4341))
    }

    #[must_use]
    pub const fn root_fill_token(
        frame: &LayeredBackgroundFrame,
        opaque_background_token: u16,
    ) -> u16 {
        if frame.root_background_transparent {
            unbound_theme::Token::NONE.raw()
        } else {
            opaque_background_token
        }
    }

    #[must_use]
    pub fn build_solid_overlay_output(
        viewport: Rect,
        z: u16,
        frame: &LayeredBackgroundFrame,
    ) -> Option<unbound_widgets::WidgetOutput> {
        let (rgba, opacity) = frame.solid_overlay?;
        let prim = unbound_gpu::GpuPrimitiveInstance {
            local_pos: [viewport.origin.x, viewport.origin.y],
            size: [viewport.size.x, viewport.size.y],
            fill_token_or_uv: u32::from(unbound_theme::Token::NONE.raw()),
            border_token_or_tex: u32::from(unbound_theme::Token::NONE.raw()),
            prim_type_and_flags: unbound_gpu::GpuPrimitiveInstance::pack_type(
                unbound_gpu::PrimType::RoundedRect,
                unbound_gpu::BlendMode::Normal,
                unbound_gpu::PrimFlags::with_sub(
                    unbound_gpu::SubElement::Background,
                    unbound_gpu::PrimFlags::GRADIENT_LINEAR,
                )
                .bits(),
            ),
            extra_payload_idx: 0,
            z_and_opacity: unbound_gpu::GpuPrimitiveInstance::pack_z_opacity(z, opacity),
            ..Default::default()
        };
        Some(unbound_widgets::WidgetOutput {
            primitives: vec![prim],
            payloads: vec![unbound_gpu::GpuPayload::gradient_linear_rgba(
                [0.0, 0.0],
                [1.0, 1.0],
                rgba,
                rgba,
                1.0,
            )],
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_caps() -> AppearanceCaps {
        AppearanceCaps::new(Some(22621), true, true)
    }

    #[test]
    fn default_none_background_keeps_mica_transparent_with_no_degradation() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings::default();
        let frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: true,
            force_active_appearance: false,
        });
        assert_eq!(frame.effective_backdrop, BackdropPreference::Mica);
        assert!(frame.root_background_transparent);
        assert!(frame.solid_overlay.is_none());
        assert_eq!(frame.degradation_reason, None);
    }

    #[test]
    fn opaque_upper_content_reports_occluded_reason_without_mutating_opacity() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings {
            mode: BackgroundMode::Picture,
            opacity: 1.0,
            ..BackgroundSettings::default()
        };

        let frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: true,
            force_active_appearance: false,
        });
        assert_eq!(frame.effective_backdrop, BackdropPreference::None);
        assert_eq!(
            frame.degradation_reason,
            Some(BackdropDegradationReason::OccludedByOpaqueContent)
        );
        assert!((bg.opacity - 1.0).abs() < 1e-6);
    }

    #[test]
    fn high_contrast_and_system_transparency_off_report_structured_reasons() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings::default();

        let hc = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::HighContrast,
            system_transparency_enabled: true,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: true,
            force_active_appearance: false,
        });
        assert_eq!(
            hc.degradation_reason,
            Some(BackdropDegradationReason::HighContrast)
        );

        let trans_off = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: false,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: true,
            force_active_appearance: false,
        });
        assert_eq!(
            trans_off.degradation_reason,
            Some(BackdropDegradationReason::SystemTransparencyDisabled)
        );
    }

    #[test]
    fn live_motion_activates_transparent_root_without_solid_overlay() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings {
            mode: BackgroundMode::LiveMotion,
            opacity: 0.75,
            ..BackgroundSettings::default()
        };

        let frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: true,
            force_active_appearance: false,
        });
        assert!(frame.live_motion_active);
        assert!(frame.root_background_transparent);
        assert!(frame.solid_overlay.is_none());
        assert_eq!(frame.degradation_reason, None);
    }

    #[test]
    fn native_unavailable_on_non_windows_reports_native_unavailable_reason() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings::default();
        let frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: AppearanceCaps::new(None, false, false),
            window_screen_rect: None,
            window_active: true,
            force_active_appearance: false,
        });
        assert_eq!(
            frame.degradation_reason,
            Some(BackdropDegradationReason::NativeUnavailable)
        );
    }

    #[test]
    fn force_active_appearance_preserves_self_drawn_when_inactive_and_restores_on_unlock() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings::default();
        let self_drawn_caps = AppearanceCaps::new(Some(19045), true, false);

        let active_frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: self_drawn_caps,
            window_screen_rect: None,
            window_active: true,
            force_active_appearance: false,
        });
        assert!(active_frame.plan.self_drawn_opacity > 0.0);

        let inactive_frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: self_drawn_caps,
            window_screen_rect: None,
            window_active: false,
            force_active_appearance: false,
        });
        assert_eq!(inactive_frame.plan.self_drawn_opacity, 0.0);

        let locked_frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: self_drawn_caps,
            window_screen_rect: None,
            window_active: false,
            force_active_appearance: true,
        });
        assert!(
            (locked_frame.plan.self_drawn_opacity - active_frame.plan.self_drawn_opacity).abs()
                < 1e-6
        );

        let unlocked_frame = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: true,
            caps: self_drawn_caps,
            window_screen_rect: None,
            window_active: false,
            force_active_appearance: false,
        });
        assert_eq!(unlocked_frame.plan.self_drawn_opacity, 0.0);
    }

    #[test]
    fn force_active_appearance_does_not_bypass_high_contrast_or_disabled_transparency() {
        let host = LayeredBackgroundHost::new();
        let bg = BackgroundSettings::default();

        let hc = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::HighContrast,
            system_transparency_enabled: true,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: false,
            force_active_appearance: true,
        });
        assert_eq!(hc.effective_backdrop, BackdropPreference::None);
        assert!(!hc.root_background_transparent);
        assert_eq!(
            hc.degradation_reason,
            Some(BackdropDegradationReason::HighContrast)
        );

        let trans_off = host.evaluate(LayeredBackgroundInputs {
            backdrop_preference: BackdropPreference::Mica,
            backdrop_strength: 1.0,
            background: &bg,
            theme: ThemeKind::Dark,
            system_transparency_enabled: false,
            caps: default_caps(),
            window_screen_rect: None,
            window_active: false,
            force_active_appearance: true,
        });
        assert_eq!(trans_off.effective_backdrop, BackdropPreference::None);
        assert!(!trans_off.root_background_transparent);
        assert_eq!(
            trans_off.degradation_reason,
            Some(BackdropDegradationReason::SystemTransparencyDisabled)
        );
    }
}
