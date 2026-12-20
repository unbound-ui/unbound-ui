---
id: 2026-12-17-select-disabled-reason-and-rebound-guard
kind: breaking
crates:
  - unbound-widgets
  - unbound-settings-core
  - unbound-app
  - unbound-settings
adrs:
  - ADR-0106
  - ADR-0136
  - ADR-0138
summary: 补齐 Select/ComboBox/SelectOption 选项级禁用原因与全链路拦截、弹窗内托管 Tooltip 白名单、受控 Select 回弹诊断计数、设置反序列化零静默吞错与全量 store_set_* typed setter。
verification:
  - cargo nextest run -p unbound-app --test integration_c -E 'test(/select/) | test(/settings/)'
  - cargo nextest run -p unbound-settings --lib --tests
  - cargo check -p showcase --bin showcase
---

## 变更摘要

- **`unbound-widgets` — `SelectDesc` 与 `ComboItem` 选项级禁用原因（向后兼容）**：
  - `SelectDesc` 新增 `disabled_reasons: BTreeMap<usize, String>`、链式构造 `SelectDesc::with_disabled_option_reason(index, reason)`（自动将 `index` 加入 `disabled_options`）与查询方法 `SelectDesc::option_disabled_reason(index) -> Option<&str>`；
  - `ComboItem` 新增 `disabled_reason: Option<String>` 与链式方法 `ComboItem::with_disabled_reason(reason)`（自动置 `disabled = true`）；
  - `SelectState::step` / `SelectState::commit(&desc)` / `SelectSearchState::commit(&desc)` 统一校验选项禁用态（`commit` 签名由 `commit(&mut self)` 升级为 `commit(&mut self, desc: &SelectDesc)`），键盘导航自动跳过禁用项且禁止提交禁用项。
- **`unbound-settings-core` — `SelectOption` 声明式禁用契约（向后兼容）**：
  - `SelectOption` 新增 `#[serde(default)] pub disabled: bool` 与 `#[serde(default, skip_serializing_if = "Option::is_none")] pub disabled_reason: Option<LocalizedText>`，及链式方法 `with_disabled(bool)` / `with_disabled_reason(LocalizedText)`；
  - `unbound-settings` 声明式渲染 `ControlSpec::Select` 与 `SettingsActionDecoder` 完整透传并拦截禁用选项。
- **`unbound-app` — 运行时禁用全链路拦截、Tooltip 白名单、受控回弹诊断与点击鲁棒性**：
  - `render_open_select_popups`、`select_action` / `select_action_with_layout`、`handle_select_option_click` 与 `handle_a11y_set_value` 全链路拦截禁用选项（不关窗、不改值、不派发 Action、清理残留旧 Action），同时保留指针 hover 命中区并经 `has_tooltip_blocking_overlay_for_anchor` 白名单在弹窗上方稳定展示 `disabled_reason` 托管 Tooltip；
  - `AppEvent::Click` 命中可用 `Select` 选项后保持 `ctx.is_widget_consumed() == false`，确保遵循 `is_widget_consumed()` 守卫的宿主 `reduce` 正常接收事件；
  - `AppRuntime` 新增受控 `Select` 回弹检测（结构化 `tracing::warn!` + 公开诊断计数 `AppRuntime::select_controlled_rollback_count(&self) -> u64`，对非受控 `Select` 零误报）；
  - 对展开的 `Select` 弹窗内跨目标选项点击放行 `single_click_cooldown_ms`，并对起止点落在同一可用选项内的微抖动 `DragEnd` 兜底提交。
- **`unbound-settings` — 设置序列化契约加固、零静默吞错与公开 `store_set_*` typed setter**：
  - `PresentSyncModeRepr::StrictVSync` 显式规范为 `#[serde(rename = "strict_vsync", alias = "strict_v_sync")]`，兼容历史持久化数据并锁定全量 `snake_case` 枚举 wire 快照；
  - 移除反序列化静默 `.unwrap_or_default()`，改为字段级容错、结构化 `tracing::warn!` 与可观测计数 `settings_deserialize_error_count()` / `reset_settings_deserialize_error_count()`；
  - 补齐全部内置设置公开 `store_set_*` typed setter（封装 `_ui_appearance` / `_ui_background` / `_ui_prompts` 扩展命名空间与单位换算），并在背景页与显示/性能页接入纯框架上下文条件禁用与 5-locale `disabled_reason`。

## 迁移步骤

1. **直接调用 `SelectState::commit` 或 `SelectSearchState::commit` 时，传入 `&SelectDesc`**：

```rust
// 变更前：
let committed = select_state.commit();
let search_committed = select_search_state.commit();

// 变更后：
let committed = select_state.commit(&desc);
let search_committed = select_search_state.commit(&desc);
```

2. **下游声明不可用下拉选项时，改用 `with_disabled_option_reason` / `ComboItem::with_disabled_reason` / `SelectOption::with_disabled_reason`**：

```rust
let desc = SelectDesc::new(rect, options)
    .selected(current_idx)
    .with_disabled_option_reason(1, "Current display does not support Immediate present");
```

3. **下游同步内置设置到 `SettingsStore` 时，统一改调公开 `store_set_*` typed setter（禁止手拼 `_ui_*` 私有键或重复做单位换算）**：

```rust
use unbound_settings::{
    store_set_backdrop_preference, store_set_background_settings, store_set_corner_settings,
    store_set_frame_pacing_config, store_set_motion_settings, store_set_surface_style,
    store_set_tab_sizing,
};
```

4. **下游集成测试与 QA 门禁接入零回弹与零反序列化错误强断言**：

```rust
assert_eq!(runtime.select_controlled_rollback_count(), 0);
assert_eq!(unbound_settings::settings_deserialize_error_count(), 0);
```
