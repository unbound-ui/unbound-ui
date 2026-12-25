//! 跨子系统唯一的宿主能力事实源与两态命名预设。
//!
//! 本模块不依赖 `control-plane` feature，也不包含任何上层业务或游戏引擎术语；
//! 所有运行时子系统（输入仲裁、调试工具、性能浮层、右键兜底、缩放 OSD、外部拖拽 HUD、
//! 跨窗停靠以及运行器控制面装配）均应以 [`HostCapabilities`] 作为唯一事实源。

use crate::control_plane_types::{
    ControlPlanePolicy, is_kill_switch_active, resolve_effective_enabled,
};
use crate::launch::LaunchOptions;

/// 宿主形态两态命名预设。
///
/// 本枚举刻意不实现 [`Default`]，强制调用方在编译期显式声明宿主形态，
/// 杜绝因遗漏配置而静默退化为桌面应用外壳。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HostProfile {
    /// 桌面应用宿主：启用完整桌面壳交互、调试工具、快捷键命令组、缩放 OSD、
    /// 普通文本右键兜底、外部拖拽 HUD、跨窗停靠以及平台拖放与无障碍默认装配。
    DesktopApp,
    /// 裸表面宿主：默认实现零桌面壳行为泄漏（关闭所有桌面壳能力），
    /// 同时保留 `allow_headless_routing = true` 与 [`ControlPlanePolicy::Auto`]。
    BareSurface,
}

impl HostProfile {
    /// 基于当前宿主预设构造对应的 [`HostCapabilities`] 能力矩阵。
    #[must_use]
    pub const fn capabilities(self) -> HostCapabilities {
        HostCapabilities::from_profile(self)
    }

    /// 判断当前预设是否为桌面应用宿主。
    #[must_use]
    pub const fn is_desktop_app(self) -> bool {
        matches!(self, Self::DesktopApp)
    }

    /// 判断当前预设是否为裸表面宿主。
    #[must_use]
    pub const fn is_bare_surface(self) -> bool {
        matches!(self, Self::BareSurface)
    }
}

/// 跨子系统唯一的宿主能力结构体。
///
/// 可通过 [`HostCapabilities::from_profile`]、[`HostCapabilities::desktop_app`] 或
/// [`HostCapabilities::bare_surface`] 一键构造，再通过链式 `with_*` 方法或结构体更新语法
/// 按字段显式覆写。本结构体刻意不实现 [`Default`]，避免隐式退化为桌面应用预设。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostCapabilities {
    /// 构造该能力集所对应的宿主形态预设。
    pub profile: HostProfile,
    /// 是否启用内置 DevTools 调试能力（含 UI 3D 爆炸视图总门控）。
    pub devtools: bool,
    /// 是否启用统一性能浮层能力。
    pub perf_overlay: bool,
    /// 是否启用全局普通只读文本的内置右键复制兜底菜单。
    pub text_context_menu_fallback: bool,
    /// 是否启用运行时托管缩放 OSD、`Ctrl+滚轮` 缩放与 `VIEW_ZOOM_*` 快捷缩放。
    pub scale_osd: bool,
    /// 是否注册桌面外壳全局命令组（含 `F6` 地标焦点、`Ctrl+F`、`Ctrl+Shift+P`、`Ctrl+K, Ctrl+S` 等）。
    pub desktop_commands: bool,
    /// 是否启用外部文件拖拽托管 HUD（与平台层文件拖放注册独立解耦）。
    pub external_drag_hud: bool,
    /// 是否启用跨窗停靠与标签页拖出协调器。
    pub cross_window_docking: bool,
    /// 是否在平台窗口初始化时注册操作系统级文件拖放接收。
    pub platform_file_drop: bool,
    /// 是否在平台窗口初始化时装配操作系统无障碍桥接。
    pub platform_a11y: bool,
    /// 当调用方未显式提供窗口图标时，是否注入框架默认窗口图标。
    pub default_window_icon: bool,
    /// 是否执行桌面应用专属的启动预热流程。
    pub desktop_startup_warmup: bool,
    /// 是否允许通过无头启动参数或环境变量自动分流到无头宿主（默认 `true`）。
    pub allow_headless_routing: bool,
    /// 控制面网关启用策略（默认 [`ControlPlanePolicy::Auto`]）。
    pub control_plane_policy: ControlPlanePolicy,
}

