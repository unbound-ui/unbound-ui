#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

use unbound_updater_core::external_updater::{ExternalUpdaterOptions, run_cli};

fn main() -> ExitCode {
    run_cli(ExternalUpdaterOptions::new(
        "showcase-updater",
        env!("SHOWCASE_APP_VERSION"),
    ))
}
