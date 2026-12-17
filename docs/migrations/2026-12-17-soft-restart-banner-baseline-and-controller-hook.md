---
id: 2026-12-17-soft-restart-banner-baseline-and-controller-hook
kind: breaking
crates:
  - unbound-settings-core
  - unbound-settings
  - unbound-ui
adrs:
  - ADR-0138
summary: 升级 SoftRestart 启动基线与精确回退模型（PendingSoftRestartChange / capture_soft_restart_baseline / revert_pending_soft_restart），演进 render_soft_restart_banner 签名接入多语种与防溢出布局，并在 SettingsController 增加初始基线锚定与软重启自动落盘回调钩子。
verification:
  - cargo test -p unbound-settings-core -p unbound-settings -p unbound-ui --lib --tests
  - cargo test -p showcase --lib --tests
  - just gate-check
---

## 变更摘要

- **Layer 0 `unbound-settings-core` 启动基线与精确回退契约**：
  - 新增结构化条目 `PendingSoftRestartChange { key, baseline_value, current_value }` 与查询方法 `SettingsStore::pending_soft_restart_changes()`；
  - 新增 `SettingsStore::capture_soft_restart_baseline(&mut self)`：采集当前已注册 `SoftRestart` 键值为进程启动基线并清空待重启队列；`mark_clean()` 严格仅清 `dirty`，绝不触碰 `pending_soft_restart`；
  - `commit_changes` 基于 `json_values_equivalent` 比对当前值与基线值，支持 `A -> B -> A` 改回原值后自动消退重启提示条；
  - 新增 `SettingsStore::revert_pending_soft_restart(&mut self) -> SettingsPatch`：精确回退至进程启动基线值（而非 `ResetLevel::Item` 出厂默认值），同步更新 `dirty` 并产出变更补丁。
- **Layer 1 `unbound-settings` 提示条签名演进、分级详情与 5 语种 i18n 清零**：
  - `render_soft_restart_banner` 签名直接演进为接收 `locale: Locale` 与 `strings: &SettingsStrings`，移除内置 `ViewBuilder::row_start` 防按钮溢出，支持单项内联值摘要与多项展开/收起明细（新增 `SettingsEvent::SoftRestartDetailsToggled` 与 `SettingsViewState::soft_restart_details_expanded`）；
  - 补齐 `i18n.rs` 5 语种（`EN` / `ZH` / `ZH_TW` / `JA` / `KO`）全部提示条、Header 操作槽、新增模块标题、表单辅助文案与确认弹窗文案；
  - 修复 `SettingsSystemBuilder::register_namespace_default` 判重逻辑，并在默认命名空间注入后同步更新基线而不污染待重启集。
- **Layer 2 `unbound-ui::settings::SettingsController` 初始基线锚定与软重启落盘回调**：
  - `SettingsController::new` / `with_config` / `load_from_file` 构造完成时自动调用 `store.capture_soft_restart_baseline()`，防止启动加载非默认 `SoftRestart` 值触发虚假重启横幅；
  - 新增 `SoftRestartHandler`、`SettingsController::with_soft_restart_handler` 与 `SettingsController::set_soft_restart_handler`；
  - `handle_settings_event` 处理 `SettingsEvent::SoftRestartRequested` 时先自动执行 `self.flush()` 立即落盘防抖脏数据，再触发可选 `on_soft_restart` 回调，并继续向调用方透传该事件。

## 迁移步骤

1. **宿主启动水合完成后采集软重启基线（仅限启动首次水合，运行期轮询同步严禁调用）**：

```rust
// 若直接使用 SettingsStore（非 SettingsController::load_from_file）：
hydrate_store_from_host(&mut store);
store.capture_soft_restart_baseline();
```

2. **将直接调用 `render_soft_restart_banner` 的自定义视图补传 `locale` 与 `strings`**：

```rust
// Before
render_soft_restart_banner(ui, root_key, store, view_state);

// After
let strings = SettingsStrings::for_locale(config.locale);
render_soft_restart_banner(ui, root_key, store, view_state, config.locale, &strings);
```

3. **在 `SettingsController` 接入宿主软重启钩子与精确回退写回**：

```rust
let controller = SettingsController::new(store, backend)
    .with_soft_restart_handler(move || {
        request_graceful_restart();
    });
```

- 收到 `SettingsEvent::SoftRestartRevertRequested` 时，下游若持有外部同步镜像（如宿主配置中心），应以 `store.revert_pending_soft_restart()` 产出的补丁反向写回宿主，防止后续周期快照覆盖回退结果。
