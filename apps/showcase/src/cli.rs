use crate::png_diff::ParityFilter;

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Gallery(GalleryOptions),
    ParityDiff(ParityDiffOptions),
    Shot(ShotOptions),
    BackdropCompare(BackdropCompareOptions),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct GalleryOptions {
    pub page: Option<String>,
    pub section: Option<String>,
    pub demo: Option<String>,
    pub install_artifacts_preview: Option<String>,
    pub theme: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParityDiffOptions {
    pub reference: String,
    pub out: String,
    pub allow_cache: bool,
    pub only_failed: bool,
    pub filter: ParityFilter,
}

impl Default for ParityDiffOptions {
    fn default() -> Self {
        Self {
            reference: "tools/winui-reference/captures".to_string(),
            out: "target/parity".to_string(),
            allow_cache: true,
            only_failed: false,
            filter: ParityFilter::default(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ShotOptions {
    pub path: Option<String>,
    pub dark: bool,
    pub high_contrast: bool,
    pub zoom_step: usize,
    pub width: u32,
    pub height: u32,
    pub show_hud: bool,
    pub page: Option<String>,
    pub install_artifacts_preview: Option<String>,
}

impl Default for ShotOptions {
    fn default() -> Self {
        Self {
            path: None,
            dark: false,
            high_contrast: false,
            zoom_step: 0,
            width: 1440,
            height: 900,
            show_hud: false,
            page: None,
            install_artifacts_preview: None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct BackdropCompareOptions {
    pub name: String,
    pub out: String,
    pub material: Option<String>,
    pub width: u32,
    pub height: u32,
    pub position: Option<(i32, i32)>,
}

impl Default for BackdropCompareOptions {
    fn default() -> Self {
        Self {
            name: "backdrop".to_string(),
            out: "target/backdrop-compare".to_string(),
            material: None,
            width: 1280,
            height: 800,
            position: None,
        }
    }
}

const USAGE: &str = "usage: showcase [gallery|parity-diff|shot|backdrop-compare] [options]";

pub fn parse(args: &[String]) -> Result<Command, String> {
    let args = args.get(1..).unwrap_or_default();

    if args.iter().any(|arg| arg == "--parity-run") {
        return Ok(Command::ParityDiff(parse_parity_diff(args)?));
    }
    if args.iter().any(|arg| arg == "--shot") {
        return Ok(Command::Shot(parse_shot(args)?));
    }
    if args.iter().any(|arg| arg == "--backdrop-compare") {
        return Ok(Command::BackdropCompare(parse_backdrop_compare(args)?));
    }

    let Some(first) = args.first().map(String::as_str) else {
        return Ok(Command::Gallery(GalleryOptions::default()));
    };

    let rest = &args[1..];
    match first {
        "gallery" => Ok(Command::Gallery(parse_gallery(rest)?)),
        "parity-diff" => Ok(Command::ParityDiff(parse_parity_diff(rest)?)),
        "shot" => Ok(Command::Shot(parse_shot(rest)?)),
        "backdrop-compare" => Ok(Command::BackdropCompare(parse_backdrop_compare(rest)?)),
        other if other.starts_with("--") => Ok(Command::Gallery(parse_gallery(args)?)),
        other => Err(format!("unknown command `{other}`\n{USAGE}")),
    }
}

fn parse_gallery(args: &[String]) -> Result<GalleryOptions, String> {
    let mut options = GalleryOptions::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--page" => {
                options.page = Some(take_value(args, &mut index, "--page")?.to_string());
            }
            "--section" => {
                options.section = Some(take_value(args, &mut index, "--section")?.to_string());
            }
            "--demo" => {
                options.demo = Some(take_value(args, &mut index, "--demo")?.to_string());
            }
            "--install-artifacts-preview" => {
                options.install_artifacts_preview =
                    Some(take_value(args, &mut index, "--install-artifacts-preview")?.to_string());
            }
            "--theme" => {
                options.theme = Some(take_value(args, &mut index, "--theme")?.to_string());
            }
            other => {
                return Err(format!("unexpected argument `{other}`\n{USAGE}"));
            }
        }
        index += 1;
    }
    Ok(options)
}

fn parse_parity_diff(args: &[String]) -> Result<ParityDiffOptions, String> {
    let mut options = ParityDiffOptions::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--parity-run" => {}
            "--refresh" | "--no-cache" => options.allow_cache = false,
            "--only-failed" => options.only_failed = true,
            "--reference" => {
                options.reference = take_value(args, &mut index, "--reference")?.to_string();
            }
            "--out" => options.out = take_value(args, &mut index, "--out")?.to_string(),
            "--control" => {
                options.filter.controls = split_list(take_value(args, &mut index, "--control")?)
            }
            "--state" => {
                options.filter.states = split_list(take_value(args, &mut index, "--state")?)
            }
            "--theme" => {
                options.filter.themes = split_list(take_value(args, &mut index, "--theme")?)
            }
            "--backdrop" => {
                options.filter.backdrops = split_list(take_value(args, &mut index, "--backdrop")?);
            }
            other => {
                return Err(format!(
                    "unexpected argument `{other}` for parity-diff\n{USAGE}"
                ));
            }
        }
        index += 1;
    }
    Ok(options)
}

fn parse_shot(args: &[String]) -> Result<ShotOptions, String> {
    let mut options = ShotOptions::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--shot" => {
                if let Some(value) = args.get(index + 1).filter(|value| !value.starts_with("--")) {
                    options.path = Some(value.clone());
                    index += 1;
                }
            }
            "--dark" => options.dark = true,
            "--high-contrast" => options.high_contrast = true,
            "--hud" => options.show_hud = true,
            "--zoom" => {
                let percent = take_value(args, &mut index, "--zoom")?;
                options.zoom_step = match percent {
                    "125" => 1,
                    "150" => 2,
                    "200" => 3,
                    _ => 0,
                };
            }
            "--width" => options.width = parse_number(args, &mut index, "--width")?,
            "--height" => options.height = parse_number(args, &mut index, "--height")?,
            "--page" => options.page = Some(take_value(args, &mut index, "--page")?.to_string()),
            "--install-artifacts-preview" => {
                options.install_artifacts_preview =
                    Some(take_value(args, &mut index, "--install-artifacts-preview")?.to_string());
            }
            other if other.starts_with("--") => {
                return Err(format!("unexpected argument `{other}` for shot\n{USAGE}"));
            }
            path => options.path = Some(path.to_string()),
        }
        index += 1;
    }
    Ok(options)
}

