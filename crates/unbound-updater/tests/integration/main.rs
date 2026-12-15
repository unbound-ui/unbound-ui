//! Consolidated integration test entry point for `unbound-updater`.
//!
//! Aggregates integration test modules into a single test binary to reduce
//! repeated link overhead. Filter by module with
//! `cargo nextest run -p unbound-updater --test integration <module>`.

mod real_network_and_wininet_tests;
mod runtime_bridge_tests;
