//! 框架统一启动模式解析与保留参数剥离（ADR-0082）。
//!
//! 本模块提供无副作用的进程启动探测能力，使运行器（`run_multi_window_with_config`、
//! `run_windowed_with_hooks`、`unbound_ui::run_app`）、崩溃处理（`crash`）以及上层业务 CLI
//! 能够基于同一套「CLI 优先于环境变量」契约统一裁决窗口化与无头模式，并自动剥离框架保留旗标。

/// 框架统一启动模式（ADR-0082）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LaunchMode {
    /// 常规桌面窗口模式（默认值）。
    #[default]
    Windowed,
    /// 完整无头 UI 宿主模式（`--headless` / `--headless=ui` 或 `UNBOUND_HEADLESS=1|true|ui`）。
    HeadlessUi,
    /// 纯服务无头宿主模式（`--headless=service` 或 `UNBOUND_HEADLESS=service`），仅托管控制面网关。
    HeadlessService,
    /// 无头冒烟自检模式（`--headless-smoke`），推进固定帧数并验证基础不变量后以退出码 0 退出。
    HeadlessSmoke,
}

impl LaunchMode {
    /// 判断当前启动模式是否属于任意无头模式。
    #[must_use]
    pub const fn is_headless(self) -> bool {
        !matches!(self, Self::Windowed)
    }
}

/// 从命令行参数与环境变量解析得到的框架启动选项（ADR-0082）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LaunchOptions {
    /// 生效的启动模式。
    pub mode: LaunchMode,
    /// 是否显式请求离屏 Vulkan 渲染（`--offscreen` 或 `UNBOUND_OFFSCREEN=1|true`）。
    pub offscreen: bool,
    /// 可选无头视口尺寸覆写（`--headless-size <WxH>` 或 `UNBOUND_HEADLESS_SIZE=<WxH>`）。
    pub headless_size: Option<(u32, u32)>,
    /// 是否显式请求启用控制面（`--ctl` 或 `UNBOUND_CTL=1|true`）。
    pub ctl: bool,
    /// 是否关闭控制面本地鉴权（`--ctl-no-auth` 或 `UNBOUND_CTL_NO_AUTH=1|true`）。
    pub ctl_no_auth: bool,
    /// 是否额外开启回环 HTTP 控制面监听（`--ctl-http` 或 `UNBOUND_CTL_HTTP=1|true`）。
    pub ctl_http: bool,
    /// 是否允许控制面测试注入端点（`--ctl-test-injectors` 或 `UNBOUND_CTL_TEST_INJECTORS=1|true`）。
    pub ctl_test_injectors: bool,
}

impl LaunchOptions {
    /// 判断当前是否请求了任意无头启动模式。
    #[must_use]
    pub const fn is_headless(&self) -> bool {
        self.mode.is_headless()
    }

    /// 判断当前是否请求了无头冒烟自检模式（`--headless-smoke`）。
    #[must_use]
    pub const fn is_smoke(&self) -> bool {
        matches!(self.mode, LaunchMode::HeadlessSmoke)
    }

    /// 判断当前是否请求了纯服务无头宿主模式（`--headless=service`）。
    #[must_use]
    pub const fn is_service(&self) -> bool {
        matches!(self.mode, LaunchMode::HeadlessService)
    }

    /// 解析最终生效的无头视口尺寸：若显式指定 `--headless-size` / `UNBOUND_HEADLESS_SIZE` 则优先采用，
    /// 否则继承应用主窗口默认尺寸（保底至少 `1x1`）。
    #[must_use]
    pub fn resolve_viewport(&self, fallback_w: u32, fallback_h: u32) -> (u32, u32) {
        match self.headless_size {
            Some((w, h)) => (w.max(1), h.max(1)),
            None => (fallback_w.max(1), fallback_h.max(1)),
        }
    }
}

/// 判定环境变量字符串是否代表真值（`1` 或大小写不敏感的 `true`）。
fn is_truthy_env(val: &str) -> bool {
    let trimmed = val.trim();
    trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
}

/// 解析 `<WxH>` 尺寸字符串（支持小写 `x` 与大写 `X`，宽高均须大于 0）。
fn parse_viewport_size(raw: &str) -> Option<(u32, u32)> {
    let trimmed = raw.trim();
    let (w_str, h_str) = trimmed.split_once(['x', 'X'])?;
    let w = w_str.trim().parse::<u32>().ok()?;
    let h = h_str.trim().parse::<u32>().ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    Some((w, h))
}

