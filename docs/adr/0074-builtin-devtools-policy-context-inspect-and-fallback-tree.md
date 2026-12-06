# ADR 0074: 内置 UI DevTools 三态策略、上下文菜单检查直达与非 World 视图回退投影树

## 状态

已采纳（2026-12-04）

## 背景

`AppRuntime` 已内置 Chrome 风格 UI DevTools（#667），但在推广至全部桌面应用与 `apps/showcase` 时暴露出四类架构缺口：

1. **缺少策略门控**：热键无条件全局开启，宿主无法在“日常零打扰、热键随时可用”与“完全禁用”之间按需配置。
2. **缺少右键直达入口**：用户只能盲记 `F12` / `Ctrl+Shift+C`，无法像浏览器一样在任意控件上右键「Inspect Element」或 `Shift+右键` 直接锁定目标节点。
3. **非 `World` 混合渲染视图不可检**：部分宿主（如 `apps/showcase`）直接拼接 `SceneCollector` 图元与 `Semantics`/`HitRegion` 而未写入 `UiWorld` 布局子树，导致 DevTools Elements 树仅剩空根节点。
4. **多字形缓存共享 `AtlasSet` 槽位踩踏**：当宿主自持独立 `GlyphCache` 且与 `AppRuntime::glyph_cache` 共同上传至同一 `AtlasSet` 时，两者均从层索引 `0` 分配槽位，开启 DevTools 会相互覆盖字形纹素。

## 决策

1. **三态策略 `DevToolsPolicy`**（默认 `Enabled`）：
   - `Enabled`：热键（`F12` / `Ctrl+Shift+I` / `Ctrl+Shift+C`）、上下文菜单自动追加分隔线与「Inspect Element」（保留语义 ID `devtools.inspect_element`）、以及 `Shift+右键` 直达全部开启。
   - `HotkeyOnly`：仅保留热键（`F12` / `Ctrl+Shift+I` / `Ctrl+Shift+C`）直达，不向业务上下文菜单注入条目，也不拦截 `Shift+右键`，确保面向终端用户的日常菜单与鼠标修饰键交互不受干扰。
   - `Disabled`：关闭热键、`Shift+右键` 与上下文菜单注入，切换至此态时自动关闭已打开面板。
2. **上下文菜单自动注入与零业务串扰**：
   - 运行时在发射 `WidgetSpec::ContextMenu` 时按 `DevToolsPolicy::injects_context_menu_item()` 自动追加保留项，记录右键触发坐标 `inspect_origin`；
   - 点击该保留项由运行时直接关闭菜单并调用 `AppRuntime::inspect_at(inspect_origin)`，绝不向应用派发 `AppEvent::ContextMenuAction`。
3. **非 `World` 视图回退投影树**：
   - 当 `UiWorld` 仅含根节点（`nodes.len() <= 1`）且 `Semantics` 或非调试 `HitRegion` 非空时，`Inspector::build_devtools_snapshot` 自动按 `Semantics` 先序遍历并补充未覆盖应用热区生成结构化 `DevToolsNodeItem` 树与 `DevToolsSelectedDetail`。
4. **字形图集层段隔离（`GlyphCache::set_base_layer`）**：
   - 在 `GlyphAtlas` / `GlyphCache` 引入 `base_layer: u32`（默认 `0`），仅在产出 `AtlasUpdate` 与 `GlyphQuad` 时叠加层偏移，内部 `Atlas` 槽位管理保持 0-based 不变；自持独立字形缓存的宿主通过 `AppRuntime::set_glyph_base_layer(8)` 实现物理层段隔离。

## 权衡与后果

- **正面**：所有 `AppRuntime` 与 `unbound-ui` 门面应用开箱即得一致的 DevTools 能力；非 `World` 混合视图免改布局即可检视与拾取；双字形缓存共享 `AtlasSet` 零纹理踩踏。
- **约束**：宿主若开启 `set_glyph_base_layer(offset)`，须确保 `AtlasSet` 的 R8 与 RGBA8 层数均大于 `offset + max_layers`；上下文菜单保留 ID `devtools.inspect_element` 归框架独占。
