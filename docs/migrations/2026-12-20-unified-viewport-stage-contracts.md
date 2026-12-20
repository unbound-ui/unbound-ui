---
id: 2026-12-20-unified-viewport-stage-contracts
kind: new-system
crates:
  - unbound-app
  - unbound-widgets
adrs:
  - ADR-0159
summary: 新增领域无关的多视口相机联动与正交双源 UV 反投影（unbound-app::camera_sync）以及画板世界/画板视图特效策略与扁平双层网格舞台求解器（unbound-widgets::viewport_stage），完全向后兼容既有 ViewportCamera2D 与 Viewport2DDesc API。
verification:
  - cargo test -p unbound-app --lib camera_sync
  - cargo test -p unbound-widgets --lib viewport_stage
  - cargo check -p showcase --bin showcase
---

## 变更摘要

- **`unbound-app::camera_sync`**：新增 `CameraSyncMode`、`SyncScaleSpace`、`StageCameraInput`、`SyncedPaneCamera`、`CameraSyncGroup`、`OrthoDualSourceProjection`、`compute_ortho_dual_source_uv`、`clamp_sync_zoom`、`is_reserved_global_alt_shortcut`、`resolve_wheel_target` 与 `resolve_keyboard_targets`，并在 `unbound_app` 根模块重导出。
- **`unbound-widgets::viewport_stage`**：新增 `StagePaneId`、`CanvasWorldKind`、`InteractionPolicy`、`ViewportBackdropEffect`、`ViewportTilingMode`、`ViewportFilterMode`、`ViewportEffect`、`CanvasViewportSpec`、`StageAxis`、`StagePreset`、`StageBand`、`DividerTarget`、`SolvedPaneRect`、`SolvedDivider`、`SolvedStageLayout`、`StageLayout`、`ViewportStage` 与 `compute_overview_red_box`，并在 `unbound_widgets` 根模块重导出。

## 宿主应用接入指南（可选升级）

本变更完全向后兼容，现有宿主应用无需修改即可继续编译。需要构建多视口对比、全览+细节联动或统一只读/可编辑画板视图的宿主，可直接消费：

1. `unbound_app::{CameraSyncGroup, CameraSyncMode, SyncedPaneCamera, StageCameraInput, compute_ortho_dual_source_uv}` 替代私有相机联动与手算 `sample_uv`；
2. `unbound_widgets::{StageLayout, ViewportStage, CanvasViewportSpec, ViewportEffect, InteractionPolicy, compute_overview_red_box}` 替代自建扁平双层网格分屏求解器。