/// 解析 `UNBOUND_HEADLESS` 环境变量取值。
fn parse_headless_env(raw: &str) -> Option<LaunchMode> {
    let trimmed = raw.trim();
    if trimmed == "1"
        || trimmed.eq_ignore_ascii_case("true")
        || trimmed.eq_ignore_ascii_case("ui")
    {
        Some(LaunchMode::HeadlessUi)
    } else if trimmed.eq_ignore_ascii_case("service") {
        Some(LaunchMode::HeadlessService)
    } else if trimmed == "0" || trimmed.eq_ignore_ascii_case("false") {
        Some(LaunchMode::Windowed)
    } else {
        None
    }
}

/// 纯函数：依据命令行参数与环境变量查找闭包解析 [`LaunchOptions`]（CLI 优先于环境变量）。
///
/// 遇到 `--` 透传分隔符后停止解析后续参数，保留给应用自身消费。
#[must_use]
pub fn parse_launch_options_from<I, S, F>(args: I, mut env_lookup: F) -> LaunchOptions
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
    F: FnMut(&str) -> Option<String>,
{
    let mut opts = LaunchOptions::default();

    // 1. 先加载环境变量作为基准默认值。
    if let Some(val) = env_lookup("UNBOUND_HEADLESS")
        && let Some(mode) = parse_headless_env(&val)
    {
        opts.mode = mode;
    }
    if let Some(val) = env_lookup("UNBOUND_OFFSCREEN")
        && is_truthy_env(&val)
    {
        opts.offscreen = true;
    }
    if let Some(val) = env_lookup("UNBOUND_HEADLESS_SIZE")
        && let Some(size) = parse_viewport_size(&val)
    {
        opts.headless_size = Some(size);
    }
    if let Some(val) = env_lookup("UNBOUND_CTL")
        && is_truthy_env(&val)
    {
        opts.ctl = true;
    }
    if let Some(val) = env_lookup("UNBOUND_CTL_NO_AUTH")
        && is_truthy_env(&val)
    {
        opts.ctl_no_auth = true;
    }
    if let Some(val) = env_lookup("UNBOUND_CTL_HTTP")
        && is_truthy_env(&val)
    {
        opts.ctl_http = true;
    }
    if let Some(val) = env_lookup("UNBOUND_CTL_TEST_INJECTORS")
        && is_truthy_env(&val)
    {
        opts.ctl_test_injectors = true;
    }

    // 2. 再按顺序应用命令行参数，CLI 严格覆盖环境变量。
    let mut iter = args.into_iter().peekable();
    while let Some(raw_arg) = iter.next() {
        let arg = raw_arg.as_ref();
        if arg == "--" {
            break;
        }
        if arg == "--headless" {
            opts.mode = LaunchMode::HeadlessUi;
        } else if let Some(val) = arg.strip_prefix("--headless=") {
            if val.eq_ignore_ascii_case("ui") {
                opts.mode = LaunchMode::HeadlessUi;
            } else if val.eq_ignore_ascii_case("service") {
                opts.mode = LaunchMode::HeadlessService;
            }
        } else if arg == "--headless-smoke" {
            opts.mode = LaunchMode::HeadlessSmoke;
        } else if arg == "--offscreen" {
            opts.offscreen = true;
        } else if arg == "--headless-size" {
            if let Some(next) = iter.peek()
                && !next.as_ref().starts_with('-')
                && let Some(val) = iter.next()
                && let Some(size) = parse_viewport_size(val.as_ref())
            {
                opts.headless_size = Some(size);
            }
        } else if let Some(val) = arg.strip_prefix("--headless-size=") {
            if let Some(size) = parse_viewport_size(val) {
                opts.headless_size = Some(size);
            }
        } else if arg == "--ctl" {
            opts.ctl = true;
        } else if arg == "--ctl-no-auth" {
            opts.ctl_no_auth = true;
        } else if arg == "--ctl-http" {
            opts.ctl_http = true;
        } else if arg == "--ctl-test-injectors" {
            opts.ctl_test_injectors = true;
        }
    }

    opts
}

/// 判定单个参数是否为框架保留的无值布尔/等号形式旗标。
fn is_standalone_framework_flag(arg: &str) -> bool {
    if matches!(
        arg,
        "--headless"
            | "--headless-smoke"
            | "--offscreen"
            | "--ctl"
            | "--ctl-no-auth"
            | "--ctl-http"
            | "--ctl-test-injectors"
    ) {
        return true;
    }
    if let Some(val) = arg.strip_prefix("--headless=") {
        return val.eq_ignore_ascii_case("ui") || val.eq_ignore_ascii_case("service");
    }
    arg.starts_with("--headless-size=")
}

