//! Consolidated integration test entry point for `unbound-input`.
//!
//! Aggregates integration test modules into a single test binary to reduce
//! repeated link overhead. Filter by module with
//! `cargo nextest run -p unbound-input --test integration <module>`.

mod exploded_view_contract;
mod obb_and_cursor_contract;
mod shortcut_display_contract;
mod w5_hit_testing_event_routing;
mod w5_shortcuts_and_ime_hardening;
