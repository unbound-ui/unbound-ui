//! Consolidated integration test entry point for `unbound-devtools`.
//!
//! Aggregates integration test modules into a single test binary to reduce
//! repeated link overhead. Filter by module with
//! `cargo nextest run -p unbound-devtools --test integration <module>`.

mod console_panel;
mod exploded_layers_2322;
mod exploded_view_1544;
mod frame_panel_1499;
mod native_widget_migration_1341;
mod perf_narrow_clamp_2010;
mod search_matcher_integration;
mod splitter_unification_2259;
mod uui_1477_indep_audit;
mod vram_native_migration_1342;