/// 纯函数：从参数序列中剥离全部框架保留启动旗标（含 `--headless-size` 后跟的值），
/// 保留 `argv[0]`（若传入完整参数序列）及所有业务参数。
///
/// 遇到 `--` 透传分隔符后，原样保留 `--` 及后续全部参数。
#[must_use]
pub fn strip_framework_args<I, S>(args: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = Vec::new();
    let mut iter = args.into_iter().peekable();
    let mut passthrough = false;

    while let Some(raw_arg) = iter.next() {
        let arg = raw_arg.as_ref();
        if passthrough {
            out.push(arg.to_owned());
            continue;
        }
        if arg == "--" {
            passthrough = true;
            out.push(arg.to_owned());
            continue;
        }
        if arg == "--headless-size" {
            // 仅当紧随其后的参数不以 `-` 开头时作为尺寸值一并剥离。
            if let Some(next) = iter.peek()
                && !next.as_ref().starts_with('-')
            {
                let _ = iter.next();
            }
            continue;
        }
        if is_standalone_framework_flag(arg) {
            continue;
        }
        out.push(arg.to_owned());
    }

    out
}

/// 读取当前进程的框架启动选项（综合 `std::env::args()` 与 `UNBOUND_*` 环境变量）。
#[must_use]
pub fn launch_options() -> LaunchOptions {
    parse_launch_options_from(std::env::args().skip(1), |key| std::env::var(key).ok())
}

/// 进程级快捷探测：判断当前是否以任意无头模式启动（`HeadlessUi` / `HeadlessService` / `HeadlessSmoke`）。
#[must_use]
pub fn is_headless_requested() -> bool {
    launch_options().is_headless()
}

