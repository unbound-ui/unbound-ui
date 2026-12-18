---
id: 2026-12-18-auto-download-update-preferences
kind: breaking
crates:
  - unbound-settings-core
  - unbound-settings
  - unbound-updater-ui
adrs:
  - "0121"
summary: 为更新偏好模型、设置事件、持久化写入、AppUpdaterConfig 与 AppUpdaterRuntime::update_preferences 新增 `auto_download: bool`（默认 `false`），落地后台静默自动下载、影子保底追新、同源暂存完整性复验、跨进程文件锁与 ADR-0121 静默视觉投影分层。
verification:
  - python3 scripts/check_migration_snippets.py
  - python3 scripts/check_adr_refs.py
  - cargo fmt --check
  - just gate-check
  - cargo clippy -p unbound-settings-core -p unbound-settings -p unbound-updater-ui -p showcase --all-targets -- -D warnings
  - cargo nextest run -p unbound-settings-core -p unbound-settings
  - cargo nextest run -p unbound-updater-ui
  - cargo nextest run -p showcase --test integration updater
---

## 变更摘要

- **`unbound-settings-core` / `unbound-settings` — 自动下载更新偏好与设置项扩展（#2210）**：
  - `UpdatesSection`（保留 `#[serde(default)]`，旧配置文件缺省自动反序列化为 `false`）与 `UpdateSettingsState` 新增 `pub auto_download: bool`（默认值 `false`）；
  - `SettingsEvent::UpdateSettingsChanged` 新增 `auto_download: bool` 负载字段；
  - `store_set_update_settings` 新增 `auto_download: bool` 参数（位于 `auto_check` 与 `apply_on_exit` 之间）；
  - 设置页 `Updates` 模块新增 5 语种「自动下载更新」开关与 `updates.auto_download` 搜索索引，并在 `ManagedReadOnly` 权限形态下置灰禁用 `auto_download` 与 `apply_on_exit`。
- **`unbound-updater-ui` — 暂存完整性同源复验、跨进程锁与后台自动下载状态机（#2211 / #2212）**：
  - `AppUpdaterConfig` 新增 `pub auto_download: bool`（默认 `false`），`AppUpdaterConfig::with_lifecycle_flags(auto_check, auto_download, apply_on_exit)` 扩展为 3 参签名，并新增 `AppUpdaterConfig::with_auto_download(bool)` 与 `AppUpdaterConfig::with_auto_download_retry_delays(Vec<Duration>)`；
  - `AppUpdaterRuntime::update_preferences(channel, auto_check, auto_download, apply_on_exit)` 扩展为 4 参签名，支持运行期动态开关响应、渠道切换失效旧暂存以及 `ResetRequested` / `ResetAllConfirmed` / `ResetDomainConfirmed` 重置同步；
  - 新增 `AppUpdaterRuntime::is_background_download()` / `UpdateSettingsBridge::is_background_download()` 与 `AppUpdaterRuntime::staged_ready()`，落地 ADR-0121 后台自动下载静默横幅抑制、有界可中断退避重试、影子保底追新及重启/退出前同源 5 步暂存完整性复验。
- **`apps/showcase` — 标杆壳层静默投影与 Tooltip 适配（#2213）**：
  - 侧边栏更新徽标在后台自动下载期呈现轻量 `Progress` 进度环及带版本/百分比信息的本地化悬停 Tooltip，静默失败降级回 `AvailableDot` 保留版本号提示，就绪 `ReadyToRestart` 放行全宽横幅；同步修订 ADR-0121 与 `GLOSSARY.md`。

## 破坏性 API 前/后对比

### 1. 更新偏好结构体与 `store_set_update_settings`

```rust
// Before
let section = UpdatesSection {
    channel: UpdateChannel::Stable,
    auto_check: true,
    apply_on_exit: true,
};
store_set_update_settings(store, &channel, auto_check, apply_on_exit);

// After
let section = UpdatesSection {
    channel: UpdateChannel::Stable,
    auto_check: true,
    auto_download: false,
    apply_on_exit: true,
};
store_set_update_settings(store, &channel, auto_check, auto_download, apply_on_exit);
```

### 2. `SettingsEvent::UpdateSettingsChanged` 与 `AppUpdaterRuntime::update_preferences`

```rust
// Before
match event {
    SettingsEvent::UpdateSettingsChanged {
        channel,
        auto_check,
        apply_on_exit,
    } => {
        runtime.update_preferences(channel.clone(), *auto_check, *apply_on_exit);
    }
    _ => {}
}

// After
match event {
    SettingsEvent::UpdateSettingsChanged {
        channel,
        auto_check,
        auto_download,
        apply_on_exit,
    } => {
        runtime.update_preferences(
            channel.clone(),
            *auto_check,
            *auto_download,
            *apply_on_exit,
        );
    }
    _ => {}
}
```

### 3. `AppUpdaterConfig::with_lifecycle_flags` 与独立构建器

```rust
// Before
let config = AppUpdaterConfig::new(repo, app_name, current_version, updater_bin)
    .with_lifecycle_flags(auto_check, apply_on_exit);

// After
let config = AppUpdaterConfig::new(repo, app_name, current_version, updater_bin)
    .with_lifecycle_flags(auto_check, auto_download, apply_on_exit);

// 若仅需单独覆写自动下载开关（其余生命周期标志沿用默认）：
let config_default = AppUpdaterConfig::new(repo, app_name, current_version, updater_bin)
    .with_auto_download(false);
```

## 迁移步骤

1. **补齐结构体字面量与模式解构**：所有显式构造或解构 `UpdatesSection`、`UpdateSettingsState` 与 `SettingsEvent::UpdateSettingsChanged` 的下游桌面宿主应用需补齐 `auto_download` 字段（推荐默认值 `false`，避免升级后未经用户授权触发后台下载）；既有磁盘配置文件因 `UpdatesSection` 保持 `#[serde(default)]` 可零迁移反序列化。
2. **更新持久化与运行时偏好同步调用**：
   - 将 `store_set_update_settings(store, &channel, auto_check, apply_on_exit)` 升级为 `store_set_update_settings(store, &channel, auto_check, auto_download, apply_on_exit)`；
   - 将 `AppUpdaterConfig::with_lifecycle_flags(auto_check, apply_on_exit)` 升级为 `with_lifecycle_flags(auto_check, auto_download, apply_on_exit)`；
   - 将 `AppUpdaterRuntime::update_preferences(channel, auto_check, apply_on_exit)` 升级为 4 参调用。
3. **对齐 ADR-0121 侧栏徽标与横幅投影**：直接消费 `UpdateSettingsBridge::banner_snapshot()` 与 `badge_snapshot()` 的下游桌面宿主应用可自动获得后台自动下载横幅抑制与静默失败降级 `AvailableDot`；建议同时将侧栏徽标悬停 Tooltip 接入 `badge_snapshot()` 与 `is_background_download()`，以便在后台自动下载期呈现目标版本与实时百分比。
4. **确认设置重置路径透传至桥接器**：确保宿主将 `SettingsEvent::ResetRequested`、`ResetAllConfirmed` 与 `ResetDomainConfirmed` 正常转发给 `UpdateSettingsBridge::handle_event`，以便重置设置后自动将 `auto_download: false` 回推至 `AppUpdaterRuntime`。
