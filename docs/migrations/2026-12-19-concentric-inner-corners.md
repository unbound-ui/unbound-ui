---
id: 2026-12-19-concentric-inner-corners
kind: behavioral
crates:
  - unbound-theme
  - unbound-widgets
  - unbound-ui
adrs:
  - "0152"
summary: 新增向内同心圆角纯数学原语（unbound-theme::corner）、与 clip_stack 正交的容器圆角上下文栈及 SceneCollector 单点防二次缩放结算（ADR-0152），并迁移 ComboBox、InputDropdown（含 Autocomplete）、Menu、Select 与 Segmented。
verification:
  - 若下游直接断言了 ComboBox / Menu 的旧硬编码内边距（COMBO_PADDING=2、MENU_PANEL_PADDING=6）或 Segmented 选中槽位旧外扩圆角（5.0），需同步更新为向内同心值（COMBO_PADDING=4、MENU_PANEL_PADDING=4、Segmented 选中槽位基准 2.0 / 外扩 3.0）。
  - 自绘浮层或容器内贴角高亮项推荐通过 SceneCollector/UiCanvas 的 with_container_corner 或 WidgetOutput::push_concentric_primitive + with_concentric_outer 显式声明向内同心结算，避免手写固定 8dp/4dp 2:1 嵌套圆角。
  - 若自定义辅助函数从 (outer_rect, child_rect) 坐标边差计算 gap，请使用 concentric_inner_radius_from_gap / concentric_inner_radii（严禁再减 border_width）；仅描边内侧净 inner_pad 才传入 bw + inner_pad。
---

## 变更摘要

- **`unbound-theme`**：新增 `concentric_inner_radius`、`concentric_inner_radius_from_gap` 与逐角 `concentric_inner_radii` 纯函数原语，支持 `Sharp` / `None` / `Compact` / `Standard` / `Generous` 全档位钳位与非贴角回退。
- **`unbound-widgets` / `unbound-ui`**：
  - 在 `SceneCollector` / `UiCanvas` 维护与 `clip_stack` 正交的容器圆角上下文栈，提供 `with_container_corner` 与 `container_corner_guard`。
  - 在 `SceneCollector::settle_primitives_with_concentric` 单点完成「先缩放外圆角、再扣逻辑间距、保留 `effective_n()`」，不设置 `CORNER_EXEMPT`、不扩容 GPU ABI（维持 `GpuPrimitiveInstance` 64B 与 `GpuClipNode` 80B）。
  - `WidgetOutput` 新增 `push_concentric_primitive`、`mark_concentric_primitive`、`with_concentric_outer`。
  - 迁移 `ComboBox`、`InputDropdown`（含 `Autocomplete` 委托）、`Menu`、`Select` 与 `Segmented`（消除外槽 `4.0` 与内块 `4.0` 同半径碰撞）。
  - 在 `crates/unbound-widgets/tests/integration/concentric_corner_stack.rs` 新增覆盖 5 类控件全档位（含超椭圆）的统一几何不变量回归测试。
- **文档与规范**：新增 `docs/adr/0152-concentric-inner-corner-architecture.md`，更新 `GLOSSARY.md` 中「同心圆角推导（Concentric Radius）」条目与 `.agents/skills/ui-design/` 中过时的固定 `8dp/4dp 2:1` 描述。
