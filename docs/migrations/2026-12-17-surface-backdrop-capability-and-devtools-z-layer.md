---
id: 2026-12-17-surface-backdrop-capability-and-devtools-z-layer
kind: breaking
crates:
  - unbound-widgets
  - unbound-devtools
  - unbound-app
  - unbound-ui
adrs:
  - 0126
summary: 为 SurfaceContext 增加背板能力位 supports_backdrop（默认 false）实现无背板通道亚克力自动降级实色，移除已废弃的 acrylic_surface_primitives，为 DevTools 引入强类型单调 DevToolsZLayer 阶梯并透传宿主真实 SurfaceContext。
verification:
  - cargo clippy --no-deps -p unbound-widgets -p unbound-devtools -p unbound-app -p unbound-ui -p showcase --bin showcase -- -D warnings
  - cargo nextest run -p unbound-widgets -p unbound-devtools
  - cargo nextest run -p unbound-app --lib --tests
---

## 变更摘要

- **`unbound-widgets` — `SurfaceContext::supports_backdrop` 能力自降级与 `#[must_use]`**：
  - `SurfaceContext` 新增 `pub supports_backdrop: bool`（`Default` 默认为 `false`）与链式辅助方法 `SurfaceContext::with_supports_backdrop(bool)`；
  - `SurfaceChrome::resolve(ctx)` 在有效材质需要背板通道（`Acrylic`）且 `!ctx.supports_backdrop` 时，自动降级为不透明 `SurfaceStyle::Solid`（`fill_opacity = 1.0`、`backdrop = None`），从根源阻断无背板通道下出现低透明度幽灵底板；
  - `ResolvedSurfaceChrome` 标注 `#[must_use]`，防止调用方在解析后静默丢弃 `backdrop`；
  - 删除无下游引用的遗留辅助函数 `unbound_widgets::acrylic_surface_primitives` 及其 re-export；
  - `SceneCollector::new` 默认初始化 `supports_backdrop: true`，`catalog::probe_widget` 与无背板测试探测路径显式声明 `supports_backdrop: false`。
- **`unbound-ui` — `UiCanvas` 表面上下文透传**：
  - `UiCanvas` 新增 `with_surface_context(SurfaceContext)` 并在主窗口管线中由 `AppContext::surface_context()`（`supports_backdrop: true`）透传真实主题与材质配置。
- **`unbound-devtools` — 强类型 `DevToolsZLayer` 阶梯与宿主主题透传**：
  - 新增并导出单调递增枚举 `DevToolsZLayer`（`PanelBg < Content < Chrome < Handle < SubDropdown < ToolbarDropdown < ContextMenu < ShortcutsOverlay < Toast < Tooltip`，映射至 `65_200..=65_535` 区间），替换 `emit.rs`、`frame_emit.rs`、`vram_emit.rs` 中全部手写 `z_handle + N`，根治 Frame 面板停靠菜单 Z 序倒挂；
  - 消除 `DevToolsWidgetAdapter` 与 `exploded_hud.rs` 硬编码 `SurfaceContext::default()`，`emit_devtools_panel_with_text_ctx` / `emit_exploded_hud_with_text_ctx` 接收并透传宿主 `SurfaceContext`（统一强制 `supports_backdrop: false`），并补充 `emit_devtools_panel_with_surface_context` / `emit_exploded_hud_with_surface_context`。
- **`unbound-app` — 主管线启背板、辅助浮层透传真实主题并降级实色**：
  - `AppContext::surface_context()` 显式设置 `supports_backdrop: true`，保证主窗口正常亚克力毛玻璃不受影响；
  - Docked/Undocked DevTools、Exploded HUD、Inspector 标牌/面板与 Tray 菜单均透传宿主真实 `SurfaceContext` 且关闭 `supports_backdrop: false`。

- **浮层原子 Z 包络、锚点抬升与 `OverlayStackAudit` 帧审计（#2198 / #2199）**：
  - `FlyoutBatchInput` 新增 `anchor_effective_z: Option<u16>`，浮层域（`z_base >= PORTAL_Z_BASE`）所有偏移收敛在 `[z_base, z_base + 63]`，带锚点弹层自动高于锚点有效 Z + 128 且最低落入 `ZBand::POPUP_BASE`；
  - 新增 `OverlayStackAudit` / `OverlayAuditKind` / `OverlayAuditViolation` / `audit_overlay_stack` 与 `AppRuntime::last_frame_overlay_audit()`，`HeadlessTestHarness` 默认启用每帧 4 条浮层硬不变量断言（可通过 `with_overlay_stack_audit(false)` 按需关闭）；
  - `scripts/check_overlay_hygiene.py` 新增 `dropped-backdrop-resolve`、`flyout-window-overlay-downgrade` 与 `devtools-raw-z-offset` 三条静态门禁规则。

## 迁移步骤

1. **构造 `SurfaceContext` 结构体字面量时补齐 `supports_backdrop`（或使用 `..SurfaceContext::default()`）**：

```rust
let ctx = SurfaceContext::default().with_supports_backdrop(true);
```

2. **需要验证亚克力毛玻璃背板通道的独立单测**：显式调用 `.with_supports_backdrop(true)`；无背板通道的辅助浮层保持默认 `supports_backdrop: false` 即可自动降级实色。
3. **直接调用 `emit_devtools_panel_with_text_ctx` / `emit_exploded_hud_with_text_ctx` / `DevToolsWidgetAdapter::new` 时**：传入宿主 `SurfaceContext`（如 `app_ctx.surface_context().with_supports_backdrop(false)`）。