fn parse_backdrop_compare(args: &[String]) -> Result<BackdropCompareOptions, String> {
    let mut options = BackdropCompareOptions::default();
    let mut index = 0;
    let mut x = None;
    let mut y = None;
    while index < args.len() {
        match args[index].as_str() {
            "--backdrop-compare" => {}
            "--name" => options.name = take_value(args, &mut index, "--name")?.to_string(),
            "--out" => options.out = take_value(args, &mut index, "--out")?.to_string(),
            "--material" => {
                options.material = Some(take_value(args, &mut index, "--material")?.to_string());
            }
            "--width" => options.width = parse_number(args, &mut index, "--width")?,
            "--height" => options.height = parse_number(args, &mut index, "--height")?,
            "--x" => x = Some(parse_number(args, &mut index, "--x")?),
            "--y" => y = Some(parse_number(args, &mut index, "--y")?),
            other => {
                return Err(format!(
                    "unexpected argument `{other}` for backdrop-compare\n{USAGE}"
                ));
            }
        }
        index += 1;
    }
    options.position = match (x, y) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => None,
    };
    Ok(options)
}

fn take_value<'a>(args: &'a [String], index: &mut usize, name: &str) -> Result<&'a str, String> {
    let next = args
        .get(*index + 1)
        .filter(|value| !value.starts_with("--"))
        .map(String::as_str);
    match next {
        Some(value) => {
            *index += 1;
            Ok(value)
        }
        None => Err(format!("{name} requires a value\n{USAGE}")),
    }
}

