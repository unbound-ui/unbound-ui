//! `unbound-platform` 聚合集成测试入口。
//!
//! 将多个集成测试模块聚合到单一测试二进制中，减少重复链接开销；
//! 可通过 `cargo test -p unbound-platform --test integration <模块名>` 按模块过滤。

mod a11y_roundtrip;
mod child_window_host_contract;
mod clipboard;
mod content_shield_contract;
mod crash_guard_contract;
mod drag_ole_negotiation_regression;
mod rotated_cursor_cache_contract;
mod virtual_file_contract;
