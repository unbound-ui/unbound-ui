//! Sharded `unbound-app` integration test binary (`integration_a`).
//!
//! Split from the monolithic 80k-line `integration` binary into 4 balanced shards
//! to avoid 16 GiB Linux OOMs during rustc codegen while keeping link count minimal.

mod animation_keepalive_regression;
mod app_overlay_host_adaptive_contract;
mod bc7_atlas_pipeline;
mod caret_blink_system;
mod content_shield_contract;
#[cfg(feature = "control-plane")]
mod control_plane;
mod declarative_ergonomics;
mod devtools_perf_suite;
mod drawer_and_overlay_hosts_contract;
mod edge_vertical_tabs_and_workspaces;
mod flyout_resize;
mod form_binding;
mod form_validation;
mod frame_pacing_runtime;
mod gesture_session;
mod global_drag_state_contract;
#[cfg(feature = "control-plane")]
mod headless_launch;
mod host_profile_runner;
mod icon_motion_runtime;
mod modal_resize;
mod outline_system;
mod overlay_focus_trap;
mod partial_redraw_regression;
mod path_picker_contract;
mod path_picker_drop_contract;
mod read_only_input;
mod render_debugger_e2e_1496;
mod router_navigation;
mod runtime_zoom_blackbox_2013;
mod single_surface_ownership_contract;
mod startup_contracts;
mod surface_card_panel_contract;
mod tooltip_rich;
mod ui_state_scope;
mod virtual_desktop_harness;
mod window_close_stack_and_policy;
