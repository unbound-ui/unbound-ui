//! Consolidated integration test entry point for `unbound-ui`.
//!
//! Aggregates integration test modules into a single test binary to reduce
//! repeated link overhead. Filter by module with
//! `cargo nextest run -p unbound-ui --test integration <module>`.

mod control_plane_facade;
mod frame_pacing_facade;
mod install_artifacts_facade;
mod runtime_zoom_blackbox_facade_2013;
mod scale_osd_facade;
mod search_pinyin_facade;
mod settings_soft_restart_facade;
mod soft_wrap_facade;
mod startup_facade;
mod viewport_pass_facade;
