---
id: 2026-12-20-settings-core-unified-enums
kind: breaking-api
crates:
  - unbound-settings-core
  - unbound-settings
  - unbound-updater-ui
adrs:
  - ADR-0062
  - ADR-0138
summary: 以 unbound-settings-core::model 为唯一真相源统一 NetworkProfileMode、ProxyMode、ProxyProtocol 与 UpdateChannel 四个枚举；变体 AppOverride 统一为 Independent、Auto 统一为 System；UpdateChannel 保留 Custom(String) 并移出 Copy；全部 4 个枚举补齐 Hash 并统一 snake_case 主格式与 PascalCase/历史别名 serde(alias)。
verification:
  - cargo nextest run -p unbound-settings-core
  - cargo nextest run -p unbound-settings
  - cargo nextest run -p unbound-updater-ui
  - cargo check -p showcase --bin showcase
---

## 变更摘要

- **`unbound-settings-core::model`（唯一真相源）**：
  - `NetworkProfileMode`（`Shared | Independent`）、`ProxyMode`（`System | Direct | Manual`）、`ProxyProtocol`（`Http | Https | Socks5`）、`UpdateChannel`（`Stable | Preview | Custom(String)`）全部补齐 `Hash` derive；
  - 统一 `#[serde(rename_all = "snake_case")]` 为主序列化格式，并为存量持久化配置保留 PascalCase 与历史变体 `#[serde(alias = "...")]`：
    - `NetworkProfileMode::Shared`：`alias = "Shared"`
    - `NetworkProfileMode::Independent`：`alias = "Independent"`, `alias = "AppOverride"`, `alias = "app_override"`
    - `ProxyMode::System`：`alias = "System"`, `alias = "Auto"`, `alias = "auto"`
    - `ProxyMode::Direct`：`alias = "Direct"`
    - `ProxyMode::Manual`：`alias = "Manual"`
    - `ProxyProtocol::Http` / `Https` / `Socks5`：`alias = "Http"` / `"Https"` / `"Socks5"`
    - `UpdateChannel::Stable`：`alias = "Stable"`
    - `UpdateChannel::Preview`：`alias = "Preview"`, `"Beta"`, `"Nightly"`, `"beta"`, `"nightly"`, `"prerelease"`
    - `UpdateChannel::Custom(String)`：`alias = "Custom"`
  - `UpdateChannel` **保留 `Custom(String)` 变体**，提供 `as_str(&self) -> &str` 方法，并移除 `Copy` derive。
- **`unbound-settings::state`**：
  - 删除 4 个同名镜像枚举定义，改为 `pub use unbound_settings_core::{NetworkProfileMode, ProxyMode, ProxyProtocol, UpdateChannel};` 重导出；
  - 删除 `store_sync_network_section` 中因镜像枚举而存在的逐变体翻译 `match`，改为直接赋值；
  - 移除冗余的 `core_update_channel_to_ui` 与 `ui_update_channel_to_core` 转换辅助函数。
- **`unbound-updater-ui::runtime`**：
  - 继续在桥接边界显式转换独立更新引擎自身的网络枚举（`AppOverride -> Independent`、`Auto -> System`），直接向运行时传递统一的 `UpdateChannel`（使用 `.clone()`）。

## 下游消费方迁移指南

1. 将所有对 `NetworkProfileMode::AppOverride` 的引用替换为 `NetworkProfileMode::Independent`；
2. 将所有对 `ProxyMode::Auto` 的引用替换为 `ProxyMode::System`；
3. `UpdateChannel` 不再实现 `Copy`，传值或保存副本时改用引用（`&UpdateChannel`）或 `.clone()`；
4. 存量配置文件（含 `AppOverride`、`Auto`、PascalCase 变体名及 `Beta`/`Nightly`/`beta`/`nightly`/`prerelease`）均通过 `serde(alias)` 无缝反序列化，无需手动重写用户配置；
5. 若直接依赖 `unbound_settings::state::{core_update_channel_to_ui, ui_update_channel_to_core}`，删除调用点并直接使用统一的 `UpdateChannel`。
