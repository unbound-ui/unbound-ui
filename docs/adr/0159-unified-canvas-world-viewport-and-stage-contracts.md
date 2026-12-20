# ADR-0159：统一画板世界、画板视图特效策略与扁平双层网格舞台契约

- **状态**：已采纳（关联 Issue `unbound-ui/unbound-ui#2475`；下游协同 `DuntingProject/dunting#3331` / `ADR-0149`）
- **日期**：2026-12-20

## 背景

在富媒体与专业桌面应用中，单图检视、连续胶片流、多视图对比与自由编辑画布长期存在割裂：上游已具备 `unbound-canvas`（纯 CPU 空间索引、OBB、选区、吸附、瓦片调度与撤销）、`unbound-app::canvas_camera`（正交视图相机与阻尼动画）、`unbound-widgets::viewport_2d`（2D 交互式视口）及 `unbound-gpu::compare_diff`（GPU 双纹理差值管线，ADR-0144），但缺少将这些组件串联为统一“元素世界 × 多视口 × 交互策略 × 渲染特效”的领域无关契约层。这导致下游宿主在实现多视图视觉对比时另建简陋相机与渲染壳，丢失了 `F` 自适应、背景模糊、无缝平铺、缩放留边与旋转投影一致性。

## 核心决策

1. **两层 × 三组件领域无关模型**：
   - **画板世界（`CanvasWorldKind`）**：抽象底层元素的组织形态（`SingleItem` / `LinearFilmstrip` / `FreeformBoard`），不绑定任何具体业务文件格式。
   - **画板视图（`CanvasViewportSpec` / `ViewportEffect` / `InteractionPolicy`）**：每个视图独立持有背景呈现（`ViewportBackdropEffect`）、无缝平铺（`ViewportTilingMode`）、7 档采样滤波（`ViewportFilterMode`）、通道隔离（复用 `unbound_gpu::HdrChannelMode`）、像素网格与透明棋盘格，并通过正交的 `InteractionPolicy`（`ReadOnlyInspect` vs `EditableBoard`）区分只读平移与自由编辑语义。
   - **视图组（`ViewportStage` / `StageLayout`）**：下沉硬上限 4 窗格、最多 2 条带的扁平双层网格求解器（`[0.15, 0.85]` 权重双钳制、`200×140dp` 窄窗约束、`0.5px` 防重叠不变量、一键均分复位与全览红框投影 `compute_overview_red_box`），并提供 `sync_effects_from_active()` 支持跨视图一键同步特效。
2. **多视口相机联动与正交双源 UV 反投影（`unbound-app::camera_sync`）**：
   - 下沉 `CameraSyncGroup`、`CameraSyncMode`、`SyncScaleSpace`、`StageCameraInput`、`SyncedPaneCamera`、`resolve_wheel_target`、`resolve_keyboard_targets` 与 `is_reserved_global_alt_shortcut`（严禁劫持 `Alt+I` / `Alt+N` / `Alt+0`）。
   - 新增 `compute_ortho_dual_source_uv`，基于 `apply_ortho_view_inverse` 统一求解任意缩放（含 `zoom <= 1.0` 留边）、任意旋转与水平/垂直镜像下的双源采样 UV 投影，根治下游手算 `sample_uv` 在缩小留边时退化为 `None` 的几何缺陷。
3. **严格分层与零破坏性演进（阶段 1 边界）**：
   - `unbound-canvas` 维持纯 CPU、零 GPU 依赖；
   - `unbound-gpu::compare_diff` 复用既有 `CompareDiffParams` 不重写着色器；
   - `ViewportCamera2D` 与 `CanvasCamera2D` 的深度合并留待阶段 2，阶段 1 不破坏既有 `showcase` 或下游自由画布接口。

## 权衡与后果

- **收益**：任意基于 `unbound-ui` 的宿主应用均可直接用同一套契约构建“单图检视 / 胶片连续流 / 多视口对比 / 可编辑画布”，消除重复手写相机联动与分屏布局求解器。
- **约束**：新增契约保持零业务依赖（不引入文件格式、解码调度或隐私锁逻辑），所有媒体解码、视频主时钟与持久化策略仍由宿主应用自行管理。
