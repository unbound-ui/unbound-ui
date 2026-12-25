//! Sharded `unbound-app` integration test binary (`integration_d`).
//!
//! Split from the monolithic 80k-line `integration` binary into 4 balanced shards
//! to avoid 16 GiB Linux OOMs during rustc codegen while keeping link count minimal.

mod a11y_full_pipeline;
mod adr0061_framework_contract;
mod browser_live_tab_drag;
mod canvas_primitives_offscreen;
#[cfg(all(feature = "control-plane", feature = "offscreen-test"))]
mod control_plane_l3;
mod devtools_a11y_full_matrix;
mod devtools_frame_host_1501;
mod devtools_host_gating_2916;
mod devtools_inspector_l2;
mod dnd_modifiers_and_proxy_regression;
mod drag_guard_e2e_regression;
mod event_bubbling;
mod keyboard_a11y_gates;
mod live_tab_drag_l1_os_sim;
mod panel_stack;
mod perf_monitor_f9_focus;
mod reorder_persistence;
mod reorderable_list;
mod semantics_incremental;
mod sharp_corner_scroll_clip_1864;
mod shortcut_command_system;
mod shortcut_manager_l3;
mod skeleton_tiered_loading;
mod split_pane_clip;
mod split_pane_drag;
mod subtree_memo;
mod telemetry_contract;
mod tray;
mod viewport_clip_and_hover_subtree;
mod widgets_layout_transition;
mod win11_settings_conformance;
mod window_region_contract;
mod workspace_live_drag;
mod workspace_splitter_bar_contract;
mod workspace_ux_adversarial_qa;
mod workspace_zorder_and_live_dock;
