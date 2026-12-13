//! `unbound-app` 聚合集成测试入口。
//!
//! 将多个集成测试模块聚合到单一测试二进制中，减少重复链接开销；
//! 可通过 `cargo test -p unbound-app --test integration <模块名>` 按模块过滤。

mod adr0061_framework_contract;
mod animation_keepalive_regression;
mod appearance_ledger;
mod asset_pipeline;
mod atomic_window_bounds;
mod avoidance_runtime;
mod bc7_atlas_pipeline;
mod browser_live_tab_drag;
mod canvas_primitives_offscreen;
mod caret_blink_system;
mod console_capture_and_devtools;
mod context_menu_system;
#[cfg(feature = "control-plane")]
mod control_plane;
#[cfg(all(feature = "control-plane", feature = "offscreen-test"))]
mod control_plane_l3;
#[cfg(feature = "control-plane")]
mod ctl_cli;
mod custom_viewport_portal_z_and_depth;
mod custom_viewport_primitives;
mod declarative_ergonomics;
mod devtools_inspector_l2;
#[cfg(feature = "offscreen-test")]
mod devtools_inspector_l3;
mod devtools_perf_suite;
mod devtools_vram_suite;
mod dnd_modifiers_and_proxy_regression;
mod edge_vertical_tabs_and_workspaces;
mod event_bubbling;
mod external_texture_tiling_clamp;
mod flyout_runtime;
mod focus_architecture_e2e;
mod form_binding;
mod form_validation;
mod gesture_session;
mod gpu_primitives;
mod guest_adapter;
#[cfg(feature = "control-plane")]
mod headless_launch;
mod key_scope_action;
mod layout_runtime;
mod marquee;
mod media_transport_controls;
mod multi_window_ghost_purpose;
mod notice_family_copy_and_center;
mod offscreen_harness;
mod outline_system;
mod overlay_escape_system;
mod overlay_focus_trap;
mod overlay_portal_channel_l3;
mod overlay_scroll_and_search_box;
mod paint_only_intrinsic_relayout;
mod partial_redraw_regression;
mod path_picker_contract;
mod post_layout_and_bc7_readiness;
mod read_only_input;
mod router_navigation;
mod runtime_headless;
mod runtime_subsystems;
mod scale_osd_runtime;
mod scroll_persistence;
mod search_pinyin_prelude;
mod selectable_notice_text;
mod semantics_incremental;
mod settings_and_select;
mod shortcut_command_system;
mod shortcut_manager_l3;
mod split_pane_clip;
mod split_pane_drag;
mod standard_dialogs_contract;
mod startup_contracts;
mod subtree_memo;
mod surface_card_panel_contract;
mod surface_material_l3;
mod surface_material_system;
mod surface_overlay_contract;
mod telemetry_contract;
mod text_zoom_layout;
mod tooltip_rich;
mod transform_obb_rdrag;
mod tray;
mod video_surface;
mod viewport_clip_and_hover_subtree;
mod virtual_desktop_harness;
mod virtual_viewport;
mod win11_settings_conformance;
mod window_close_stack_and_policy;
mod window_region_contract;
mod workspace_acceptance_gates;
mod workspace_live_drag;
mod workspace_ux_adversarial_qa;
mod workspace_window_shell;
mod workspace_zorder_and_live_dock;
