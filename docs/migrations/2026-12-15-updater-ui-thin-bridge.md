---
id: 2026-12-15-updater-ui-thin-bridge
kind: new-system
crates:
  - unbound-updater-ui
  - unbound-settings
  - unbound-ui
adrs:
  - ADR-0089
  - ADR-0121
summary: 提供 unbound-updater-ui 薄桥接层（AppUpdaterRuntime / UpdateSettingsBridge），一站式衔接 unbound-updater 引擎与设置中心 Updates 模块及静默更新徽标/横幅投影。
verification:
  - cargo check --workspace
  - 若宿主接入了自更新能力，确认通过 UpdateSettingsBridge 驱动设置中心 Updates 模块，且时间戳与网络配置双向同步正常。
---

## 变更摘要

- `crates/unbound-updater-ui` 将 `unbound-updater` 纯引擎与 `unbound-settings` 的 `Updates` 设置模块解耦桥接，并重导出 `unbound-updater` 全部公开类型。
- 核心导出包含：`AppUpdaterConfig`、`AppUpdaterRuntime`、`UpdateSettingsBridge`、`UpdaterBackend`、`DefaultUpdaterBackend`、`BridgeEventOutcome`、`BridgeHostAction`，以及静默更新提示投影 `project_badge_snapshot` / `project_banner_snapshot` 和本地化时间戳辅助 `format_updater_timestamp_with`。
- 配套 `network_settings_to_profile` / `profile_to_network_settings` 实现设置中心网络代理配置与更新器下载通道的自动对齐。

## 迁移步骤

1. **在宿主中引入 `unbound-updater-ui`（或启用 `unbound-ui` 的 `updater` feature）并构造运行时桥接**：

```rust
// Before: 宿主手工管理 unbound-updater 通道、状态投影与设置事件翻译

// After
use unbound_updater_ui::{
    AppUpdaterConfig, AppUpdaterRuntime, UpdateSettingsBridge, project_badge_snapshot,
};

let runtime = AppUpdaterRuntime::new(AppUpdaterConfig::new(
    "owner/my-app",
    env!("CARGO_PKG_VERSION"),
));
let mut bridge = UpdateSettingsBridge::new(runtime);
```

2. **在设置事件路由与帧同步中接入 `UpdateSettingsBridge`**：

```rust
// 将设置中心事件交给桥接层处理
let outcome = bridge.handle_settings_event(&event, &mut settings_state);
// 同步更新器运行态到 SettingsState，并按需投影顶栏静默更新徽标
bridge.sync_to_settings(&mut settings_state);
let badge = project_badge_snapshot(&settings_state.updates);
```

## 验证要点

- 若宿主已接入或计划接入自动更新，验证检查更新、静默更新徽标/横幅投影以及网络代理设置同步正常。
- 若宿主暂不接入自动更新，可在迁移消费时评估后记录原因并忽略。
