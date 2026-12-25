//! Sharded `unbound-app` integration test binary (`integration_b`).
//!
//! Split from the monolithic 80k-line `integration` binary into 4 balanced shards
//! to avoid 16 GiB Linux OOMs during rustc codegen while keeping link count minimal.

mod appearance_ledger;
mod asset_pipeline;
mod avoidance_runtime;
mod collapsible_split_pane;
mod content_transition_host;
mod exploded_view_1545;
mod external_drag_hud_managed;
mod flyout_runtime;
mod gpu_primitives;
mod host_capabilities_input_arbiter;
mod key_scope_action;
mod keyboard_p1_28_controls;
mod keyboard_rebound_tests;
mod layer_allocator_full_chain;
mod layout_runtime;
mod layout_transition_runtime;
mod marquee;
mod offscreen_harness;
mod overlay_escape_system;
mod overlay_scroll_and_search_box;
mod pointer_shortcut_and_tab_middle_close;
mod presence_and_dynamic_split;
mod redaction_scope_runtime;
mod runtime_subsystems;
mod scale_osd_runtime;
mod scroll_persistence;
mod search_pinyin_prelude;
mod selectable_notice_text;
mod single_click_cooldown;
mod standard_dialogs_contract;
mod surface_material_l3;
mod surface_material_system;
mod surface_overlay_contract;
mod tree_view_horizontal_scroll;
mod uui_1755_outline_focus_runtime;
mod workspace_window_shell;
