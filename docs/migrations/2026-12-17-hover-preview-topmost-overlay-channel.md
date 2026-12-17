---
id: 2026-12-17-hover-preview-topmost-overlay-channel
kind: breaking
crates:
  - unbound-abi
  - unbound-widgets
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0126
  - ADR-0133
summary: 固化 ZBand::TopMost 高低子段单一真源常量并新增 OverlayKind::HoverPreview 顶层交互非阻断通道，将 TabHoverPreviewCard 切换至 OverlaySurface::hover_preview 并提供单一真源 TabHoverPreviewCardDesc::overlay_entry 构造器。
verification:
  - cargo clippy --no-deps -p unbound-abi -p unbound-widgets -p unbound-app --lib --tests -- -D warnings
  - cargo nextest run -p unbound-abi -p unbound-widgets --lib --tests
  - cargo nextest run -p unbound-app --lib --tests -E 'test(hover_preview) | test(tab_hover_preview) | test(overlay_layer_z)'
  - just gate-check
---

## 变更摘要

- **`unbound-abi` — `ZBand::TopMost` 单一真源高低子段常量**：
  - 新增 `ZBand::TOP_MOST_LOW_MAX = 61_999`、`ZBand::TOP_MOST_TOOLTIP_BASE = 62_000` 与 `ZBand::TOP_MOST_TOOLTIP_MAX = 64_899`（`TOP_MOST_MAX - TOP_MOST_STRIDE`）；
  - 低段 `60_000..=61_999` 服务 `Toast` 与 `HoverPreview`，高段 `62_000..=64_899` 服务 `Tooltip`（按 `TOP_MOST_STRIDE = 100` 递增），`ViewBuilder::overlay_layer_z` 与 `SceneCollector::allocate_overlay_z` 共同消费同一套常量，严格保证 `Z(Tooltip, 62_000+) > Z(HoverPreview, 60_000) > Z(Modal, 50_000+) > Z(Popup/Menu, 10_000+) > Z(WindowOverlay/FloatingChrome, 1_000..=9_999) > Z(Flow, 0..=999)`。
- **`unbound-widgets` & `unbound-app` — 一等变体 `OverlayKind::HoverPreview` 与行为修复**：
  - 新增 `OverlayKind::HoverPreview`、`OverlayEntry::hover_preview(node, anchor, bounds)`、`OverlaySurface::hover_preview(key, bounds)` 与 `TabHoverPreviewCardDesc::overlay_entry(&self, overlay_node, anchor_node) -> OverlayEntry`；
  - `emit_tab_hover_preview_card` 切换至 `OverlaySurface::hover_preview` 并内部复用 `desc.overlay_entry(...)`，完整保留 Interactive Bridge 命中热区（非 `POINTER_THROUGH`）与 `DEFAULT_PRE_OVERLAY_Z_CUTOFF (1_000)` 预浮层 ROI 捕获自动排除不变量；
  - 同步修复 `OverlayStack::peek_outside_cascade`（对 `HoverPreview` 透明跳过，不截断下层 `Popover`/`Menu` 轻关闭且不越权关闭预览）与 `AppRuntime::open_overlay`（改用 `entry.kind.blocks_tooltips()` 避免打开非阻断浮层时误杀托管 `Tooltip`）。

## 迁移步骤

1. **补齐下游对 `OverlayKind` 的穷举 `match`（若有）**：
   - 将 `OverlayKind::HoverPreview` 归入非阻断浮层分支（不抢焦、不抑制 `Tooltip`、不阻断滚轮、不触发轻关闭或 `Esc` 关闭，且保留命中热区而非纯鼠标穿透）。
2. **标签页悬停预览宿主改用单一真源 `TabHoverPreviewCardDesc::overlay_entry`**：

```rust
// Before（手工构造 OverlayEntry::floating_chrome 会落入 WindowOverlay 1_000，易被高优先级浮动抽屉遮挡）
let mut entry = OverlayEntry::floating_chrome(overlay_key, rect);
entry.geometry_anchor = Some(anchor_key);
entry.lifecycle_anchor = Some(anchor_key);
ui.overlay_layer(overlay_key, entry, |ov| { /* ... */ });

// After（统一落入 ZBand::TopMost 低段 60_000，压过 WindowOverlay 浮动抽屉并低于 Tooltip 62_000+）
let entry = desc.overlay_entry(overlay_key, anchor_key);
ui.overlay_layer(overlay_key, entry, |ov| { /* ... */ });
```

3. **同步设计指南投影（若下游镜像了 `unbound-ui-design-guide`）**：
   - 同步更新 `overlays-and-floating-chrome.md` 以包含 `OverlayKind::HoverPreview` 与 `ZBand::TopMost` 高低子段分层表。
