//! `unbound-app` 聚合集成测试入口。
//!
//! 将多个集成测试模块聚合到单一测试二进制中，减少重复链接开销；
//! 可通过 `cargo test -p unbound-app --test integration <模块名>` 按模块过滤。

mod appearance_ledger;
mod asset_pipeline;
mod bc7_atlas_pipeline;
mod browser_live_tab_drag;
#[cfg(feature = "control-plane")]
mod control_plane;
#[cfg(all(feature = "control-plane", feature = "offscreen-test"))]
mod control_plane_l3;
#[cfg(feature = "control-plane")]
mod ctl_cli;
mod declarative_ergonomics;
mod devtools_inspector_l2;
#[cfg(feature = "offscreen-test")]
mod devtools_inspector_l3;
mod devtools_perf_suite;
mod event_bubbling;
mod form_binding;
mod form_validation;
mod gesture_session;
mod gpu_primitives;
mod guest_adapter;
mod key_scope_action;
mod layout_runtime;
mod offscreen_harness;
mod overlay_focus_trap;
mod overlay_portal_channel_l3;
mod router_navigation;
mod runtime_headless;
mod runtime_subsystems;
mod settings_and_select;
mod shortcut_command_system;
mod shortcut_manager_l3;
mod split_pane_clip;
mod split_pane_drag;
mod tooltip_rich;
mod transform_obb_rdrag;
mod tray;
mod video_surface;
mod viewport_3d;
mod virtual_desktop_harness;
mod workspace_acceptance_gates;
mod workspace_live_drag;
mod workspace_ux_adversarial_qa;
mod workspace_window_shell;
