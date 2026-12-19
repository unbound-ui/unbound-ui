---
id: 2026-12-19-arch-deepening-breaking-changes
kind: breaking
crates:
  - unbound-widgets
  - unbound-app
  - unbound-ui
  - unbound-settings
adrs:
  - ADR-0138
  - ADR-0147
  - ADR-0150
summary: 物理移除旧 OverlayHub/OverlayHubEntry/OverlayHubEscapeOutcome、JsonSettingsStore 及 SettingsActionDecoder 4 个 reorder 浅转发方法，并为 SettingsActionDecoder::sync_text_inputs 新增必传 config: &SettingsViewConfig<'_> 参数。
verification:
  - cargo check --workspace
  - cargo clippy --no-deps -p unbound-widgets -p unbound-app -p unbound-ui -p unbound-settings --lib --tests -- -D warnings
  - 确认下游已将 OverlayHub/OverlayHubEscapeOutcome 迁至 OverlayStack/OverlayManager/OverlayEscapeOutcome、JsonSettingsStore 迁至 FileSettingsPersistence、4 个 reorder 转发调用改直调 SettingsSidebarReorderOps，并为 sync_text_inputs 补传宿主真实 SettingsViewConfig。
---

## 变更摘要

本批架构深化（`#2364` / `#2366` / `#2368` / `#2369`）按零兼容层原则移除以下公开符号并修正一处静默丢弃宿主配置的方法签名：

1. **移除 `OverlayHub` / `OverlayHubEntry` / `OverlayHubEscapeOutcome`（`unbound-widgets`、`unbound-app`）**
   - 从 `unbound_widgets::overlay`、`unbound_widgets` 根 re-export 与 `unbound_app::prelude` 物理移除 `OverlayHub`、`OverlayHubEntry` 与 `OverlayHubEscapeOutcome`（对应 `#2368`，`301627d8`）。
   - 同时在 `unbound_widgets` 根 re-export 与 `unbound_app::prelude` 导出 `OverlayEscapeOutcome` 配合统一 `OverlayStack` / `OverlayManager`。
   - 注：`active_select_popups`、`active_address_bars`、`active_search_boxes` 的外部点击轻退判定与 `OverlayStack` 注销已收拢至 `OverlayManager::dismiss_outside_targets` 统一轻退通道；控件自有的几何、选项与悬停数据载体仍保留在原结构中。

2. **移除 `JsonSettingsStore`（`unbound-ui`）**
   - 从 `unbound_ui::settings`（`crates/unbound-ui/src/settings/mod.rs`）与 `unbound_ui` 门面根 re-export（`crates/unbound-ui/src/lib.rs`）物理移除 `pub struct JsonSettingsStore`（对应 `#2366`，`9589cc7a`）。
   - 统一收口至 `FileSettingsPersistence` / `SettingsPersistenceBackend`（提供 `sync_all` 原子落盘、`.corrupt` 损坏隔离与 `FutureSchemaVersion` 只读拒写保护）。

3. **移除 `SettingsActionDecoder` 4 个 reorder 浅转发方法（`unbound-settings`）**
   - 从 `SettingsActionDecoder`（`crates/unbound-settings/src/view/decoder.rs`）物理移除以下 4 个仅转发 `SettingsSidebarReorderOps` 并触发 `sync_cached_overlays` 的方法（对应 `#2366`，`9589cc7a`）：
     - `handle_reorder_key_event`
     - `handle_reorder_command`
     - `handle_reorder_pointer_move`
     - `handle_reorder_pointer_up`

4. **变更 `SettingsActionDecoder::sync_text_inputs` 签名（`unbound-settings`）**
   - 新增必传参数 `config: &SettingsViewConfig<'_>`，修复此前内部伪造 `SettingsViewConfig::default()` 静默丢弃宿主配置的问题（对应 `#2366`，`9589cc7a`）。

## 迁移步骤

1. **`OverlayHub` / `OverlayHubEntry` / `OverlayHubEscapeOutcome` → `OverlayStack` / `OverlayManager` / `OverlayEscapeOutcome`**
   - 将原 `use unbound_widgets::overlay::{OverlayHub, OverlayHubEntry, OverlayHubEscapeOutcome};` 或 `use unbound_app::prelude::{OverlayHub, OverlayHubEntry, OverlayHubEscapeOutcome};` 替换为 `OverlayStack`、`OverlayEntry` 与 `OverlayEscapeOutcome`。
   - 原 `OverlayHubEscapeOutcome::Dismiss(entry)` 替换为 `OverlayEscapeOutcome::Dismiss { id, .. }`，`SwallowedByStrongModal` 与 `PassThrough` 分支语义保持一致。
   - 移除对 `OverlayHub` 实例的独立登记与逃生路由，统一通过 `OverlayStack` / `OverlayManager` 管理浮层与 Esc 轻退。

2. **`JsonSettingsStore` → `FileSettingsPersistence`**
   - Before：`let store = JsonSettingsStore::new(path);`
   - After：`let backend = FileSettingsPersistence::new(path);`（或经 `SettingsPersistenceBackend` trait 注入 `SettingsController`）。

3. **`SettingsActionDecoder` reorder 转发方法 → 直调 `SettingsSidebarReorderOps`**
   - Before：
     ```rust
     // Before
     let out = SettingsActionDecoder::handle_reorder_key_event(key, modifiers, ctx, view_state, registry, config);
     let out = SettingsActionDecoder::handle_reorder_command(command_id, ctx, store, view_state, registry, config);
     let out = SettingsActionDecoder::handle_reorder_pointer_move(pos, ctx, store, view_state, registry, config, dt_secs);
     let out = SettingsActionDecoder::handle_reorder_pointer_up(pos, ctx, store, view_state, registry, config);
     ```
   - After（按需紧跟 `SettingsSidebarReorderOps::sync_cached_overlays(ctx, view_state, config)`）：
     ```rust
     // After
     let out = SettingsSidebarReorderOps::handle_key_event(key, modifiers, ctx, view_state, registry, config);
     SettingsSidebarReorderOps::sync_cached_overlays(ctx, view_state, config);

     let out = SettingsSidebarReorderOps::handle_reorder_command(ctx, view_state, registry, config, command_id);
     SettingsSidebarReorderOps::sync_cached_overlays(ctx, view_state, config);

     let out = SettingsSidebarReorderOps::handle_pointer_move(ctx, view_state, registry, config, pos, dt_secs);
     SettingsSidebarReorderOps::sync_cached_overlays(ctx, view_state, config);

     let out = SettingsSidebarReorderOps::handle_pointer_up(ctx, view_state, registry, config, pos);
     SettingsSidebarReorderOps::sync_cached_overlays(ctx, view_state, config);
     ```

4. **`SettingsActionDecoder::sync_text_inputs` 补传宿主配置**
   - Before：
     ```rust
     // Before
     SettingsActionDecoder::sync_text_inputs(ctx, view_state, registry);
     ```
   - After：
     ```rust
     // After
     SettingsActionDecoder::sync_text_inputs(ctx, view_state, registry, config);
     ```

## 验证要点

- 执行 `node .agents/skills/dependency-migrate/scripts/migration-ledger.mjs lint --dir docs/migrations` 确认 Frontmatter 合法。
- 下游适配完成后执行 `cargo check --workspace` 与相关 `clippy` / `nextest` 回归检查。
