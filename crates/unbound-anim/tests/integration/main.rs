//! Consolidated integration test entry point for `unbound-anim`.
//!
//! Aggregates integration test modules into a single test binary to reduce
//! repeated link overhead. Filter by module with
//! `cargo nextest run -p unbound-anim --test integration <module>`.

mod collapsible_pane_animator;
mod page_motion_tokens;
