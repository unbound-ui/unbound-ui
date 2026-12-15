//! Consolidated integration test entry point for `unbound-webview`.
//!
//! Aggregates integration test modules into a single test binary to reduce
//! repeated link overhead. Filter by module with
//! `cargo nextest run -p unbound-webview --test integration <module>`.

#[cfg(all(target_os = "windows", feature = "webview2"))]
mod webview2_vulkan_parent_pixel;
#[cfg(all(target_os = "windows", feature = "webview2"))]
mod webview2_windows_smoke;
mod webview_contract;
