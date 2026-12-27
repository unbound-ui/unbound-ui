# ADR-0173: 统一画布多视口、多同步组与 N 图任意角度空间裁剪架构

- **状态**: 已采纳 (Accepted)
- **日期**: 2026-12-27
- **延续文档**: [ADR-0159](0159-unified-canvas-world-viewport-and-stage-contracts.md), [ADR-0161](0161-auto-presence-overlay-exit-and-dynamic-split-panes.md)
- **关联工单**: `#2937`（父规范）, `#2938`, `#2939`, `#2940`, `#2941`, `#2942`, `#2943`

## 背景与问题

在 [ADR-0159](0159-unified-canvas-world-viewport-and-stage-contracts.md) 与 [ADR-0161](0161-auto-presence-overlay-exit-and-dynamic-split-panes.md) 建立统一画布与动态分屏基线后，复杂专业视觉审阅、多源对比与多图层检视场景仍面临四项结构性缺口：

1. **数据源、场景与视口职责耦合**：缺少清晰的三层边界，难以同时支持“同一数据源在多个视口以不同缩放/通道/旋转独立观察”与“多个数据源在同一场景中叠加比对”，且属性作用域（场景级 vs 视口级）缺乏统一策略契约。
2. **分屏容量与拖拽编排受限**：早期布局树缺乏 64 视口级上限、同轴扁平化规范与 5 热区拖拽停靠预览，嵌套拆分易产生冗余层级。
3. **单一全局同步组不足**：对比多组素材时，用户需要按分组独立联动（例如 A 组联动、B 组联动、其余视口独立），并可按属性掩码细粒度控制同步内容与缩放空间（归一化适配 vs 物理 1:1）。
4. **传统双图轴对齐卷帘局限**：仅支持水平/垂直双图裁剪，无法满足 N 图任意角度平行条带、径向扇形或基准/目标快速对比（卷帘/洋葱皮/闪烁）需求，且覆盖层需要严格遵循内容优先的极简无干扰视觉克制。

## 架构决策

### 1. 统一 2D 相机与三层 `Source / Scene / Viewport` 抽象及 `AttributeScopePolicy`

- **唯一相机事实源 (`unbound-widgets::viewport_2d` / `unbound-app::canvas_camera`)**：收敛为统一的 `CanvasCamera2D`（保留 `ViewportCamera2D` 作为向后兼容类型别名），所有正交视口变换、旋转吸附与平滑过渡共享同一套数学与状态契约。
- **三层职责分离 (`unbound-widgets::canvas_scene`)**：
  - **Source 层 (`CanvasSourceId`)**：标识底层只读图像/画布内容源，支持被多个场景或视口零拷贝共享引用。
  - **Scene 层 (`CanvasSceneId`, `CanvasSceneSpec`, `SceneLayer`)**：组织单个或多个有序图层（`LayerAlignment::FitToBase` / `PixelOneToOneCenter`、位移、缩放、旋转、不透明度与可见性），承载场景级表现状态（`scene_effect`、`scene_mirror`、`scene_rotation_deg`）。
  - **Viewport 层 (`CanvasViewportSpec` / `SceneViewportSpec`)**：绑定 `StagePaneId`、`CanvasSceneId`、独立 `CanvasCamera2D`、可选同步组 `sync_group: Option<u8>`、交互策略 `InteractionPolicy` 及视口级表现覆写（`viewport_effect`、`viewport_mirror`、`viewport_rotation_deg`）。
- **可配置属性作用域策略 (`AttributeScopePolicy`)**：
  - 通过 `AttributeScope::{Scene, Viewport}` 显式声明 7 项表现属性的生效层级，并由 `resolve_effective_presentation` 纯函数合成 `EffectivePresentation`：
    - 默认归属 **Scene**：`tiling`、`mirror`
    - 默认归属 **Viewport**：`rotation`、`channel_mode`、`filter`、`pixel_grid`、`backdrop`
  - 提供 `AttributeScopePolicy::default_policy()`、`all_scene()`、`all_viewport()` 与 `restore_defaults()`，保证宿主与用户配置可一键复原默认语义。
- **高密度多视口 LOD 预算提示 (`ViewportLodBudgetHint`, `LodTier`)**：
  - 通过 `compute_viewport_lod_budget_hint` 为每个可见视口计算可见世界矩形、有效缩放、推荐 Mip 级别、`LodTier`（`Full` / `Half` / `Quarter` / `Thumbnail`）、优先级评分及 `release_external_handles_immediately` 标志，支撑最高 64 视口场景下的显存与解码预算治理。

### 2. 64 视口上限、同轴扁平化 N 叉布局树与 5 热区拖拽编排

