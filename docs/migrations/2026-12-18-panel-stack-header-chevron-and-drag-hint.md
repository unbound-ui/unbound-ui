---
id: 2026-12-18-panel-stack-header-chevron-and-drag-hint
kind: breaking
crates:
  - unbound-widgets
  - unbound-app
adrs:
  - ADR-0134
  - ADR-0141
summary: 修复 PanelStack 展开态折叠箭头（Chevron）90° 顺时针旋转失效问题，将标题栏悬停/按压底板提升至整行 header_row 以完整包住尾随徽标与动作按钮，移除标题栏 6 点拖拽抓手图标并在右键菜单快捷键页脚新增“拖拽标题栏排序”（mouse-left:Drag）提示项及 PanelStackLabels::shortcut_drag_reorder 7 语种文案。
verification:
  - cargo fmt --all -- --check
  - just gate-check
  - cargo clippy -p unbound-input -p unbound-widgets -p unbound-app -p unbound-ui -p showcase --all-targets -- -D warnings
  - cargo nextest run -p unbound-widgets -E 'test(panel_stack) | test(i18n) | test(stable_shape) | test(fluent_conformance) | test(shortcut_hint)'
  - cargo nextest run -p unbound-app --lib --tests -E 'test(panel_stack) | test(context_menu)'
---

## 变更摘要

- **`unbound-app` — `StateMorph` + `IconMotionProfile::QuarterTurn` 90° 状态旋转与标题栏整行悬停底板**：
  - 修复 `IconMotionController::apply_to_commands` 在处理 `IconMotionSpec::StateMorph` 搭配 `IconMotionOverride::Profile(IconMotionProfile::QuarterTurn / HalfTurn)` 时误将生命周期覆写为 `OneShot` 的问题；展开态稳定保持 `+90°` 顺时针朝下（`v`），折叠态回归 `0°` 朝右（`>`），切换时经弹簧平滑旋转。
  - `ViewBuilder::panel_stack` 将标题栏圆角悬停/按压/拖拽底板提升至外层整行 `header_row`（`receive_ancestor_hover` + `ViewContext::is_hovered`），完整覆盖左侧 chevron、图标、标题与右侧尾随徽标/动作按钮，同时保持尾随动作按钮独立悬停与点击不穿透折叠。
- **`unbound-widgets` — 移除 6 点抓手图标并补齐右键菜单拖拽排序提示与 7 语种文案**：
  - `PanelStackHeaderWidget` 新增公开字段 `show_surface_bg: bool`（默认 `true`）与 `.with_surface_bg(bool)`，供托管容器关闭内层重复底板并保持 24 态图元数恒定（Stable Shape）。
  - `emit_panel_stack_header` 不再发射 `FluentIcon::DragHandle` 6 点抓手图标（保留标题栏整行拖拽排序交互不变）。
  - `PanelStackLabels` 新增公开字段 `pub shortcut_drag_reorder: String`（补齐 `EnUs / ZhCn / ZhTw / JaJp / KoKr / DeDe / FrFr` 7 语种）；`build_panel_stack_context_menu_footer` 在 `ctx.allow_reorder == true` 时新增 `"mouse-left:Drag"` 拖拽标题栏排序提示项（总计 4 条；`allow_reorder == false` 时仍为 2 条）。

## 迁移步骤

1. **手动字面量构造 `PanelStackLabels` 或 `PanelStackHeaderWidget` 的下游调用方需补齐新增字段或使用 `..Default::default()` / 构造器**：

```rust
let labels = PanelStackLabels {
    expand_all: "Expand All".into(),
    ..PanelStackLabels::default()
};
```
