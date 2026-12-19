---
id: 2026-12-19-context-menu-screenshot-and-devtools-capture
kind: breaking
crates:
  - unbound-devtools
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0073
summary: 新增 ContextMenuScreenshotPolicy 三态策略与右键菜单尾部框架系统组（builtin.copy_screenshot → devtools.inspect_element）；为 DevTools 新增 DevToolsAction::CopySelectedScreenshot、DevToolsContextAction::CopyNodeScreenshot 与 DevToolsHitTarget::CopyScreenshotButton；补齐 ClipboardProvider 图片写入能力对接与双语 DevToolsStrings::copy_screenshot。
verification:
  - python3 scripts/check_migration_snippets.py
  - cargo clippy --no-deps -p unbound-devtools -p unbound-app -p unbound-ui --all-targets -- -D warnings
  - cargo nextest run -p unbound-devtools -p unbound-app context_menu
---

## 变更摘要

- **`ClipboardProvider` 与截图策略**：对接图片剪贴板写入能力，在 `unbound-app` 新增公开枚举 `ContextMenuScreenshotPolicy::{FollowDevTools, Always, Disabled}`（默认 `FollowDevTools`），于 `AppConfig`、`AppContext`、`AppRuntime` 暴露读写接口并在 `unbound-ui` Facade 重导出。
- **右键菜单尾部系统组**：`emit_context_menu` 在所有右键菜单尾部幂等追加单个框架系统组 `[separator]` → `builtin.copy_screenshot`（受策略控制）→ `devtools.inspect_element`（受 `DevToolsPolicy::injects_context_menu_item()` 控制），按 `MenuItemId` 去重并共享单次 `place_adaptive_popup` 布局计算。
- **容器边界解析防全屏溢出**：点击 `builtin.copy_screenshot` 时沿祖先链向上解析至首个语义/控件容器边界（`Card`/`SettingsCard`/`SettingsExpander`/`Notice`/`InfoBar` 等），严禁回退至窗口根容器或整页大滚动视图。
- **DevTools 双入口（破坏性枚举扩展）**：
  - `DevToolsAction` 新增 `CopySelectedScreenshot`
  - `DevToolsContextAction` 新增 `CopyNodeScreenshot`
  - `DevToolsHitTarget` 新增 `CopyScreenshotButton`
  - 新增 `BUILTIN_COPY_SCREENSHOT_MENU_ID = "builtin.copy_screenshot"` 与 `devtools_copy_screenshot_key()`
  - 目标 `clipped_out` 或空矩形时菜单项/按钮禁用并提示本地化错误反馈

## 迁移步骤

1. **补齐枚举穷举 `match`**：若下游代码对 `DevToolsAction`、`DevToolsContextAction` 或 `DevToolsHitTarget` 进行了穷举匹配，请补齐新增分支：

```rust
// DevToolsAction::CopySelectedScreenshot
// DevToolsContextAction::CopyNodeScreenshot
// DevToolsHitTarget::CopyScreenshotButton
```

2. **按需配置右键菜单截图策略**：默认 `ContextMenuScreenshotPolicy::FollowDevTools` 无需改动；如需独立控制，可通过 `AppConfig::with_context_menu_screenshot_policy(...)` 或 `AppContext::set_context_menu_screenshot_policy(...)` 显式设置。
