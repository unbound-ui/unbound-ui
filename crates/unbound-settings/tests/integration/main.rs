//! Consolidated integration test entry point for `unbound-settings`.
//!
//! Aggregates integration test modules into a single test binary to reduce
//! repeated link overhead. Filter by module with
//! `cargo nextest run -p unbound-settings --test integration <module>`.

mod uui_1477_indep_audit;
mod uui_1665_mirror_settings;
mod uui_1755_outline_focus_settings;
mod uui_1830_indep_regression;
mod uui_1941_install_artifacts_settings;
mod uui_1949_frame_pacing_settings;
mod uui_1953_expander_pressed_regression;
mod uui_2128_settings_serde_and_disabled;
mod uui_2129_settings_select_e2e_gate;
mod uui_2138_settings_alignment_and_sizing;
