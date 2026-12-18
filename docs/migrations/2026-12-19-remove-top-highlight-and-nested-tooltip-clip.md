---
id: 2026-12-19-remove-top-highlight-and-nested-tooltip-clip
kind: behavioral
crates:
  - unbound-theme
  - unbound-widgets
  - unbound-app
adrs:
  - "0085"
  - "0128"
summary: 移除全局浮层/面板/卡片顶部 1px 浮雕高光线（保留 0 透明度占位维持 24 态 stable_shape），清理 SurfaceChrome 死分支并收紧 conformance 断言，同时修复嵌套 Tooltip 被外层 overlay_pending_ranges 吞并裁剪的问题并补充回归单测。
verification:
  - cargo clippy --no-deps -p unbound-theme -p unbound-widgets -p unbound-app --lib --tests -- -D warnings
  - cargo nextest run -p unbound-theme --lib -E 'test(surface)'
  - cargo nextest run -p unbound-widgets --lib -E 'test(settings_card) | test(surface_chrome)'
  - cargo nextest run -p unbound-widgets --test integration win11_settings_conformance
  - cargo nextest run -p unbound-app --lib -E 'test(nested_tooltip_range_inside_outer_overlay_is_not_swallowed_and_keeps_top_z)'
  - cargo nextest run -p unbound-app --test integration_b surface_material_system
---

# 2026-12-19 移除全局浮层/面板/卡片顶部 1px 浮雕高光线并修复嵌套 Tooltip 裁剪

## 变更概要

1. **移除全局顶部 1px 浮雕高光线（bevel / top highlight）**：
   - `crates/unbound-theme/src/surface.rs`：将 `Acrylic` / `Translucent` 风格下 `SurfaceRole::Overlay` 与 `SurfaceRole::Panel` 的 `top_highlight_token` 统一改为 `Token::NONE`（覆盖所有通知、Toast、弹层、抽屉、浮窗与 `settings_preview_card`）。
   - `crates/unbound-widgets/src/docking_overlay.rs`：移除手写 1px `CARD_BORDER_HOVER_TOP` 顶边条带。
   - `crates/unbound-widgets/src/settings_card.rs` 与 `crates/unbound-widgets/src/settings_expander.rs`：将 `top_highlight` 透明度固定为 `0.0`（保留图元占位以维持 24 态 `stable_shape` 图元数恒定）。
2. **修复嵌套浮层（Tooltip）被外层 `overlay_pending_ranges` 吞并裁剪**：
   - `crates/unbound-app/src/lib.rs`：浮层重排时按区间跨度从外到内计算 `owner[idx]`，确保嵌套在 `Popover` / 抽屉 / 卡片内的 `Tooltip` 不会被外层 range 吞并，从而脱离外层 `PushClip/PopClip` 并回到正确的顶层 Z 序。

## 下游迁移指南

- 无 API 破坏性变更，下游无需修改调用代码。
- 同步本提交后，所有基于 `SurfaceChrome::overlay` / `SurfaceChrome::panel` 的通知、弹层、抽屉与卡片自动去除顶部 1px 浮雕高光线，且卡片/浮层内部触发的托管 `Tooltip` 不再被外层容器裁切。
