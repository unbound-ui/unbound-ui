use unbound_backdrop::{
    BackdropInputs, BackdropPlan, BackdropSelection, BackdropSource, DEFAULT_BACKDROP_STRENGTH,
    DwmMaterial, MaterialKind, sanitize_backdrop_strength,
};
use unbound_platform::{
    NativeWindow, WindowBackdropMaterial, accent_policy_export_available, clear_window_accent_tint,
    set_window_accent_tint, set_window_backdrop, set_window_dark_mode, windows_build,
};
use unbound_theme::ThemeKind;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BackdropChannel {
    Dwm(WindowBackdropMaterial),
    AccentTint(u32),
    Off,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AppearanceCaps {
    pub windows_build: Option<u32>,
    pub premultiplied_alpha_supported: bool,
    pub accent_policy_export: bool,
}

impl AppearanceCaps {
    #[must_use]
    pub const fn new(
        windows_build: Option<u32>,
        premultiplied_alpha_supported: bool,
        accent_policy_export: bool,
    ) -> Self {
        Self {
            windows_build,
            premultiplied_alpha_supported,
            accent_policy_export,
        }
    }

    #[must_use]
    pub fn detect(premultiplied_alpha_supported: bool) -> Self {
        Self {
            windows_build: windows_build(),
            premultiplied_alpha_supported,
            accent_policy_export: accent_policy_export_available(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppearanceDiff {
    pub channel: Option<BackdropChannel>,
    pub dark_mode: Option<bool>,
    pub clear_alpha: Option<f32>,
}

impl AppearanceDiff {
    #[must_use]
    pub fn has_changes(&self) -> bool {
        self.channel.is_some() || self.dark_mode.is_some() || self.clear_alpha.is_some()
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AppearanceIntent {
    Material(Option<WindowBackdropMaterial>),
    AccentTint(u32),
    Selection {
        selection: BackdropSelection,
        accent_tint: Option<u32>,
    },
}

impl From<BackdropSelection> for AppearanceIntent {
    fn from(selection: BackdropSelection) -> Self {
        Self::Selection {
            selection,
            accent_tint: None,
        }
    }
}

impl From<(BackdropSelection, u32)> for AppearanceIntent {
    fn from((selection, tint): (BackdropSelection, u32)) -> Self {
        Self::Selection {
            selection,
            accent_tint: Some(tint),
        }
    }
}

#[must_use]
pub const fn dwm_material_to_platform(dwm: DwmMaterial) -> WindowBackdropMaterial {
    match dwm {
        DwmMaterial::None => WindowBackdropMaterial::None,
        DwmMaterial::System => WindowBackdropMaterial::System,
        DwmMaterial::Mica => WindowBackdropMaterial::Mica,
        DwmMaterial::MicaAlt => WindowBackdropMaterial::Tabbed,
        DwmMaterial::Acrylic => WindowBackdropMaterial::Acrylic,
        DwmMaterial::Immersive => WindowBackdropMaterial::None,
    }
}

#[must_use]
pub fn backdrop_channel_request(plan: &BackdropPlan) -> BackdropChannel {
    if let Some(argb) = plan.accent_tint {
        BackdropChannel::AccentTint(argb)
    } else if plan.source == BackdropSource::Native && plan.material != DwmMaterial::None {
        let mat = dwm_material_to_platform(plan.material);
        if mat == WindowBackdropMaterial::None {
            BackdropChannel::Off
        } else {
            BackdropChannel::Dwm(mat)
        }
    } else {
        BackdropChannel::Off
    }
}

#[derive(Clone, Debug)]
pub struct WindowAppearance {
    applied_channel: BackdropChannel,
    applied_dark_mode: Option<bool>,
    applied_clear_alpha: f32,
    host_clear_alpha: Option<f32>,
    backdrop_strength: f32,
    window_active: bool,
    force_active_appearance: bool,
    plan: Option<BackdropPlan>,
}

impl Default for WindowAppearance {
    fn default() -> Self {
        Self {
            applied_channel: BackdropChannel::Off,
            applied_dark_mode: None,
            applied_clear_alpha: 1.0,
            host_clear_alpha: None,
            backdrop_strength: DEFAULT_BACKDROP_STRENGTH,
            window_active: true,
            force_active_appearance: false,
            plan: None,
        }
    }
}

impl WindowAppearance {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_host_clear_alpha(&mut self, alpha: f32) {
        self.host_clear_alpha = Some(alpha.clamp(0.0, 1.0));
    }

    pub fn set_backdrop_strength(&mut self, strength: f32) {
        self.backdrop_strength = sanitize_backdrop_strength(strength);
    }

    #[must_use]
    pub const fn backdrop_strength(&self) -> f32 {
        self.backdrop_strength
    }

    pub fn set_window_active(&mut self, active: bool) {
        self.window_active = active;
    }

    #[must_use]
    pub const fn window_active(&self) -> bool {
        self.window_active
    }

    pub fn set_force_active_appearance(&mut self, force: bool) {
        self.force_active_appearance = force;
    }

    #[must_use]
    pub const fn force_active_appearance(&self) -> bool {
        self.force_active_appearance
    }

    #[must_use]
    pub const fn effective_window_active(&self) -> bool {
        self.window_active || self.force_active_appearance
    }

    #[must_use]
    pub fn self_drawn_opacity(&self) -> f32 {
        self.plan
            .as_ref()
            .map_or(0.0, |plan| plan.self_drawn_opacity)
    }

    #[must_use]
    pub fn plan(&self) -> Option<&BackdropPlan> {
        self.plan.as_ref()
    }

    #[must_use]
    pub const fn applied_clear_alpha(&self) -> f32 {
        self.applied_clear_alpha
    }

    pub fn set(
        &mut self,
        intent: Option<WindowBackdropMaterial>,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        self.set_intent(AppearanceIntent::Material(intent), caps, theme)
    }

    pub fn set_accent_tint(
        &mut self,
        argb: u32,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        self.set_intent(AppearanceIntent::AccentTint(argb), caps, theme)
    }

    pub fn set_selection(
        &mut self,
        selection: BackdropSelection,
        accent_tint: Option<u32>,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        self.set_intent(
            AppearanceIntent::Selection {
                selection,
                accent_tint,
            },
            caps,
            theme,
        )
    }

    pub fn set_plan(
        &mut self,
        plan: &BackdropPlan,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        let is_open = plan.material_kind != MaterialKind::None;
        self.sync_with_plan(plan, is_open, caps, theme)
    }

    pub fn set_intent(
        &mut self,
        intent: AppearanceIntent,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        if matches!(
            intent,
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent))
        ) {
            let plan = BackdropPlan::transparent(caps.premultiplied_alpha_supported);
            let target_channel = if caps.premultiplied_alpha_supported {
                BackdropChannel::Dwm(WindowBackdropMaterial::Transparent)
            } else {
                BackdropChannel::Off
            };
            let target_clear_alpha = plan.clear_alpha;
            return self.sync_targets(&plan, target_channel, target_clear_alpha, theme);
        }

        let (selection, accent_tint_argb, is_open) = match intent {
            AppearanceIntent::Material(None | Some(WindowBackdropMaterial::None)) => (
                BackdropSelection {
                    material: MaterialKind::None,
                    source: BackdropSource::Auto,
                },
                unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB,
                false,
            ),
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent)) => {
                unreachable!("Transparent intent handled above")
            }
            AppearanceIntent::Material(Some(WindowBackdropMaterial::System)) => (
                BackdropSelection {
                    material: MaterialKind::FollowSystem,
                    source: BackdropSource::Native,
                },
                unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB,
                true,
            ),
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)) => (
                BackdropSelection {
                    material: MaterialKind::Mica,
                    source: BackdropSource::Native,
                },
                unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB,
                true,
            ),
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Tabbed)) => (
                BackdropSelection {
                    material: MaterialKind::MicaAlt,
                    source: BackdropSource::Native,
                },
                unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB,
                true,
            ),
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Acrylic)) => (
                BackdropSelection {
                    material: MaterialKind::Acrylic,
                    source: BackdropSource::Native,
                },
                unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB,
                true,
            ),
            AppearanceIntent::AccentTint(argb) => (
                BackdropSelection {
                    material: MaterialKind::AcrylicTint,
                    source: BackdropSource::Native,
                },
                argb,
                true,
            ),
            AppearanceIntent::Selection {
                selection,
                accent_tint,
            } => {
                let tint = accent_tint.unwrap_or(unbound_backdrop::DEFAULT_ACRYLIC_TINT_ARGB);
                let open = selection.material != MaterialKind::None;
                (selection, tint, open)
            }
        };

        let dark = matches!(theme, ThemeKind::Dark | ThemeKind::HighContrast);
        let plan = BackdropPlan::derive(BackdropInputs {
            selection,
            windows_build: caps.windows_build,
            premultiplied_alpha_supported: caps.premultiplied_alpha_supported,
            accent_policy_export: caps.accent_policy_export,
            accent_tint_argb,
            window_screen_rect: None,
            primary_screen_rect: None,
            primary_screen_scale: 1.0,
            dark,
            self_drawn_ready: false,
            strength: self.backdrop_strength,
            window_active: self.effective_window_active(),
        });

        self.sync_with_plan(&plan, is_open, caps, theme)
    }

    fn sync_with_plan(
        &mut self,
        plan: &BackdropPlan,
        is_open: bool,
        caps: AppearanceCaps,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        let target_channel = backdrop_channel_request(plan);

        let target_clear_alpha = if is_open {
            if !caps.premultiplied_alpha_supported {
                1.0
            } else {
                plan.clear_alpha
            }
        } else {
            self.host_clear_alpha.unwrap_or(1.0)
        };

        self.sync_targets(plan, target_channel, target_clear_alpha, theme)
    }

    fn sync_targets(
        &mut self,
        plan: &BackdropPlan,
        target_channel: BackdropChannel,
        target_clear_alpha: f32,
        theme: ThemeKind,
    ) -> AppearanceDiff {
        let target_dark_mode = matches!(theme, ThemeKind::Dark | ThemeKind::HighContrast);

        let diff_channel = if target_channel != self.applied_channel {
            Some(target_channel)
        } else {
            None
        };

        let diff_dark_mode = if self.applied_dark_mode != Some(target_dark_mode) {
            Some(target_dark_mode)
        } else {
            None
        };

        let diff_clear_alpha = if (target_clear_alpha - self.applied_clear_alpha).abs() > 1e-6 {
            Some(target_clear_alpha)
        } else {
            None
        };

        self.applied_channel = target_channel;
        self.applied_dark_mode = Some(target_dark_mode);
        self.applied_clear_alpha = target_clear_alpha;
        self.plan = Some(plan.clone());

        AppearanceDiff {
            channel: diff_channel,
            dark_mode: diff_dark_mode,
            clear_alpha: diff_clear_alpha,
        }
    }
}

