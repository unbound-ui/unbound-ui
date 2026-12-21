---
id: 2026-12-21-custom-theming-three-layer-lut-partition
kind: new-system
crates:
  - unbound-theme
  - unbound-widgets
  - unbound-app
adrs:
  - ADR-0169
summary: 落地三层纯数据自定义外观契约（ControlBehavior 零渲染交互核、StylePatch 稀疏覆写与 Arc<WidgetStyleDefaults> 全局默认表、CustomPaletteSet 成对浅深自定义调色板与 512 项 GPU LUT 静态分区 Token::custom），并统一基础几何 Draw2dColor 与 selectable_text 默认选区令牌。
verification:
  - cargo test --package unbound-theme --lib
  - cargo test --package unbound-widgets --lib -- style_patch control_behavior draw_list selectable_text
  - cargo test --package unbound-app --lib -- theme_driver
  - cargo test --package unbound-app --test integration_c -- custom_theming
  - cargo run --package unbound-app --example 11_custom_theming_minimal -- --headless-check
---

## 变更摘要

- **`unbound-theme`**：保持 512 项 4 KiB GPU LUT（`MAX_TOKENS = 512`）与 `0..=164` 既有槽位冻结，明确划定 `165..=255` 框架预留区与 `256..=511` 应用级自定义令牌区并提供 `Token::custom(offset: u8)`；新增成对纯数据自定义调色板契约 `CustomPaletteSet`（`light`、`dark`、`high_contrast: Option<Palette>`）。
- **`unbound-widgets`**：
  - 将 `Draw2dCommand::{Rect, RoundedRect, Line, Polyline, Circle}` 色值统一升级为 `Draw2dColor`（复用 `From<Token>` 保持存量调用兼容）。
  - 新增零渲染、零 `Token` / `Draw2dCommand` / `taffy` 依赖的纯函数交互核 `ControlBehavior`。
  - 新增 `Copy` 纯数据稀疏覆写结构 `StylePatch` 与 8 控件扁平默认表 `WidgetStyleDefaults`（覆盖 `Button`、`Checkbox`、`Switch`、`Radio`、`Segmented`、`Progress`、`Card`、`TextInput`），确立 `StylePatch > tokens_override > WidgetStyleDefaults > Fluent` 四级确定性优先级。
  - 将 `SelectableTextDesc` 默认 `selection_color` 由 `Token::ACCENT_SOFT` 收敛为 `Token::SELECTION`。
- **`unbound-app`**：
  - `AppContext` 支持运行期热注入/清除 `CustomPaletteSet`（激活期间暂存 `ProductPreset`/`AccentBrand` 变更，清除后自动恢复）与 `Arc<WidgetStyleDefaults>`；`WindowedRunner` 同时支持启动阶段 `with_custom_palettes`，并通过单调递增 `custom_palette_revision` 接入 `ThemeTransitionDriver::sync_palette` 复用 240ms Oklab 过渡与透明云母校准。
  - `CustomLayoutEmitContext` 新增只读 `palette()` 与 `resolve_token(token)`（移除了 `Copy` 派生，保留 `Clone`）。

## 宿主应用接入指南（向后兼容）

现有宿主应用无需修改即可继续编译运行；仅当下游直接依赖 `CustomLayoutEmitContext: Copy` 或显式依赖 `SelectableTextDesc::new` 默认返回 `Token::ACCENT_SOFT` 时需按需调整为借用/克隆或使用 `Token::SELECTION`。新接入自定义外观的应用可直接参考 `crates/unbound-app/examples/11_custom_theming_minimal.rs`。
