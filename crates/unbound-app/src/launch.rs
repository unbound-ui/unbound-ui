#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LaunchMode {
    #[default]
    Windowed,
    HeadlessUi,
    HeadlessService,
    HeadlessSmoke,
}

impl LaunchMode {
    #[must_use]
    pub const fn is_headless(self) -> bool {
        !matches!(self, Self::Windowed)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LaunchOptions {
    pub mode: LaunchMode,
    pub offscreen: bool,
    pub headless_size: Option<(u32, u32)>,
    pub ctl: bool,
    pub ctl_no_auth: bool,
    pub ctl_http: bool,
    pub ctl_test_injectors: bool,
}

impl LaunchOptions {
    #[must_use]
    pub const fn is_headless(&self) -> bool {
        self.mode.is_headless()
    }

    #[must_use]
    pub const fn is_smoke(&self) -> bool {
        matches!(self.mode, LaunchMode::HeadlessSmoke)
    }

    #[must_use]
    pub const fn is_service(&self) -> bool {
        matches!(self.mode, LaunchMode::HeadlessService)
    }

    #[must_use]
    pub fn resolve_viewport(&self, fallback_w: u32, fallback_h: u32) -> (u32, u32) {
        match self.headless_size {
            Some((w, h)) => (w.max(1), h.max(1)),
            None => (fallback_w.max(1), fallback_h.max(1)),
        }
    }
}

fn is_truthy_env(val: &str) -> bool {
    let trimmed = val.trim();
    trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
}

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

fn parse_headless_env(raw: &str) -> Option<LaunchMode> {
    let trimmed = raw.trim();
    if trimmed == "1" || trimmed.eq_ignore_ascii_case("true") || trimmed.eq_ignore_ascii_case("ui")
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

#[must_use]
pub fn parse_launch_options_from<I, S, F>(args: I, mut env_lookup: F) -> LaunchOptions
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
    F: FnMut(&str) -> Option<String>,
{
    let mut opts = LaunchOptions::default();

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

#[must_use]
pub fn launch_options() -> LaunchOptions {
    parse_launch_options_from(std::env::args().skip(1), |key| std::env::var(key).ok())
}

#[must_use]
pub fn is_headless_requested() -> bool {
    launch_options().is_headless()
}

#[must_use]
pub fn app_args() -> Vec<String> {
    strip_framework_args(std::env::args())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn parse_with_env(args: &[&str], env: &[(&str, &str)]) -> LaunchOptions {
        let map: HashMap<&str, String> = env.iter().map(|(k, v)| (*k, (*v).to_owned())).collect();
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
