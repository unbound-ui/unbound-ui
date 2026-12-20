---
id: 2026-12-20-context-menu-wiring-and-devtools-default
kind: behavior-change
crates:
  - unbound-settings-core
  - unbound-settings
  - unbound-app
  - showcase
adrs:
  - ADR-0073
  - ADR-0074
summary: 对齐 DevToolsAccessPolicy::default() 为 AlwaysEnabled（映射 DevToolsPolicy::Enabled），新增 BuiltinTextContextMenuMode::SystemOnly 无文本组件系统组右键兜底，将 FrameTextArena 改为同帧共存追加并补齐非 UiWorld 投影树节点截图回退与 Showcase 文本 Arena 回传和策略同步。
verification:
  - python3 scripts/check_migration_snippets.py
  - cargo nextest run -p unbound-settings --lib
  - cargo nextest run -p unbound-app --lib --tests selectable_notice_text
  - cargo nextest run -p showcase --bin showcase focus_navigation_tests
---

## 变更摘要

- **`DevToolsAccessPolicy::default()` 对齐 ADR-0074 §1**：在 `unbound-settings-core` 中将 `DevToolsAccessPolicy::default()` 由 `OnDemand`（`HotkeyOnly`）调整为 `AlwaysEnabled`（映射 `DevToolsPolicy::Enabled`），使接入设置中心的宿主默认 `injects_context_menu_item()` 为 `true`，与 `AppRuntime` / `AppConfig` 保持一致。
- **`BuiltinTextContextMenuMode::SystemOnly` 与 `target == None` 兜底**：移除无 `HitRegion` 右键分支对 `last_frame_text_arena.hit_test` 的硬短路；无文本纯视觉组件或空白卡片在截图/DevTools 策略允许时弹出仅含尾部系统组（`builtin.copy_screenshot` / `devtools.inspect_element`）的右键菜单，显式 `copyable:false` 与密码框仍禁止复制文本。
- **`FrameTextArena` 同帧共存追加与 Showcase 接入**：`view.set_frame_text_arena(...)` 与 `layout_pending/text.rs`（`emit_text` / `emit_text_inline` / `emit_rich_text_line`）统一走共存追加并重映射 `clip_idx`；`apps/showcase` 的 `Canvas` 与 `GalleryApp` 补齐文本 Arena 采集与 `view.set_frame_text_arena(...)` 回传。
- **非 `UiWorld` 回退投影树截图补齐**：`trigger_devtools_node_screenshot` 在 `self.world.find_key(key)` 返回 `None` 时，回退从当前 `DevToolsSnapshot` / `Semantics` 提取 `border_rect` 与 `clip_rect` 并复用 `request_region_screenshot_with_clip_state(...)`。
- **Showcase `DevToolsPolicy` 运行时同步**：`GalleryApp::init` 与设置页 `SettingsEvent::DevToolsPolicyChanged` / `sync_showcase_shell_from_store` 同步调用 `ctx.set_devtools_policy(...)`。

## 迁移步骤

1. **检查依赖 `DevToolsAccessPolicy::default()` 的默认预期**：若下游宿主仍期望默认仅热键启用（隐藏右键系统组菜单），请显式配置：

```rust
// DevToolsAccessPolicy::OnDemand => DevToolsPolicy::HotkeyOnly
// DevToolsAccessPolicy::AlwaysEnabled => DevToolsPolicy::Enabled
```

2. **确认 `BuiltinTextContextMenuMode` 匹配**：如内部工具对 `BuiltinTextContextMenuMode` 做穷举匹配，请补齐新增的 `SystemOnly` 分支。
3. **残余边界说明**：`unbound_ui::run_app` 驱动的轻量 `RunnerHost` 仍不挂载完整右键复制/截图菜单与 DevTools `Elements` 面板，如需完整能力请使用 `AppRuntime` / `FacadeAppAdapter`。
