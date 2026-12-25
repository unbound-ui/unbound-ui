//! Sharded `unbound-app` integration test binary (`integration_c`).
//!
//! Split from the monolithic 80k-line `integration` binary into 4 balanced shards
//! to avoid 16 GiB Linux OOMs during rustc codegen while keeping link count minimal.

mod atomic_window_bounds;
mod compare_diff_binding;
mod console_capture_and_devtools;
mod context_menu_system;
#[cfg(feature = "control-plane")]
mod ctl_cli;
mod custom_theming;
mod custom_viewport_portal_z_and_depth;
mod custom_viewport_primitives;
mod devtools_a11y_full_matrix_1608;
mod devtools_focus_a11y_gates;
#[cfg(feature = "offscreen-test")]
mod devtools_inspector_l3;
mod devtools_splitter_host_2259;
mod devtools_vram_focus_input;
mod devtools_vram_suite;
mod exploded_view_1606;
mod external_texture_tiling_clamp;
mod floating_surface_contract;
mod focus_architecture_e2e;
mod guest_adapter;
mod input_routing_pipeline;
mod media_transport_controls;
mod multi_window_dock_drop_eligibility;
mod multi_window_ghost_purpose;
mod notice_family_copy_and_center;
mod notice_host_contract;
mod overlay_motion;
mod overlay_outside_light_dismiss;
mod overlay_portal_channel_l3;
mod paint_only_intrinsic_relayout;
mod post_layout_and_bc7_readiness;
mod runtime_headless;
mod settings_and_select;
mod tab_hover_preview_1905;
mod text_zoom_layout;
mod transform_obb_rdrag;
mod video_surface;
mod virtual_viewport;
mod workspace_acceptance_gates;
