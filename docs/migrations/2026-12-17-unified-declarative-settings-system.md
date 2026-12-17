---
id: 2026-12-17-unified-declarative-settings-system
kind: breaking
crates:
  - unbound-settings-core
  - unbound-settings
  - unbound-app
  - unbound-installer-bridge
  - unbound-updater-ui
  - unbound-ui
adrs:
  - ADR-0137
summary: 落地三层统一声明式设置系统（unbound-settings-core / unbound-settings / unbound-ui::settings），彻底移除旧封闭 SettingsState 与 unbound-app::mcp_settings 双套实现，新增 7 大内置桌面模块与 4 大零重依赖 Bridge。
verification:
  - cargo check --workspace
  - 确认全仓已清除旧 SettingsState 与 unbound_app::mcp_settings 引用。
  - 验证设置页在浅色与深色双主题下渲染正常，拼音/双拼搜索与 ExternalPopup 意图导航生效。
---

## 变更摘要

- **彻底移除旧封闭 `SettingsState`（零兼容层）**：删除旧封闭 `SettingsState` 结构体与 `crates/unbound-app/src/mcp_settings.rs`，全面切换为单轨持久化数据 `SettingsStore`（Layer 0 `unbound-settings-core`）+ 运行时纯视图状态 `SettingsViewState`（Layer 1 `unbound-settings`）。
- **新增 Layer 0 `unbound-settings-core`**：纯内存零磁盘 I/O（ADR-0062），提供 `SettingsStore`、`Namespace<T>`、`SettingDefinition`、`SettingEffectLevel`、`SettingSurface`、`schema_version` + `Migration` 管线与高版本拒写、`UnknownFieldsReport`、三档 `ResetRegistry` + 死键守卫、脱敏导入导出与拼音/6 套双拼/首字母匹配。
- **新增 Layer 2 `unbound-ui::settings`**：提供格式无关 `FileSettingsPersistence`（JSON + 可选 `toml` feature，原子落盘与 `.bak`/`.corrupt`/`.unknown-fields.bak` 保护）、双档防抖 `SettingsController` 与 `InMemory*Bridge` 沙箱实现。
- **扩展 `BuiltinSettingsModule` 至 15 大内置模块**：新增纯数据直连 `Workspace`、`InputAndSearch`、`Storage`，以及条件内置 + 零重依赖 Bridge 驱动的 `Shortcuts`、`Diagnostics`、`Mcp`、`SystemAndPermissions`；经 `SettingsSystemBuilder` 统一装配。
- **`unbound-updater-ui` 与 `unbound-installer-bridge` 签名演进**：`UpdateSettingsBridge::sync(&mut SettingsViewState)`、`handle_event(&SettingsEvent, &mut SettingsStore, &mut SettingsViewState)` 与 `InstallArtifactsSettingsBridge::sync(&mut SettingsViewState)` 均切换为 `SettingsStore` + `SettingsViewState`。

## 迁移步骤

1. **将宿主设置状态从 `SettingsState` 迁移至 `SettingsController`（或 `SettingsStore` + `SettingsViewState`）**：

```rust
// Before
let mut settings = SettingsState::default();
let mut view_state = SettingsViewState::default();
apply_event(&mut settings, &event);

// After
let mut controller = SettingsController::new(
    persistence,
    SettingsSystemBuilder::new().build(),
);
controller.handle_settings_event(&event, WriteUrgency::Discrete);
```

2. **将 `unbound_app::mcp_settings` 迁移至 `unbound_settings_core::{McpSection, McpTransportMode}`**：

```rust
// Before
use unbound_app::mcp_settings::{McpSettings, McpTransport};

// After
use unbound_settings_core::{McpSection, McpTransportMode};
```

3. **更新 `ViewBuilder::settings_system` 与桥接调用**：
   - 将原先传入 `&SettingsState` 的位置替换为 `&SettingsStore`（或通过 `controller.parts_mut()` 同步取出 `(&mut SettingsStore, &mut SettingsViewState, &SettingsRegistry)`）。
   - 使用 `SettingsSystemBuilder` 声明启用的内置模块、自定义 `SettingDefinition` 与可选 Bridge（`ShortcutsBridge` / `DiagnosticsBridge` / `McpSettingsBridge` / `SystemIntegrationBridge`）。
