---
id: 2026-12-16-installer-artifacts-settings-and-bridge
kind: new-system
crates:
  - unbound-settings
  - unbound-installer-bridge
  - unbound-ui
adrs:
  - ADR-0135
summary: 新增条件内置设置模块 BuiltinSettingsModule::Installation 与零重依赖运行时桥接 crate unbound-installer-bridge，安装态零样板自动显现、便携/开发态零开销隐身。
verification:
  - cargo check --workspace
  - 若下游对 BuiltinSettingsModule 或 SettingsEvent 有穷尽 match，确认已补齐 Installation 与 InstallArtifact* 分支。
  - 验证非安装态（无 .unbound-installer-receipt.json）不拉起子进程且自动隐藏安装模块。
---

## 变更摘要

- **条件内置设置模块（`unbound-settings`，Layer 1 纯内存零 I/O）**：
  - 新增 `BuiltinSettingsModule::Installation`（标记 `conditional = true`，默认位于侧栏 `System` 区、`Updates` 之上），以及纯内存模型 `InstallArtifactsState`、`InstallArtifactDescriptor` 和 5 个 `SettingsEvent::InstallArtifact*` 强类型事件。
  - `SettingsRegistry::project_sidebar` 保持既有签名兼容并默认过滤未激活条件模块，新增 `project_sidebar_for_state` 供显式状态投影。
- **零重依赖桥接层（`unbound-installer-bridge`，Layer 2）**：
  - 仅依赖标准库、`serde`、`serde_json` 与 `unbound-settings`（零 Win32 FFI、与 `updater` feature 解耦），提供 `InstallArtifactsBackend`、`DefaultInstallArtifactsBackend`、`InstallArtifactsRuntime` 与 `InstallArtifactsSettingsBridge`。
  - 后台探测首步仅对 `exe_dir/.unbound-installer-receipt.json` 执行单次 `metadata()` 检查，缺失时立即返回而不拉起任何子进程；支持 Windows `PerMachine` 暂存草稿单次 UAC 批处理与未知扩展产物前向降级。
- **`unbound-ui` 门面零样板助手**：默认重导出 `unbound-installer-bridge` 及 `create_default_install_artifacts_bridge`、`bind_install_artifacts_wake`、`route_settings_event_with_install_artifacts`。

## 迁移步骤

1. **补齐 `BuiltinSettingsModule` 与 `SettingsEvent` 穷尽匹配（如宿主存在全量 match）**：

```rust
// After: 若宿主对 BuiltinSettingsModule 有穷尽 match，补齐 Installation 分支
BuiltinSettingsModule::Installation => { /* 默认由内置模块渲染 */ }
```

2. **在宿主应用接入零样板安装产物桥接（若应用通过 `unbound-installer` 分发）**：

```rust
use unbound_ui::{
    bind_install_artifacts_wake, create_default_install_artifacts_bridge,
    route_settings_event_with_install_artifacts,
};

let mut install_bridge = create_default_install_artifacts_bridge();
bind_install_artifacts_wake(&install_bridge, event_sender.clone());

// 在设置事件处理循环中透传：
route_settings_event_with_install_artifacts(
    &mut install_bridge,
    &event,
    &mut settings_state,
);
```

3. **不需要安装产物模块的宿主**：可无需任何操作（无收据时自动零开销隐身），或通过 `SettingsRegistry::with_default_modules().without_module(BuiltinSettingsModule::Installation)` 显式裁剪。

## 验证要点

- 执行 `cargo check --workspace` 确认枚举匹配与桥接接线编译通过。
- 在开发态/便携态启动应用确认侧栏不显示「安装」模块且无子进程开销；在安装态或沙箱态验证开关、修复与 `PerMachine` 批量应用流程。
