---
id: 2026-12-21-hover-preview-global-island-and-layer-sot
kind: breaking
crates:
  - unbound-abi
  - unbound-widgets
  - unbound-app
adrs:
  - ADR-0147
  - ADR-0073
summary: 将 OverlayKind::HoverPreview 从 GlobalNotice 迁回 GlobalIsland，建立 OverlayKind 层段与语义单一真值表，收口模态屏障与同手势防重开令牌，并向 AppContext 暴露悬停预览抑制状态。
verification:
  - cargo check -p unbound-abi -p unbound-widgets -p unbound-app --tests
  - cargo check -p showcase --bin showcase
  - cargo test -p unbound-abi -- layer
  - cargo test -p unbound-widgets -- overlay
  - cargo test -p unbound-app --lib -- layer_allocator overlay_manager global_overlay_z_total_order
  - cargo clippy -p unbound-abi -p unbound-widgets -p unbound-app --lib -- -D warnings
---

## 变更摘要

- **`unbound-widgets` — `OverlayKind` 单一真值表与 `HoverPreview` 层段迁回**：
  - 在 `OverlayKind` 上新增 `default_layer_tier`、`default_layer_kind`、`has_focus_scope`、`occludes_lower_dismiss_targets` 单一真值方法；
  - 将 `OverlayKind::HoverPreview` 的默认层段从 `LayerTier::GlobalNotice`（Tier 5）迁回 `LayerTier::GlobalIsland`（Tier 3），严格位于 `TransientPopup`（`Menu` / `Popover`，Tier 4）下方、高于 `ImmersiveStage`（Tier 2）。
- **`unbound-app` — 悬停预览自动抑制、模态屏障与防重开令牌收口**：
  - `OverlayManager` 新增 `should_suppress_hover_preview()`、`top_modal_barrier_z(...)`、`record_dismissed_gesture(...)`、`is_click_blocked_by_dismiss(...)`、`clear_dismissed_gesture()`；
  - `AppContext` 新增只读查询 `should_suppress_hover_preview(&self) -> bool`（任意活跃 `Menu` / `Popover` / `Modal` 打开时为 `true`）；
  - `WorkspaceWindowShell::is_hover_preview_suppressed()` 同步纳入 `has_open_context_menu()`。
- **`unbound-abi` — 简化 `LayerDepth::tier` 内部饱和深度计算**：
  - 抽取 `tier_default_saturated_z` 常量函数并补充 `slot: u8` 文档边界说明。

## 迁移步骤

1. 下游应用中如有针对 `OverlayKind::HoverPreview` 的测试断言仍校验 `LayerTier::GlobalNotice` / `GLOBAL_NOTICE_BASE`，请同步更新为 `LayerTier::GlobalIsland` / `GLOBAL_ISLAND_BASE`。
2. 下游托管悬停预览会话（`HoverPreviewSession`）在计算外部抑制态时，建议同时接入 `ctx.should_suppress_hover_preview()`，确保任意 `Menu` / `Popover` / `Modal` 打开时立即收起悬停预览卡片。
