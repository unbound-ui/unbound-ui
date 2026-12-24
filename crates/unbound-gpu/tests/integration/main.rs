//! Consolidated integration test entry point for `unbound-gpu`.
//!
//! Aggregates integration test modules into a single test binary to reduce
//! repeated link overhead. Filter by module with
//! `cargo nextest run -p unbound-gpu --test integration <module>`.

mod backdrop_two_pass_composite;
mod capture_core_1497;
mod compare_diff_pipeline;
mod custom_viewport_pass_v2;
mod exploded_view_pipeline;
mod external_texture_inspector;
mod external_texture_tiling_clamp;
mod hard_line_dpi;
mod hdr_inspector_pipeline;
mod partial_redraw_parity;
mod pill_seam_pixel_regression;
mod pipeline_cache_and_pool;
mod replay_diag_1498;
mod sharp_corner_scroll_clip_1864;
mod srgb_premul_resolve;
mod tab_hover_preview_roi_blit;
mod tile_atlas_contract;
mod transform_camera_origin;
mod ui_atlas_and_shader_hook;
mod uui_1830_indep_regression;