impl From<HostProfile> for HostCapabilities {
    fn from(profile: HostProfile) -> Self {
        Self::from_profile(profile)
    }
}

impl HostCapabilities {
    /// 根据 [`HostProfile`] 两态预设一键生成对应的宿主能力矩阵。
    #[must_use]
    pub const fn from_profile(profile: HostProfile) -> Self {
        match profile {
            HostProfile::DesktopApp => Self::desktop_app(),
            HostProfile::BareSurface => Self::bare_surface(),
        }
    }

    /// 构造完整桌面应用宿主预设能力集。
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

    /// 构造裸表面宿主预设能力集（零桌面壳泄漏基线）。
    ///
    /// 默认关闭全部桌面壳能力与平台文件拖放/无障碍默认装配，
    /// 同时保留 `allow_headless_routing = true` 与 [`ControlPlanePolicy::Auto`]，
    /// 保证无头自动化回归开箱即用且 Release 常规启动零监听零开销。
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

    /// 返回当前能力集的宿主预设标识。
    #[must_use]
    pub const fn profile(&self) -> HostProfile {
        self.profile
    }

    /// 判断当前能力集是否源自 [`HostProfile::DesktopApp`]。
    #[must_use]
    pub const fn is_desktop_app(&self) -> bool {
        self.profile.is_desktop_app()
    }

    /// 判断当前能力集是否源自 [`HostProfile::BareSurface`]。
    #[must_use]
    pub const fn is_bare_surface(&self) -> bool {
        self.profile.is_bare_surface()
    }

    /// 按字段覆写是否启用内置 DevTools。
    #[must_use]
    pub const fn with_devtools(mut self, enabled: bool) -> Self {
        self.devtools = enabled;
        self
    }

    /// 按字段覆写是否启用统一性能浮层。
    #[must_use]
    pub const fn with_perf_overlay(mut self, enabled: bool) -> Self {
        self.perf_overlay = enabled;
        self
    }

    /// 按字段覆写是否启用全局普通只读文本右键复制兜底。
    #[must_use]
    pub const fn with_text_context_menu_fallback(mut self, enabled: bool) -> Self {
        self.text_context_menu_fallback = enabled;
        self
    }

    /// 按字段覆写是否启用缩放 OSD 与 `Ctrl+滚轮` 缩放。
    #[must_use]
    pub const fn with_scale_osd(mut self, enabled: bool) -> Self {
        self.scale_osd = enabled;
        self
    }

    /// 按字段覆写是否注册桌面外壳全局命令组。
    #[must_use]
    pub const fn with_desktop_commands(mut self, enabled: bool) -> Self {
        self.desktop_commands = enabled;
        self
    }

    /// 按字段覆写是否启用外部文件拖拽托管 HUD。
    #[must_use]
    pub const fn with_external_drag_hud(mut self, enabled: bool) -> Self {
        self.external_drag_hud = enabled;
        self
    }

    /// 按字段覆写是否启用跨窗停靠协调器。
    #[must_use]
    pub const fn with_cross_window_docking(mut self, enabled: bool) -> Self {
        self.cross_window_docking = enabled;
        self
    }

    /// 按字段覆写是否允许平台层注册操作系统级文件拖放接收。
    #[must_use]
    pub const fn with_platform_file_drop(mut self, enabled: bool) -> Self {
        self.platform_file_drop = enabled;
        self
    }

    /// 按字段覆写是否允许平台层装配无障碍桥接。
    #[must_use]
    pub const fn with_platform_a11y(mut self, enabled: bool) -> Self {
        self.platform_a11y = enabled;
        self
    }

    /// 按字段覆写是否在未提供自定义图标时注入框架默认窗口图标。
    #[must_use]
    pub const fn with_default_window_icon(mut self, enabled: bool) -> Self {
        self.default_window_icon = enabled;
        self
    }

    /// 按字段覆写是否执行桌面专属启动预热。
    #[must_use]
    pub const fn with_desktop_startup_warmup(mut self, enabled: bool) -> Self {
        self.desktop_startup_warmup = enabled;
        self
    }

    /// 按字段覆写是否允许无头启动自动分流。
    #[must_use]
    pub const fn with_allow_headless_routing(mut self, allow: bool) -> Self {
        self.allow_headless_routing = allow;
        self
    }