- **N 叉拆分树与容量上限 (`unbound-widgets::viewport_stage`)**：
  - `StageLayout` 支撑上限 `MAX_STAGE_PANES = 64`，节点采用 `SplitNode::Leaf(StagePaneId)` 与 `SplitNode::Split { axis: StageAxis, children: Vec<SplitChild> }`。
  - 每次结构变更后执行同轴自动扁平化（将与父容器同 `StageAxis` 的子 `Split` 提升合并，按权重比例重分配）与单子节点塌缩，确保树高最小、分割线权重归一化且无相邻视口重叠（`STAGE_SIBLING_OVERLAP_TOLERANCE_PX = 0.5`）。
- **5 热区拖拽停靠 (`StageDropZone`)**：
  - `hit_test_drop_zone` 按边缘 `STAGE_DROP_EDGE_RATIO = 0.25` 将目标视口划分为 `Top`、`Bottom`、`Left`、`Right`（边缘 25% 触发同轴插入或正交拆分）与中心区域（`CenterSwap` / `CenterReplace`，触发交换或替换），配合 `compute_drop_preview_rect` / `compute_drop_preview_spec` 输出停靠预览几何。
- **布局预设持久化**：
  - 提供 `SceneStageLayoutPreset`（保存名称、预设、拆分树、最小尺寸与 `AttributeScopePolicy`）与 `StageTreePreset`，支持序列化与无损恢复。

### 3. 多同步组与可配置跨场景/跨视口同步过滤掩码

- **多同步组路由 (`unbound-app::camera_sync`)**：
  - `MultiSyncGroupRouter` 管理多个独立同步组（默认主同步组 `DEFAULT_PRIMARY_SYNC_GROUP = 1`），任意视口通过 `sync_group: Option<u8>` 自由加入或脱离同步组（`None` 表示完全独立）。
  - 支持 `CameraSyncMode::{Synced, Independent, OverviewDetail}` 与 `StageCameraInput` 统一输入分发，广播结果通过 `SyncBroadcastOutcome` 返回受影响视口集合。
- **组级缩放空间与同步过滤掩码 (`SyncGroupConfig`, `SyncScaleSpace`, `SyncFilterMask`)**：
  - `SyncScaleSpace` 区分 `NormalizedFit`（按各自内容适配视口比例同步，适合异分辨率对比）与 `PhysicalOneToOne`（按物理像素 1:1 同步）。
  - `SyncFilterMask` 提供 9 位独立同步开关，默认矩阵为：
    - 默认开启：`pan`、`zoom`、`rotation`、`mirror`、`tiling`
    - 默认关闭：`channel_mode`、`filter`、`pixel_grid`、`backdrop`
  - 作用域与同步组交互规则：若某属性在 `AttributeScopePolicy` 中归属 `Scene`，修改直接作用于场景并反映到共享该场景的所有视口；若归属 `Viewport`，仅在同 `sync_group` 且 `SyncFilterMask` 对应位开启时向同组其他视口广播。

### 4. N 图任意角度 GPU 空间裁剪原语与三种多图裁剪几何模式

- **GPU 空间裁剪原语 (`unbound-gpu::spatial_clip`)**：
  - 定义 `SpatialClipMode::{None, LinearBand, RadialWedge}`、`SpatialClipParams` 与对齐后的 `GpuSpatialClipParams`（由 `CLIP_FLAG_SPATIAL_CLIP` 及 `SPATIAL_CLIP_FLAG_*` 标志位驱动），支持归一化矩形空间与逻辑像素空间两种坐标模式。
  - 支持可配置边缘抗锯齿羽化（`feather_px`），并提供 CPU 参考求值函数 `evaluate_spatial_clip_coverage` 与 `evaluate_spatial_clip_params`，与着色器数学保持严格一致。
  - 提供 `build_parallel_stripe_clips` 与 `build_radial_pie_clips` 辅助构造器，将 N 个图层的分割参数一键转换为 N 组空间裁剪参数。
- **多图裁剪控制器与三种模式 (`unbound-widgets::wipe_overlay`)**：
  - `MultiLayerWipeState` 与 `MultiLayerWipeController` 统一驱动三种多图比对几何：
    1. `WipeGeometryMode::ParallelStripes`：沿任意角度 $\theta$ 排布 $N - 1$ 条平行分割线，强制最小条带间距（`DEFAULT_STRIPE_MIN_GAP = 0.03`）与 45° 倍数磁吸（`DEFAULT_SNAP_THRESHOLD_RAD = 4°`）。
    2. `WipeGeometryMode::RadialPie`：围绕可拖拽中心点 `center_norm` 辐射 $N$ 条任意角度射线，强制最小扇区夹角（`DEFAULT_RADIAL_MIN_ANGLE_GAP_RAD = 5°`），单图退化为全圆显示。
    3. `WipeGeometryMode::ActivePair`：在基准图 `base_layer` 与目标图 `target_layer` 间快速比对，支持 `ActivePairSubMode::{SplitLine, OnionSkin, Blink}` 三种子模式（其中 `Blink` 默认周期 `DEFAULT_BLINK_INTERVAL_SECS = 0.65s`）。

