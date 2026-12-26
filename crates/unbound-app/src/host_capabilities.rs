use crate::control_plane_types::{
    ControlPlanePolicy, is_kill_switch_active, resolve_effective_enabled,
};
use crate::launch::LaunchOptions;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostProfile {
    DesktopApp,
    BareSurface,
}

impl HostProfile {
    #[must_use]
    pub const fn capabilities(self) -> HostCapabilities {
        HostCapabilities::from_profile(self)
    }

    #[must_use]
    pub const fn is_desktop_app(self) -> bool {
        matches!(self, Self::DesktopApp)
    }

    #[must_use]
    pub const fn is_bare_surface(self) -> bool {
        matches!(self, Self::BareSurface)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostCapabilities {
    pub profile: HostProfile,
    pub devtools: bool,
    pub perf_overlay: bool,
    pub text_context_menu_fallback: bool,
    pub scale_osd: bool,
    pub desktop_commands: bool,
    pub external_drag_hud: bool,
    pub cross_window_docking: bool,
    pub platform_file_drop: bool,
    pub platform_a11y: bool,
    pub default_window_icon: bool,
    pub desktop_startup_warmup: bool,
    pub allow_headless_routing: bool,
    pub control_plane_policy: ControlPlanePolicy,
}

impl From<HostProfile> for HostCapabilities {
    fn from(profile: HostProfile) -> Self {
        Self::from_profile(profile)
    }
}

impl HostCapabilities {
    #[must_use]
    pub const fn from_profile(profile: HostProfile) -> Self {
        match profile {
            HostProfile::DesktopApp => Self::desktop_app(),
            HostProfile::BareSurface => Self::bare_surface(),
        }
    }

    #[must_use]
    pub const fn desktop_app() -> Self {
        Self {
            profile: HostProfile::DesktopApp,
            devtools: true,
            perf_overlay: true,
            text_context_menu_fallback: true,
            scale_osd: true,
            desktop_commands: true,
            external_drag_hud: true,
            cross_window_docking: true,
            platform_file_drop: true,
            platform_a11y: true,
            default_window_icon: true,
            desktop_startup_warmup: true,
            allow_headless_routing: true,
            control_plane_policy: ControlPlanePolicy::Auto,
        }
    }

    #[must_use]
    pub const fn bare_surface() -> Self {
        Self {
            profile: HostProfile::BareSurface,
            devtools: false,
            perf_overlay: false,
            text_context_menu_fallback: false,
            scale_osd: false,
            desktop_commands: false,
            external_drag_hud: false,
            cross_window_docking: false,
            platform_file_drop: false,
            platform_a11y: false,
            default_window_icon: false,
            desktop_startup_warmup: false,
            allow_headless_routing: true,
            control_plane_policy: ControlPlanePolicy::Auto,
        }
    }

    #[must_use]
    pub const fn profile(&self) -> HostProfile {
        self.profile
    }

    #[must_use]
    pub const fn is_desktop_app(&self) -> bool {
        self.profile.is_desktop_app()
    }

    #[must_use]
    pub const fn is_bare_surface(&self) -> bool {
        self.profile.is_bare_surface()
    }

    #[must_use]
    pub const fn with_devtools(mut self, enabled: bool) -> Self {
        self.devtools = enabled;
        self
    }

    #[must_use]
    pub const fn with_perf_overlay(mut self, enabled: bool) -> Self {
        self.perf_overlay = enabled;
        self
    }

    #[must_use]
    pub const fn with_text_context_menu_fallback(mut self, enabled: bool) -> Self {
        self.text_context_menu_fallback = enabled;
        self
    }

    #[must_use]
    pub const fn with_scale_osd(mut self, enabled: bool) -> Self {
        self.scale_osd = enabled;
        self
    }

    #[must_use]
    pub const fn with_desktop_commands(mut self, enabled: bool) -> Self {
        self.desktop_commands = enabled;
        self
    }

    #[must_use]
    pub const fn with_external_drag_hud(mut self, enabled: bool) -> Self {
        self.external_drag_hud = enabled;
        self
    }

    #[must_use]
    pub const fn with_cross_window_docking(mut self, enabled: bool) -> Self {
        self.cross_window_docking = enabled;
        self
    }

    #[must_use]
    pub const fn with_platform_file_drop(mut self, enabled: bool) -> Self {
        self.platform_file_drop = enabled;
        self
    }

    #[must_use]
    pub const fn with_platform_a11y(mut self, enabled: bool) -> Self {
        self.platform_a11y = enabled;
        self
    }

    #[must_use]
    pub const fn with_default_window_icon(mut self, enabled: bool) -> Self {
        self.default_window_icon = enabled;
        self
    }

    #[must_use]
    pub const fn with_desktop_startup_warmup(mut self, enabled: bool) -> Self {
        self.desktop_startup_warmup = enabled;
        self
    }

    #[must_use]
    pub const fn with_allow_headless_routing(mut self, allow: bool) -> Self {
        self.allow_headless_routing = allow;
        self
    }

    #[must_use]
    pub const fn with_control_plane_policy(mut self, policy: ControlPlanePolicy) -> Self {
        self.control_plane_policy = policy;
        self
    }

    #[must_use]
    pub fn apply_to_window_config(
        &self,
        mut config: unbound_platform::WindowConfig,
    ) -> unbound_platform::WindowConfig {
        config.enable_file_drop = config.enable_file_drop && self.platform_file_drop;
        config.enable_a11y = config.enable_a11y && self.platform_a11y;
        config
    }

    #[must_use]
    pub const fn effective_headless_routing(&self, launch: LaunchOptions) -> bool {
        self.allow_headless_routing && launch.is_headless()
    }

    #[must_use]
    pub fn resolve_control_plane_enabled(
        &self,
        is_debug: bool,
        launch: LaunchOptions,
        args: &[String],
        env_control_plane: Option<&str>,
        env_ctl: Option<&str>,
    ) -> bool {
        if is_kill_switch_active(env_control_plane, env_ctl) {
            return false;
        }
        match self.control_plane_policy {
            ControlPlanePolicy::Disabled => false,
            ControlPlanePolicy::Enabled => true,
            ControlPlanePolicy::Auto => {
                if self.effective_headless_routing(launch) {
                    return true;
                }
                if launch.ctl && !args.iter().any(|arg| arg == "--no-ctl") {
                    return true;
                }
                resolve_effective_enabled(
                    ControlPlanePolicy::Auto,
                    is_debug,
                    args,
                    env_control_plane,
                    env_ctl,
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HostCapabilities, HostProfile};
    use crate::control_plane_types::ControlPlanePolicy;
    use crate::launch::{LaunchMode, LaunchOptions};
    use crate::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    };

    struct MinimalProbeApp;

    impl Application for MinimalProbeApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, _ui: &mut ViewBuilder<'_>) {}
    }

    #[test]
    fn host_profile_preset_matrix_matches_contract() {
        let desktop = HostProfile::DesktopApp.capabilities();
        assert_eq!(
            desktop,
            HostCapabilities::from_profile(HostProfile::DesktopApp)
        );
        assert_eq!(desktop, HostCapabilities::from(HostProfile::DesktopApp));
        assert!(desktop.is_desktop_app());
        assert!(!desktop.is_bare_surface());
        assert_eq!(desktop.profile(), HostProfile::DesktopApp);
        assert!(desktop.devtools);
        assert!(desktop.perf_overlay);
        assert!(desktop.text_context_menu_fallback);
        assert!(desktop.scale_osd);
        assert!(desktop.desktop_commands);
        assert!(desktop.external_drag_hud);
        assert!(desktop.cross_window_docking);
        assert!(desktop.platform_file_drop);
        assert!(desktop.platform_a11y);
        assert!(desktop.default_window_icon);
        assert!(desktop.desktop_startup_warmup);
        assert!(desktop.allow_headless_routing);
        assert_eq!(desktop.control_plane_policy, ControlPlanePolicy::Auto);

        let bare = HostProfile::BareSurface.capabilities();
        assert_eq!(
            bare,
            HostCapabilities::from_profile(HostProfile::BareSurface)
        );
        assert_eq!(bare, HostCapabilities::from(HostProfile::BareSurface));
        assert!(bare.is_bare_surface());
        assert!(!bare.is_desktop_app());
        assert_eq!(bare.profile(), HostProfile::BareSurface);
        assert!(!bare.devtools);
        assert!(!bare.perf_overlay);
        assert!(!bare.text_context_menu_fallback);
        assert!(!bare.scale_osd);
        assert!(!bare.desktop_commands);
        assert!(!bare.external_drag_hud);
        assert!(!bare.cross_window_docking);
        assert!(!bare.platform_file_drop);
        assert!(!bare.platform_a11y);
        assert!(!bare.default_window_icon);
        assert!(!bare.desktop_startup_warmup);
        assert!(bare.allow_headless_routing);
        assert_eq!(bare.control_plane_policy, ControlPlanePolicy::Auto);
    }

    #[test]
    fn host_capabilities_supports_per_field_explicit_overrides() {
        let customized = HostCapabilities::from_profile(HostProfile::BareSurface)
            .with_devtools(true)
            .with_perf_overlay(true)
            .with_text_context_menu_fallback(true)
            .with_scale_osd(true)
            .with_desktop_commands(true)
            .with_external_drag_hud(true)
            .with_cross_window_docking(true)
            .with_platform_file_drop(true)
            .with_platform_a11y(true)
            .with_default_window_icon(true)
            .with_desktop_startup_warmup(true)
            .with_allow_headless_routing(false)
            .with_control_plane_policy(ControlPlanePolicy::Disabled);

        assert_eq!(customized.profile, HostProfile::BareSurface);
        assert!(customized.devtools);
        assert!(customized.perf_overlay);
        assert!(customized.text_context_menu_fallback);
        assert!(customized.scale_osd);
        assert!(customized.desktop_commands);
        assert!(customized.external_drag_hud);
        assert!(customized.cross_window_docking);
        assert!(customized.platform_file_drop);
        assert!(customized.platform_a11y);
        assert!(customized.default_window_icon);
        assert!(customized.desktop_startup_warmup);
        assert!(!customized.allow_headless_routing);
        assert_eq!(
            customized.control_plane_policy,
            ControlPlanePolicy::Disabled
        );

        let devtools_only = HostCapabilities {
            devtools: true,
            ..HostCapabilities::bare_surface()
        };
        assert!(devtools_only.devtools);
        assert!(!devtools_only.scale_osd);
        assert!(!devtools_only.desktop_commands);
        assert!(!devtools_only.text_context_menu_fallback);
        assert!(devtools_only.allow_headless_routing);
    }

    #[test]
    fn app_runtime_exposes_readonly_host_capabilities() {
        let caps = HostCapabilities::bare_surface()
            .with_devtools(true)
            .with_control_plane_policy(ControlPlanePolicy::Disabled);
        let runtime = AppRuntime::with_host_capabilities(
            MinimalProbeApp,
            unbound_math::Vec2::new(1280.0, 720.0),
            caps,
        );
        assert_eq!(runtime.host_profile(), HostProfile::BareSurface);
        assert_eq!(*runtime.host_capabilities(), caps);
        assert!(runtime.host_capabilities().devtools);
        assert!(!runtime.host_capabilities().scale_osd);
    }

    #[test]
    fn control_plane_policy_and_kill_switch_precedence_matrix() {
        let empty_args: Vec<String> = vec!["host-app".to_owned()];
        let ctl_args: Vec<String> = vec!["host-app".to_owned(), "--ctl".to_owned()];
        let no_ctl_args: Vec<String> = vec!["host-app".to_owned(), "--no-ctl".to_owned()];

        let windowed = LaunchOptions::default();
        let windowed_ctl = LaunchOptions {
            ctl: true,
            ..LaunchOptions::default()
        };
        let headless_ui = LaunchOptions {
            mode: LaunchMode::HeadlessUi,
            ..LaunchOptions::default()
        };
        let headless_smoke = LaunchOptions {
            mode: LaunchMode::HeadlessSmoke,
            ..LaunchOptions::default()
        };

        for profile in [HostProfile::DesktopApp, HostProfile::BareSurface] {
            let caps = HostCapabilities::from_profile(profile);
            assert!(caps.effective_headless_routing(headless_ui));
            assert!(!caps.effective_headless_routing(windowed));

            assert!(!caps.resolve_control_plane_enabled(false, windowed, &empty_args, None, None));
            assert!(caps.resolve_control_plane_enabled(true, windowed, &empty_args, None, None));
            assert!(!caps.resolve_control_plane_enabled(true, windowed, &no_ctl_args, None, None));
            assert!(caps.resolve_control_plane_enabled(false, windowed, &ctl_args, None, None));
            assert!(caps.resolve_control_plane_enabled(
                false,
                windowed_ctl,
                &empty_args,
                None,
                None
            ));
            assert!(caps.resolve_control_plane_enabled(
                false,
                headless_ui,
                &empty_args,
                None,
                None
            ));
            assert!(caps.resolve_control_plane_enabled(
                false,
                headless_smoke,
                &empty_args,
                None,
                None
            ));
        }

        let no_headless = HostCapabilities::bare_surface().with_allow_headless_routing(false);
        assert!(!no_headless.effective_headless_routing(headless_ui));
        assert!(!no_headless.resolve_control_plane_enabled(
            false,
            headless_ui,
            &empty_args,
            None,
            None
        ));

        for allow_headless in [false, true] {
            let disabled = HostCapabilities::bare_surface()
                .with_allow_headless_routing(allow_headless)
                .with_control_plane_policy(ControlPlanePolicy::Disabled);
            for is_debug in [false, true] {
                for launch in [windowed, windowed_ctl, headless_ui, headless_smoke] {
                    assert!(!disabled.resolve_control_plane_enabled(
                        is_debug,
                        launch,
                        &ctl_args,
                        Some("1"),
                        Some("1"),
                    ));
                    assert!(!disabled.resolve_control_plane_enabled(
                        is_debug,
                        launch,
                        &ctl_args,
                        Some("on"),
                        Some("true"),
                    ));
                }
            }
        }

        for policy in [
            ControlPlanePolicy::Auto,
            ControlPlanePolicy::Enabled,
            ControlPlanePolicy::Disabled,
        ] {
            let caps = HostCapabilities::bare_surface().with_control_plane_policy(policy);
            for off_val in ["off", "0", "false", "OFF", " False "] {
                for launch in [windowed, windowed_ctl, headless_ui] {
                    assert!(!caps.resolve_control_plane_enabled(
                        true,
                        launch,
                        &ctl_args,
                        Some(off_val),
                        Some("1"),
                    ));
                    assert!(!caps.resolve_control_plane_enabled(
                        true,
                        launch,
                        &ctl_args,
                        Some("1"),
                        Some(off_val),
                    ));
                }
            }
        }
    }

    #[test]
    fn apply_to_window_config_preserves_decorations_and_monotonically_converges_primitives() {
        let decorated = unbound_platform::WindowConfig {
            decorations: true,
            enable_file_drop: true,
            enable_a11y: true,
            ..unbound_platform::WindowConfig::default()
        };
        let bare = HostCapabilities::bare_surface().apply_to_window_config(decorated.clone());
        assert!(bare.decorations);
        assert!(!bare.enable_file_drop);
        assert!(!bare.enable_a11y);

        let desktop = HostCapabilities::desktop_app().apply_to_window_config(decorated);
        assert!(desktop.decorations);
        assert!(desktop.enable_file_drop);
        assert!(desktop.enable_a11y);

        let opted_out = unbound_platform::WindowConfig {
            decorations: false,
            enable_file_drop: false,
            enable_a11y: false,
            ..unbound_platform::WindowConfig::default()
        };
        let desktop_opted_out = HostCapabilities::desktop_app().apply_to_window_config(opted_out);
        assert!(!desktop_opted_out.decorations);
        assert!(!desktop_opted_out.enable_file_drop);
        assert!(!desktop_opted_out.enable_a11y);
    }
}
