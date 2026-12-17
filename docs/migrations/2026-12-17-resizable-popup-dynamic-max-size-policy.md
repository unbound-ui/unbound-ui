---
id: 2026-12-17-resizable-popup-dynamic-max-size-policy
kind: breaking
crates:
  - unbound-layout
  - unbound-app
  - unbound-ui
adrs:
  - ADR-0118
summary: 移除 ResizableSpec 静态 max_size / with_max_size / with_size_bounds，引入强类型动态最大尺寸策略 PopupMaxSizePolicy（默认 ContentFit + DEFAULT_RESIZABLE_BREATHING_ROOM）、逐轴独立期望尺寸 AxisDesiredSize、当帧单一避让边界 ResolvedResizeBounds，以及 Flyout 与 StandardModal 单帧零闪烁内容适应重排。
verification:
  - 确认下游宿主与业务页面中所有 `ResizableSpec::with_max_size` / `with_size_bounds` 与 `spec.max_size` 字段访问均已迁移至 `with_max_size_policy(PopupMaxSizePolicy::...)` 或 `with_breathing_room(Vec2)`。
  - 确认下游读写 `PersistedPopupSize` / `PopupSizeStore` 的调用点已适配逐轴可选字段 `width: Option<f32>`、`height: Option<f32>`（既有 `{ "width": 400.0, "height": 300.0 }` JSON 快照反序列化保持完全兼容）。
  - 确认下游测试与回归用例已验证短内容弹窗按内容适应留白封顶、长内容弹窗贴合安全区且无回拖死区、单边拖宽保持高度自适应。
---

## 变更摘要

- **`unbound-layout` 显式可用空间局部子树重排（#2083）**：
  - 新增 `LayoutEngine::solve_subtree_with_measurer_and_available_space`，允许在单轴锁定（`Dim::AUTO` 未锁轴）局部子树重排时显式传入安全区作为 `available_space`，避免回退到旧尺寸截断折行高度的自然伸展。
- **`unbound-app` / `unbound-ui` 动态最大尺寸策略与逐轴独立期望尺寸（#2083）**：
  - **破坏性移除**：彻底移除 `ResizableSpec::max_size` 字段以及 `ResizableSpec::with_max_size`、`ResizableSpec::with_size_bounds` 方法（零兼容层、零 deprecated 壳）。
  - **新增策略与常量**：新增 `PopupMaxSizePolicy`（`ContentFit { breathing_room }`、`SafeArea`、`Fixed(Vec2)`）与默认留白常量 `DEFAULT_RESIZABLE_BREATHING_ROOM = Vec2::new(64.0, 48.0)`；`ResizableSpec::new(scope)` 默认采用 `PopupMaxSizePolicy::ContentFit { breathing_room: DEFAULT_RESIZABLE_BREATHING_ROOM }`，并提供 `.with_max_size_policy(...)` 与 `.with_breathing_room(...)`。
  - **逐轴独立期望尺寸**：新增 `AxisDesiredSize { width: Option<f32>, height: Option<f32> }` 与 `ResolvedResizeBounds { min, max, default_size }`；`PopupSizeStore`、`PopupResizeSession` 与 `PersistedPopupSize` 演进为逐轴独立语义（维持 `PERSISTED_UI_STATE_SCHEMA_VERSION = 1`，天然反序列化兼容既有双轴 JSON 快照）。
- **`Flyout` 与 `StandardModal` 单帧零闪烁内容适应重排（#2084、#2085）**：
  - `Flyout` 与 `StandardModal` 构建期始终按默认自适应结构构建（`StandardModal` 手动缩放后始终保留 `adaptive_scroll_view_with` 纵向滚动与内容测量）。
  - 在 `layout_pending` 同帧首趟自然测量后，结合内部滚动区未裁切尺寸计算真实 `content_fit` 与唯一真值 `ResolvedResizeBounds`（`Flyout` 扣除跨层 `ExclusionZone`，`StandardModal` 保持整窗扣除 `DIALOG_VIEWPORT_INSET` 对称居中），按需执行单次局部子树重排并同步居中坐标与 8 向缩放热区。
  - 当默认避让/自适应渲染尺寸小于 `spec.min_size` 时，`effective_min` 自动下探兼容，保证起手拖拽零跳变且放大后可平滑拖回默认尺寸。

## 迁移步骤

1. **替换 `ResizableSpec` 最大尺寸配置**：
   - 将原先默认不封顶或固定大尺寸上限的 `.with_max_size(...)` / `.with_size_bounds(min, max)` 替换为：
     - 常规内容弹窗：直接删除 `.with_max_size(...)`，使用默认的 `PopupMaxSizePolicy::ContentFit { breathing_room: DEFAULT_RESIZABLE_BREATHING_ROOM }`（如需调整留白可链式调用 `.with_breathing_room(Vec2::new(dx, dy))`）；
     - 需要整屏自由展开的面板：调用 `.with_min_size(min).with_max_size_policy(PopupMaxSizePolicy::SafeArea)`；
     - 极少数需要硬像素上限的场景：调用 `.with_min_size(min).with_max_size_policy(PopupMaxSizePolicy::Fixed(max))`。
2. **适配 `PersistedPopupSize` 与 `PopupSizeStore` 逐轴可选类型**：
   - 将直接访问 `PersistedPopupSize { width: f32, height: f32 }` 的构造与读取更新为 `Option<f32>`（或使用 `PersistedPopupSize::new(w, h)` / `from_axes(AxisDesiredSize)`）。
   - 无需迁移既有持久化 JSON 文件：旧版 `{ "width": 400.0, "height": 300.0 }` 可直接无损反序列化为 `Some(400.0)` / `Some(300.0)`。
3. **适配自定义调用 `AppRuntime::begin_popup_resize`（如有）**：
   - 若外部测试或扩展直接调用 `begin_popup_resize`，传入当帧解析的 `ResolvedResizeBounds`（或辅助构造 `ResolvedResizeBounds::from_viewport(...)`）。