fn parse_number<T: std::str::FromStr>(
    args: &[String],
    index: &mut usize,
    name: &str,
) -> Result<T, String> {
    let value = take_value(args, index, name)?;
    value
        .parse()
        .map_err(|_| format!("{name} expects a number, got `{value}`\n{USAGE}"))
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Command, String> {
        let mut full = vec!["showcase".to_string()];
        full.extend(args.iter().map(|arg| (*arg).to_string()));
        parse(&full)
    }

    #[test]
    fn bare_invocation_opens_the_gallery() {
        assert_eq!(
            parse_args(&[]).unwrap(),
            Command::Gallery(GalleryOptions::default())
        );
    }

    #[test]
    fn gallery_accepts_a_starting_page() {
        assert_eq!(
            parse_args(&["gallery", "--page", "ParityReport"]).unwrap(),
            Command::Gallery(GalleryOptions {
                page: Some("ParityReport".to_string()),
                ..Default::default()
            })
        );
    }

    #[test]
    fn parity_diff_merges_filters_and_refresh() {
        let Command::ParityDiff(options) = parse_args(&[
            "parity-diff",
            "--control",
            "Button,CheckBox",
            "--theme",
            "dark",
            "--refresh",
            "--only-failed",
        ])
        .unwrap() else {
            panic!("expected a parity-diff command");
        };
        assert!(!options.allow_cache);
        assert!(options.only_failed);
        assert_eq!(options.filter.controls, vec!["Button", "CheckBox"]);
        assert_eq!(options.filter.themes, vec!["dark"]);
        assert_eq!(options.reference, "tools/winui-reference/captures");
    }

    #[test]
    fn legacy_parity_flag_still_runs_the_diff() {
        let command = parse_args(&["--parity-run", "--no-cache", "--out", "target/x"]).unwrap();
        let Command::ParityDiff(options) = command else {
            panic!("expected a parity-diff command");
        };
        assert!(!options.allow_cache);
        assert_eq!(options.out, "target/x");
    }

    #[test]
    fn shot_accepts_positional_path_and_page() {
        let Command::Shot(options) =
            parse_args(&["shot", "target/showcase/x.png", "--dark", "--page", "home"]).unwrap()
        else {
            panic!("expected a shot command");
        };
        assert_eq!(options.path.as_deref(), Some("target/showcase/x.png"));
        assert!(options.dark);
        assert_eq!(options.page.as_deref(), Some("home"));
    }

    #[test]
    fn unknown_verb_is_reported() {
        assert!(parse_args(&["parity"]).is_err());
    }

    #[test]
    fn gallery_accepts_standalone_demo_flag() {
        assert_eq!(
            parse_args(&["--demo", "multi-window"]).unwrap(),
            Command::Gallery(GalleryOptions {
                demo: Some("multi-window".to_string()),
                ..Default::default()
            })
        );
        assert_eq!(
            parse_args(&["gallery", "--demo", "docking"]).unwrap(),
            Command::Gallery(GalleryOptions {
                demo: Some("docking".to_string()),
                ..Default::default()
            })
        );
        assert_eq!(
            parse_args(&["--demo", "workbench"]).unwrap(),
            Command::Gallery(GalleryOptions {
                demo: Some("workbench".to_string()),
                ..Default::default()
            })
        );
        assert_eq!(
            parse_args(&["--demo", "window-chrome"]).unwrap(),
            Command::Gallery(GalleryOptions {
                demo: Some("window-chrome".to_string()),
                ..Default::default()
            })
        );
        assert_eq!(
            parse_args(&["--demo", "theme-matrix"]).unwrap(),
            Command::Gallery(GalleryOptions {
                demo: Some("theme-matrix".to_string()),
                ..Default::default()
            })
        );
    }

    #[test]
    fn demo_flag_requires_a_value() {
        assert!(parse_args(&["--demo"]).is_err());
    }

    #[test]
    fn framework_flags_stripped_transparently_before_parse() {
        let stripped = unbound_app::strip_framework_args([
            "showcase",
            "--headless",
            "--offscreen",
            "--headless-size",
            "1280x800",
            "--ctl",
            "--ctl-no-auth",
            "--page",
            "Buttons",
        ]);
        assert_eq!(
            parse(&stripped).unwrap(),
            Command::Gallery(GalleryOptions {
                page: Some("Buttons".to_string()),
                section: None,
                demo: None,
                install_artifacts_preview: None,
                theme: None,
            })
        );

        let smoke_stripped = unbound_app::strip_framework_args(["showcase", "--headless-smoke"]);
        assert_eq!(
            parse(&smoke_stripped).unwrap(),
            Command::Gallery(GalleryOptions::default())
        );
    }

    #[test]
    fn gallery_and_shot_accept_install_artifacts_preview_flag() {
        assert_eq!(
            parse_args(&[
                "--page",
                "Settings",
                "--install-artifacts-preview",
                "win-per-machine",
            ])
            .unwrap(),
            Command::Gallery(GalleryOptions {
                page: Some("Settings".to_string()),
                install_artifacts_preview: Some("win-per-machine".to_string()),
                ..Default::default()
            })
        );
        let Command::Shot(shot) = parse_args(&[
            "shot",
            "target/out.png",
            "--page",
            "Settings",
            "--install-artifacts-preview",
            "per-user",
        ])
        .unwrap() else {
            panic!("expected a shot command");
        };
        assert_eq!(shot.install_artifacts_preview.as_deref(), Some("per-user"));
    }
}