    /// 按字段覆写控制面网关启用策略。
    #[must_use]
    pub const fn with_control_plane_policy(mut self, policy: ControlPlanePolicy) -> Self {
        self.control_plane_policy = policy;
        self
    }

    /// 将宿主能力收敛到原生窗口配置 [`WindowConfig`]，同时完整保留调用方 `decorations` 设置。
    ///
    /// - 绝不覆写 `config.decorations`；
    /// - `enable_file_drop` 与 `enable_a11y` 按单调合取（`config.xxx && self.xxx`）收敛，
    ///   使调用方显式关闭或宿主能力禁用时均生效。
    #[must_use]
    pub fn apply_to_window_config(
        &self,
        mut config: unbound_platform::WindowConfig,
    ) -> unbound_platform::WindowConfig {
        config.enable_file_drop = config.enable_file_drop && self.platform_file_drop;
        config.enable_a11y = config.enable_a11y && self.platform_a11y;
        config
    }

    /// 纯函数判定本次启动是否应执行无头自动分流。
    ///
    /// 仅当 `allow_headless_routing == true` 且启动选项显式请求无头模式时返回 `true`。
    #[must_use]
    pub const fn effective_headless_routing(&self, launch: LaunchOptions) -> bool {
        self.allow_headless_routing && launch.is_headless()
    }

    /// 纯函数判定在当前宿主能力、启动选项、编译模式与环境变量下，控制面最终是否应启用。
    ///
    /// 优先级从高到低严格遵循：
    /// 1. 用户级环境变量 Kill Switch（`UNBOUND_CONTROL_PLANE=off|0|false` 或 `UNBOUND_CTL=0|false|off`）无条件关闭；
    /// 2. [`ControlPlanePolicy::Disabled`] 严格生效，禁止被 `--headless`、`--ctl`、Debug 模式或正向环境变量静默覆写；
    /// 3. [`ControlPlanePolicy::Enabled`] 直接开启；
    /// 4. [`ControlPlanePolicy::Auto`] 在命中有效无头分流（`allow_headless_routing && launch.is_headless()`）、
    ///    `--ctl` / `launch.ctl`、`UNBOUND_CONTROL_PLANE=1|on|true`、`UNBOUND_CTL=1|true` 或 Debug 模式下开启，
    ///    在 Release 常规启动下默认关闭（零监听零开销）。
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
        // 裸表面零桌面泄漏基线断言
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
        // 保留无头自动分流与 Auto 控制面策略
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

        // 结构体更新语法覆写单字段不污染其他零泄漏字段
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

        // 1. BareSurface & DesktopApp 默认 Auto：Release 常规启动零监听，Debug 或 --ctl 或 --headless 按需拉起
        for profile in [HostProfile::DesktopApp, HostProfile::BareSurface] {
            let caps = HostCapabilities::from_profile(profile);
            assert!(caps.effective_headless_routing(headless_ui));
            assert!(!caps.effective_headless_routing(windowed));

            // Release 常规启动：零监听零开销
            assert!(!caps.resolve_control_plane_enabled(false, windowed, &empty_args, None, None));
            // Debug 常规启动：自动拉起
            assert!(caps.resolve_control_plane_enabled(true, windowed, &empty_args, None, None));
            // Debug + --no-ctl：显式关闭
            assert!(!caps.resolve_control_plane_enabled(true, windowed, &no_ctl_args, None, None));
            // Release + --ctl 或 launch.ctl：按需拉起
            assert!(caps.resolve_control_plane_enabled(false, windowed, &ctl_args, None, None));
            assert!(caps.resolve_control_plane_enabled(
                false,
                windowed_ctl,
                &empty_args,
                None,
                None
            ));
            // Release + --headless：因 allow_headless_routing=true 而自动拉起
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

        // 2. allow_headless_routing = false 阻止无头分流拉起控制面
        let no_headless = HostCapabilities::bare_surface().with_allow_headless_routing(false);
        assert!(!no_headless.effective_headless_routing(headless_ui));
        assert!(!no_headless.resolve_control_plane_enabled(
            false,
            headless_ui,
            &empty_args,
            None,
            None
        ));

        // 3. ControlPlanePolicy::Disabled 绝不被启动参数、无头模式、Debug 或正向环境变量静默覆写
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

        // 4. 环境变量 Kill Switch 保持最高优先级，压过 Enabled、Auto、Debug、--ctl 与 --headless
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