/// 返回剥离全部框架保留旗标后的进程命令行参数（保留 `argv[0]`），供上层业务 CLI 解析器直接消费。
#[must_use]
pub fn app_args() -> Vec<String> {
    strip_framework_args(std::env::args())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn parse_with_env(args: &[&str], env: &[(&str, &str)]) -> LaunchOptions {
        let map: HashMap<&str, String> = env
            .iter()
            .map(|(k, v)| (*k, (*v).to_owned()))
            .collect();
        parse_launch_options_from(args.iter().copied(), |k| map.get(k).cloned())
    }

    #[test]
    fn default_launch_options_is_windowed() {
        let opts = parse_with_env(&[], &[]);
        assert_eq!(opts.mode, LaunchMode::Windowed);
        assert!(!opts.is_headless());
        assert!(!opts.is_smoke());
        assert!(!opts.is_service());
        assert!(!opts.offscreen);
        assert_eq!(opts.headless_size, None);
        assert!(!opts.ctl);
        assert!(!opts.ctl_no_auth);
        assert!(!opts.ctl_http);
        assert!(!opts.ctl_test_injectors);
    }

    #[test]
    fn cli_headless_variants_and_flags_parse_correctly() {
        let ui = parse_with_env(&["--headless"], &[]);
        assert_eq!(ui.mode, LaunchMode::HeadlessUi);
        assert!(ui.is_headless());

        let ui_eq = parse_with_env(&["--headless=ui"], &[]);
        assert_eq!(ui_eq.mode, LaunchMode::HeadlessUi);

        let service = parse_with_env(&["--headless=service"], &[]);
        assert_eq!(service.mode, LaunchMode::HeadlessService);
        assert!(service.is_headless());
        assert!(service.is_service());

        let smoke = parse_with_env(&["--headless-smoke"], &[]);
        assert_eq!(smoke.mode, LaunchMode::HeadlessSmoke);
        assert!(smoke.is_headless());
        assert!(smoke.is_smoke());

        let full = parse_with_env(
            &[
                "--headless",
                "--offscreen",
                "--headless-size",
                "1280x800",
                "--ctl",
                "--ctl-no-auth",
                "--ctl-http",
                "--ctl-test-injectors",
            ],
            &[],
        );
        assert_eq!(full.mode, LaunchMode::HeadlessUi);
        assert!(full.offscreen);
        assert_eq!(full.headless_size, Some((1280, 800)));
        assert!(full.ctl);
        assert!(full.ctl_no_auth);
        assert!(full.ctl_http);
        assert!(full.ctl_test_injectors);
    }

    #[test]
    fn env_vars_parse_all_supported_values() {
        assert_eq!(
            parse_with_env(&[], &[("UNBOUND_HEADLESS", "1")]).mode,
            LaunchMode::HeadlessUi
        );
        assert_eq!(
            parse_with_env(&[], &[("UNBOUND_HEADLESS", "true")]).mode,
            LaunchMode::HeadlessUi
        );
        assert_eq!(
            parse_with_env(&[], &[("UNBOUND_HEADLESS", "UI")]).mode,
            LaunchMode::HeadlessUi
        );
        assert_eq!(
            parse_with_env(&[], &[("UNBOUND_HEADLESS", "service")]).mode,
            LaunchMode::HeadlessService
        );
        assert_eq!(
            parse_with_env(&[], &[("UNBOUND_HEADLESS", "0")]).mode,
            LaunchMode::Windowed
        );

        let env_full = parse_with_env(
            &[],
            &[
                ("UNBOUND_HEADLESS", "ui"),
                ("UNBOUND_OFFSCREEN", "true"),
                ("UNBOUND_HEADLESS_SIZE", "1920X1080"),
                ("UNBOUND_CTL", "1"),
                ("UNBOUND_CTL_NO_AUTH", "true"),
                ("UNBOUND_CTL_HTTP", "1"),
                ("UNBOUND_CTL_TEST_INJECTORS", "true"),
            ],
        );
        assert_eq!(env_full.mode, LaunchMode::HeadlessUi);
        assert!(env_full.offscreen);
        assert_eq!(env_full.headless_size, Some((1920, 1080)));
        assert!(env_full.ctl);
        assert!(env_full.ctl_no_auth);
        assert!(env_full.ctl_http);
        assert!(env_full.ctl_test_injectors);
    }

    #[test]
    fn cli_takes_precedence_over_env() {
        let opts = parse_with_env(
            &["--headless=service", "--headless-size=800X600"],
            &[
                ("UNBOUND_HEADLESS", "ui"),
                ("UNBOUND_HEADLESS_SIZE", "1280x800"),
            ],
        );
        assert_eq!(opts.mode, LaunchMode::HeadlessService);
        assert_eq!(opts.headless_size, Some((800, 600)));

        let smoke_override =
            parse_with_env(&["--headless-smoke"], &[("UNBOUND_HEADLESS", "service")]);
        assert_eq!(smoke_override.mode, LaunchMode::HeadlessSmoke);
    }

    #[test]
    fn invalid_or_zero_headless_size_is_ignored() {
        assert_eq!(
            parse_with_env(&["--headless-size", "0x800"], &[]).headless_size,
            None
        );
        assert_eq!(
            parse_with_env(&["--headless-size=1280x0"], &[]).headless_size,
            None
        );
        assert_eq!(
            parse_with_env(&["--headless-size=invalid"], &[]).headless_size,
            None
        );
    }

    #[test]
    fn resolve_viewport_prefers_override_and_clamps_minimum() {
        let default_opts = LaunchOptions::default();
        assert_eq!(default_opts.resolve_viewport(1440, 900), (1440, 900));
        assert_eq!(default_opts.resolve_viewport(0, 0), (1, 1));

        let sized_opts = parse_with_env(&["--headless-size=1024x768"], &[]);
        assert_eq!(sized_opts.resolve_viewport(1440, 900), (1024, 768));
    }

    #[test]
    fn strip_framework_args_preserves_argv0_and_app_flags() {
        let stripped = strip_framework_args([
            "showcase",
            "--headless",
            "--offscreen",
            "--headless-size",
            "1280x800",
            "--page",
            "Buttons",
            "--ctl",
            "--ctl-no-auth",
            "--ctl-http",
            "--ctl-test-injectors",
            "--demo",
            "workbench",
        ]);
        assert_eq!(
            stripped,
            vec!["showcase", "--page", "Buttons", "--demo", "workbench"]
        );
    }

    #[test]
    fn strip_framework_args_handles_equals_and_passthrough_separator() {
        let stripped = strip_framework_args([
            "my-app",
            "--headless=service",
            "--headless-size=640x480",
            "--headless-smoke",
            "--custom",
            "--",
            "--headless",
            "--ctl",
        ]);
        assert_eq!(
            stripped,
            vec!["my-app", "--custom", "--", "--headless", "--ctl"]
        );
    }

    #[test]
    fn strip_framework_args_does_not_swallow_following_flag_when_size_value_missing() {
        let stripped = strip_framework_args(["showcase", "--headless-size", "--page", "Home"]);
        assert_eq!(stripped, vec!["showcase", "--page", "Home"]);
    }

    #[test]
    fn strip_framework_args_does_not_swallow_following_short_flag_when_size_value_missing() {
        let stripped = strip_framework_args(["app", "--headless-size", "-h"]);
        assert_eq!(stripped, vec!["app", "-h"]);
        let parsed = parse_with_env(&["--headless-size", "-h"], &[]);
        assert_eq!(parsed.headless_size, None);
    }
}