pub fn apply_appearance_diff_to_platform(diff: &AppearanceDiff, hwnd: isize) {
    if let Some(dark) = diff.dark_mode {
        set_window_dark_mode(hwnd, dark);
    }
    if let Some(channel) = diff.channel {
        match channel {
            BackdropChannel::Dwm(material) => {
                let _ = clear_window_accent_tint(hwnd);
                let _ = set_window_backdrop(hwnd, material);
            }
            BackdropChannel::AccentTint(argb) => {
                let _ = set_window_backdrop(hwnd, WindowBackdropMaterial::None);
                let _ = set_window_accent_tint(hwnd, argb);
            }
            BackdropChannel::Off => {
                let _ = clear_window_accent_tint(hwnd);
                let _ = set_window_backdrop(hwnd, WindowBackdropMaterial::None);
            }
        }
    }
}

pub fn apply_appearance_diff_to_window(diff: &AppearanceDiff, window: &NativeWindow) {
    if let Some(dark) = diff.dark_mode {
        window.set_dark_mode(dark);
    }
    if let Some(channel) = diff.channel {
        match channel {
            BackdropChannel::Dwm(material) => {
                let _ = window.clear_accent_tint();
                let _ = window.set_backdrop(material);
            }
            BackdropChannel::AccentTint(argb) => {
                let _ = window.set_backdrop(WindowBackdropMaterial::None);
                let _ = window.set_accent_tint(argb);
            }
            BackdropChannel::Off => {
                let _ = window.clear_accent_tint();
                let _ = window.set_backdrop(WindowBackdropMaterial::None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_backdrop_dark_mode_flips_once_at_transition_start() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let mut ledger = WindowAppearance::new();
        let set = unbound_theme::ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);

        let init = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            ThemeKind::Light,
        );
        assert_eq!(init.dark_mode, Some(false));

        let mut tr = unbound_theme::ThemeTransition::new(light);
        assert!(tr.begin(dark, 0.0, 0.24));

        assert!(tr.advance_with_policy(0.01, unbound_anim::MotionPolicy::normal()));
        let start = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            tr.effective_backdrop_theme(),
        );
        assert_eq!(start.dark_mode, Some(true));

        assert!(tr.advance_with_policy(0.12, unbound_anim::MotionPolicy::normal()));
        let mid = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            tr.effective_backdrop_theme(),
        );
        assert_eq!(mid.dark_mode, None);

        assert!(!tr.advance_with_policy(0.24, unbound_anim::MotionPolicy::normal()));
        let done = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            tr.effective_backdrop_theme(),
        );
        assert_eq!(done.dark_mode, None);
    }

    #[test]
    fn transparent_intent_round_trips_with_mica_tabbed_and_none() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let mut ledger = WindowAppearance::new();

        let to_transparent = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(
            to_transparent.channel,
            Some(BackdropChannel::Dwm(WindowBackdropMaterial::Transparent))
        );
        assert_eq!(to_transparent.clear_alpha, Some(0.0));
        assert_eq!(ledger.applied_clear_alpha(), 0.0);

        let repeat = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent)),
            caps,
            ThemeKind::Dark,
        );
        assert!(!repeat.has_changes());

        let to_tabbed = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Tabbed)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(
            to_tabbed.channel,
            Some(BackdropChannel::Dwm(WindowBackdropMaterial::Tabbed))
        );
        assert_eq!(to_tabbed.clear_alpha, None);

        let back_transparent = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(
            back_transparent.channel,
            Some(BackdropChannel::Dwm(WindowBackdropMaterial::Transparent))
        );
        assert_eq!(back_transparent.clear_alpha, None);

        let to_none = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::None)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(to_none.channel, Some(BackdropChannel::Off));
        assert_eq!(to_none.clear_alpha, Some(1.0));
        assert_eq!(ledger.applied_clear_alpha(), 1.0);

        let opaque_caps = AppearanceCaps::new(Some(22631), false, true);
        let mut opaque_ledger = WindowAppearance::new();
        let fallback = opaque_ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Transparent)),
            opaque_caps,
            ThemeKind::Dark,
        );
        assert_eq!(fallback.channel, None);
        assert_eq!(fallback.clear_alpha, None);
        assert_eq!(opaque_ledger.applied_clear_alpha(), 1.0);
    }

    #[test]
    fn high_contrast_uses_dark_mode_without_light_border_flash() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let mut ledger = WindowAppearance::new();

        let init = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(init.dark_mode, Some(true));
        assert_eq!(init.clear_alpha, Some(0.0));

        let to_hc = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::None)),
            caps,
            ThemeKind::HighContrast,
        );
        assert_eq!(to_hc.dark_mode, None);
        assert_eq!(to_hc.channel, Some(BackdropChannel::Off));
        assert_eq!(to_hc.clear_alpha, Some(1.0));

        let back_dark = ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(back_dark.dark_mode, None);
        assert_eq!(
            back_dark.channel,
            Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica))
        );
        assert_eq!(back_dark.clear_alpha, Some(0.0));

        let mut light_ledger = WindowAppearance::new();
        let light_init = light_ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::Mica)),
            caps,
            ThemeKind::Light,
        );
        assert_eq!(light_init.dark_mode, Some(false));
        let light_to_hc = light_ledger.set_intent(
            AppearanceIntent::Material(Some(WindowBackdropMaterial::None)),
            caps,
            ThemeKind::HighContrast,
        );
        assert_eq!(light_to_hc.dark_mode, Some(true));
    }

    #[test]
    fn continuous_backdrop_strength_updates_clear_alpha_and_retains_system_channel_at_zero() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let mut ledger = WindowAppearance::new();

        let init = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(
            init.channel,
            Some(BackdropChannel::Dwm(WindowBackdropMaterial::Mica))
        );
        assert_eq!(init.dark_mode, Some(true));
        assert_eq!(init.clear_alpha, Some(0.0));
        assert_eq!(ledger.applied_clear_alpha(), 0.0);

        ledger.set_backdrop_strength(0.5);
        let half = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(half.channel, None);
        assert_eq!(half.dark_mode, None);
        assert_eq!(half.clear_alpha, Some(0.5));
        assert!((ledger.applied_clear_alpha() - 0.5).abs() < 1e-6);

        let repeat_half = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert!(!repeat_half.has_changes());

        ledger.set_backdrop_strength(0.0);
        let zero = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(zero.channel, None);
        assert_eq!(zero.clear_alpha, Some(1.0));
        assert_eq!(ledger.applied_clear_alpha(), 1.0);
        let zero_plan = ledger.plan().expect("plan must be recorded");
        assert_eq!(zero_plan.material, DwmMaterial::Mica);
        assert!(!zero_plan.root_background_transparent);

        ledger.set_backdrop_strength(0.25);
        let pull_back = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(pull_back.channel, None);
        assert_eq!(pull_back.clear_alpha, Some(0.75));
        assert!((ledger.applied_clear_alpha() - 0.75).abs() < 1e-6);

        ledger.set_backdrop_strength(f32::NAN);
        assert_eq!(ledger.backdrop_strength(), 1.0);
        ledger.set_backdrop_strength(-0.5);
        assert_eq!(ledger.backdrop_strength(), 0.0);
        ledger.set_backdrop_strength(1.5);
        assert_eq!(ledger.backdrop_strength(), 1.0);
        let restored = ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(restored.clear_alpha, Some(0.0));
    }

    #[test]
    fn self_drawn_selection_propagates_self_drawn_opacity_and_keeps_opaque_clear() {
        let caps = AppearanceCaps::new(None, false, false);
        let mut ledger = WindowAppearance::new();
        ledger.set_backdrop_strength(0.4);
        let diff = ledger.set_selection(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            None,
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(diff.channel, None);
        assert_eq!(diff.clear_alpha, None);
        assert_eq!(ledger.applied_clear_alpha(), 1.0);
        assert!((ledger.self_drawn_opacity() - 0.4).abs() < 1e-6);
    }

    #[test]
    fn window_active_degrades_accent_tint_and_self_drawn_without_dropping_channel() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let tint = 0xCCD07800;

        let mut accent_ledger = WindowAppearance::new();
        let d_on = accent_ledger.set_accent_tint(tint, caps, ThemeKind::Dark);
        assert_eq!(d_on.channel, Some(BackdropChannel::AccentTint(tint)));
        assert_eq!(d_on.clear_alpha, Some(0.0));

        accent_ledger.set_window_active(false);
        let d_off = accent_ledger.set_accent_tint(tint, caps, ThemeKind::Dark);
        assert_eq!(d_off.channel, None);
        assert_eq!(d_off.clear_alpha, Some(1.0));
        assert_eq!(accent_ledger.applied_clear_alpha(), 1.0);

        accent_ledger.set_window_active(true);
        let d_back = accent_ledger.set_accent_tint(tint, caps, ThemeKind::Dark);
        assert_eq!(d_back.channel, None);
        assert_eq!(d_back.clear_alpha, Some(0.0));

        let mut mica_ledger = WindowAppearance::new();
        let m_on = mica_ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(m_on.clear_alpha, Some(0.0));
        mica_ledger.set_window_active(false);
        let m_off = mica_ledger.set(Some(WindowBackdropMaterial::Mica), caps, ThemeKind::Dark);
        assert_eq!(m_off.channel, None);
        assert_eq!(m_off.clear_alpha, None);
        assert_eq!(mica_ledger.applied_clear_alpha(), 0.0);

        let mut self_ledger = WindowAppearance::new();
        self_ledger.set_backdrop_strength(0.6);
        let _ = self_ledger.set_selection(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            None,
            caps,
            ThemeKind::Dark,
        );
        assert!((self_ledger.self_drawn_opacity() - 0.6).abs() < 1e-6);

        self_ledger.set_window_active(false);
        let _ = self_ledger.set_selection(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            None,
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(self_ledger.self_drawn_opacity(), 0.0);

        self_ledger.set_window_active(true);
        let _ = self_ledger.set_selection(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            None,
            caps,
            ThemeKind::Dark,
        );
        assert!((self_ledger.self_drawn_opacity() - 0.6).abs() < 1e-6);
    }

    #[test]
    fn force_active_appearance_preserves_accent_tint_and_self_drawn_while_window_inactive() {
        let caps = AppearanceCaps::new(Some(22621), true, true);
        let tint = 0xCC22_3344_u32;

        let mut accent_ledger = WindowAppearance::new();
        assert!(!accent_ledger.force_active_appearance());
        assert!(accent_ledger.effective_window_active());
        let on = accent_ledger.set_accent_tint(tint, caps, ThemeKind::Dark);
        assert_eq!(on.clear_alpha, Some(0.0));

        accent_ledger.set_force_active_appearance(true);
        accent_ledger.set_window_active(false);
        assert!(!accent_ledger.window_active());
        assert!(accent_ledger.force_active_appearance());
        assert!(accent_ledger.effective_window_active());
        let forced_inactive = accent_ledger.set_accent_tint(tint, caps, ThemeKind::Dark);
        assert_eq!(forced_inactive.clear_alpha, None);
        assert_eq!(accent_ledger.applied_clear_alpha(), 0.0);

        accent_ledger.set_force_active_appearance(false);
        assert!(!accent_ledger.effective_window_active());
        let unforced_inactive = accent_ledger.set_accent_tint(tint, caps, ThemeKind::Dark);
        assert_eq!(unforced_inactive.clear_alpha, Some(1.0));
        assert_eq!(accent_ledger.applied_clear_alpha(), 1.0);

        let mut self_ledger = WindowAppearance::new();
        self_ledger.set_backdrop_strength(0.6);
        let _ = self_ledger.set_selection(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            None,
            caps,
            ThemeKind::Dark,
        );
        assert!((self_ledger.self_drawn_opacity() - 0.6).abs() < 1e-6);

        self_ledger.set_force_active_appearance(true);
        self_ledger.set_window_active(false);
        let _ = self_ledger.set_selection(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            None,
            caps,
            ThemeKind::Dark,
        );
        assert!((self_ledger.self_drawn_opacity() - 0.6).abs() < 1e-6);

        self_ledger.set_force_active_appearance(false);
        let _ = self_ledger.set_selection(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            None,
            caps,
            ThemeKind::Dark,
        );
        assert_eq!(self_ledger.self_drawn_opacity(), 0.0);
    }
}
