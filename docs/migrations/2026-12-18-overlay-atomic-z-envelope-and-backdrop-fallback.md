---
id: 2026-12-18-overlay-atomic-z-envelope-and-backdrop-fallback
kind: breaking
crates:
  - unbound-widgets
  - unbound-gpu
  - unbound-app
adrs:
  - ADR-0060
  - ADR-0069
  - ADR-0126
summary: 统一布局后发射管线至单一真相源 ZResolver（浮层域严格钳制在 [z_base, z_base + 63] 原子包络内）、对齐 WORKSPACE_Z_WINDOW_CONTENT_OVERLAY = 1020 并抬升 FloatingSurface 避让基线、多段后景超过 MAX_BACKDROP_TIERS(4) 时超限高层自动降级为不透明 Solid 实底，同时扩展 OverlayStackAudit 至 7 项帧级不变量并补充静态门禁与 L3 离屏背景像素断言。
verification:
  - cargo fmt --all -- --check
  - cargo clippy -p unbound-widgets -p unbound-gpu -p unbound-app -p showcase --all-targets --all-features -- -D warnings
  - cargo nextest run --no-tests=fail --profile fast --all-features -p unbound-app --lib --tests -E 'test(overlay_stack_audit) | test(window_content_overlay) | test(overlay_portal_channel) | test(surface_material)'
  - just gate-check
---

## 变更摘要

- **`unbound-widgets` — 常量对齐、超限后景降级与审计记录扩展（#2228 / #2229 / #2230）**：
  - `WORKSPACE_Z_WINDOW_CONTENT_OVERLAY` 从 `660` 统一对齐至 `1020`（与 `WINDOW_CONTENT_OVERLAY_Z_BASE` 单一真相源一致）；`WorkspaceZLayer` 同步调整 `TitleBarControls`（`4 -> 3`）与 `WindowContentOverlay`（`3 -> 4`）的判别值与递增序位；
  - `SceneCollector` 新增 `enforce_backdrop_tier_budget(&mut self) -> usize`，当同帧去重正值 `split_z` 超过 `MAX_BACKDROP_TIERS (4)` 时，保留最低 4 层后景切分并将超限高层对应 `SurfaceChrome` 主底板自动降级为不透明 `Solid`（`Token::ACRYLIC_FALLBACK`、`opacity = 1.0`），严禁错位合入 `tiers[3]`；
  - **`OverlaySurfaceAuditRecord` 新增公开字段 `pub z: u16`**（用于运行期校验常规流 `< PORTAL_Z_BASE` 禁挂 `SurfaceChrome::overlay` 与 `BackdropRequest.z` 对齐）。
- **`unbound-gpu` — 多段后景切分超限安全保护（#2229）**：
  - `plan_tier_backdrop_pyramids`、`plan_frame_backdrop_stats` 与 `frame.rs`（`backdrop_overlay_split_tiers`）不再将超过 `MAX_BACKDROP_TIERS` 的高层 `BackdropRequest` 静默折叠进 `tiers[3]`，配合上游 `SceneCollector::enforce_backdrop_tier_budget` 与 `collect_backdrops_for_theme` 确保高层背景不被中间层图元覆盖。
- **`unbound-app` — 单一真相源 `ZResolver`、避让抬升与 7 项 `OverlayStackAudit`（#2228 / #2230）**：
  - 新增 `layout_pending::z_resolver::ZResolver`，全量收口媒体、程序化表面、画布、地址栏、导航、文本与通用控件的深度解析，取消容器构建期预烘焙绝对 `z`，新增公开函数 `assign_non_overlapping_flyout_tiers_with_floor` 并在 `WindowContentOverlay` 激活时将 `FloatingSurface` 起始基线抬升至 `window_content_overlay.z_index + 128` 以上（同时对 `WindowContentOverlayDesc.z_index` 施加安全上界约束，防止反向截断）；修复非 Portal 容器 `emit_surface_chrome` 覆写 `z = 0` 的缺陷；
  - `OverlayAuditKind` 新增 `CrossLayerPenetration`、`BackdropSplitAlignment` 与 `FlowSurfaceChromeOverlay` 三个变体；`audit_overlay_stack` 纳入 `WindowContentOverlay` 子树原子包络审计、跨层非穿透校验、多段后景 `split_z` 预算/对齐校验及常规流禁挂 `SurfaceChrome::overlay` 硬拦截；
  - `scripts/check_overlay_hygiene.py` 新增 `flow-surface-chrome-overlay` 与 `layout-pending-raw-z-offset` 两条零编译静态门禁，并在 `OffscreenTestHarness` 补充 `WindowContentOverlay` + 5 层并发 Backdrop 的 L3 离屏背景像素断言。

## 迁移步骤

1. **下游若在常规流（`< PORTAL_Z_BASE`）节点上挂载了 `SurfaceChrome::overlay`，请迁移至官方浮层通道或改用 `SurfaceChrome::panel` / `SurfaceChrome::card`**：
   - 运行期 `OverlayStackAudit`（`OverlayAuditKind::FlowSurfaceChromeOverlay`）与静态门禁 `scripts/check_overlay_hygiene.py` 现在会硬拦截常规流使用 `SurfaceChrome::overlay`；
   - 常驻/半常驻悬浮工具条或轻提示请改用 `ViewBuilder::floating_surface`（`FloatingSurfaceDesc`）或 `ViewBuilder::flyout`（`FlyoutDesc`），普通流内卡片/面板请使用 `SurfaceChrome::panel` 或 `SurfaceChrome::card`。

2. **手动字面量构造 `OverlaySurfaceAuditRecord` 或穷尽匹配 `OverlayAuditKind` 的测试代码需同步补齐新增字段/分支**：

```rust
let record = OverlaySurfaceAuditRecord {
    node: 1,
    rect: Rect::new(0.0, 0.0, 160.0, 80.0),
    resolved_fill_opacity: 1.0,
    z: 10_000,
};
```

3. **不再需要针对 `WindowContentOverlay`（旧 `660` 常量）手工编写 `z_index` 偏移补丁**：
   - `WORKSPACE_Z_WINDOW_CONTENT_OVERLAY` 与 `WINDOW_CONTENT_OVERLAY_Z_BASE` 均已统一为 `1020`，且 `FloatingSurface` 会在 `WindowContentOverlay` 激活时自动抬升至 `z_index + 128` 以上，确保浮层背景与文字完整压过覆盖层内所有媒体与文本。