### 5. 极简无干扰的内容优先视觉克制规范

延续 [ADR-0161](0161-auto-presence-overlay-exit-and-dynamic-split-panes.md) 的自动显隐原则，多视口分割与 N 图裁剪覆盖层强制执行以下视觉约束：

1. **静止态零干扰**：当指针远离分割线且未处于拖拽态（`chrome_opacity == 0.0`、`is_resting() == true`）时，仅绘制 `HAIRLINE_THICKNESS_PX = 1.0` 的中性发丝线（配合 `HAIRLINE_SHADOW_THICKNESS_PX = 2.0` 低透明暗色底衬以保证亮/暗图像上均清晰可辨）；**完全隐藏**拖拽手柄、中心枢纽、旋转环与常驻文字标签。
2. **邻近悬停与拖拽平滑淡入**：指针进入分割线/射线/中心点 `PROXIMITY_HOVER_RADIUS_PX = 20.0` 范围内或开始拖拽时，`chrome_opacity` 以 `DEFAULT_CHROME_FADE_IN_RATE = 14.0` 平滑淡入，离开后以 `DEFAULT_CHROME_FADE_OUT_RATE = 8.0` 淡出。旋转环（`ROTATION_RING_RADIUS_PX = 26.0`）必须使用 `primitive::arc_stroke` 矢量圆弧绘制，禁止圆点打点模拟。
3. **瞬态微提示自动退场**：切换图层、模式或旋转角度时，仅触发 `TransientLayerHint`（默认 `DEFAULT_HINT_DURATION_SECS = 1.2s`）短暂提示并在倒计时结束后归零隐藏；不在视口顶部常驻重型工具栏或花哨装饰控件。

### 6. Facade 统一出口与 Showcase 交互验收

- **Facade 导出审计 (`crates/unbound-ui/src/lib.rs`)**：
  - 所有域无关契约均通过 `unbound-ui` 门面统一暴露：`unbound_ui::widgets`（`canvas_scene`、`viewport_2d`、`viewport_stage`、`wipe_overlay`）、`unbound_ui::app`（`camera_sync`、`canvas_camera` 及全部核心类型与辅助函数）、`unbound_ui::gpu`（`spatial_clip` 与 `GpuSpatialClipParams`），并由 `facade_contract_tests` 持续回归锁定，无内部实现泄露。
- **Showcase 验收场景 (`apps/showcase/`)**：
  - 在 `Infinite Canvas` 分类下新增独立交互验收页（`PageId::MultiViewport`），覆盖三大核心验收路径：
    1. 单数据源多视口布局与 `AttributeScopePolicy` 解析；
    2. 多数据源多同步组对比（分组隔离、`NormalizedFit` / `PhysicalOneToOne` 与 `SyncFilterMask`）；
    3. N 图任意角度三种空间裁剪模式（`ParallelStripes`、`RadialPie`、`ActivePair`），直接接入 `MultiLayerWipeController` 与 `paint_multi_layer_wipe_overlay`，实测静止态 1px 发丝线与邻近悬停/拖拽平滑淡入。

## 影响与权衡

- **正向收益**：
  - 框架层彻底解耦“数据源 / 场景 / 视口 / 同步组 / 裁剪几何”五条正交轴，任何上层专业图像、设计或审阅应用均可零胶水组合 1～64 视口与 N 图任意角度比对能力。
  - CPU/GPU 共享裁剪数学与纯函数布局求解，使单元测试与回归门禁在无窗口环境下即可覆盖核心几何不变式。
- **需要注意的约束**：
  - `StageLayoutPreset` 同时存在于 `canvas_scene`（含作用域策略的完整场景布局预设）与 `viewport_stage`（纯树预设），在 `unbound-widgets` 顶层分别以 `SceneStageLayoutPreset` 与 `StageTreePreset` 重导出，避免符号冲突。
  - 高视口数场景（如 16～64 视口）下，宿主仍需结合 `ViewportLodBudgetHint` 及时降级或释放不可见外部纹理句柄，避免显存峰值失控。
