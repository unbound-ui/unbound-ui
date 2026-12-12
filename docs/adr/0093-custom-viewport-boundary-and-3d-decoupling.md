# 自定义 GPU 视口边界收缩与 3D 渲染/控件套件解耦（替代 ADR-0088、修订 ADR-0090）

- **Status**: accepted

在 ADR-0041、ADR-0088 与 ADR-0090 演进过程中，`unbound-ui` 曾同时承载两类职责：一类是领域无关的受控离屏 Vulkan Dynamic Rendering 宿主能力（`CustomViewportPass` v2、Bindless 外部纹理槽管理、动态渲染缩放与 `DeviceLost` 确定性重放）；另一类则是面向特定 3D 预览与调试场景的内置网格渲染器（`MeshViewportRenderer`、`mesh_viewport.{vert,frag}`）、3D 轨道相机数学类型（`ViewportCamera3D`、`ViewportUpAxis`、`ProjectionMode`、`ViewPreset`）、7 个 3D 专属 UI 控件（`Viewport3D`、`OrientationGizmo3D`、`Viewport3DToolbar`、`Viewport3DCameraInspector`、`Viewport3DScaleBar`、`Viewport3DStatsOverlay`、`LightDirectionPad3D`）以及耦合在 `AppRuntime` 中的 `Viewport3DState` 与 `AppEvent::Viewport3D`。

随着外部独立 3D 渲染与控件生态的成熟，继续在通用 2D 桌面 UI 框架内维护内置 3D 网格着色器与 3D 专属控件套件暴露出三类结构性问题：其一，`unbound-gpu`、`unbound-widgets` 与 `unbound-app` 承担了与 2D UI 宿主无关的 3D 着色器编译、相机状态机与 HUD 命中耦合；其二，`ViewportRenderPassDesc` 残留 `camera` / `wireframe_overlay` / `show_grid` 等 3D 语义字段，使通用离屏 GPU 通道被迫携带特定领域数据；其三，3D 业务演进与 UI 框架演进双向牵制，不利于保持 `unbound-ui` 单向无环、极简轻量的核心架构定位。

因此本裁决正式替代 ADR-0088 并修订 ADR-0090 决策 1：将全部 3D 渲染器、3D 相机数学类型与 3D 专属控件套件从 `unbound-ui` 原子剥离至独立 3D 生态，同时把 `unbound-ui` 的离屏 GPU 视口宿主契约收敛为纯领域无关的 `CustomViewport`、`CustomViewportPass` v2 与通用布局回调控件原语。

## 关键架构裁决

1. **领域无关的 `CustomViewport` 与 `CustomViewportPass` v2 宿主契约（`unbound-gpu`）**：
   - 彻底移除内置网格渲染器 `MeshViewportRenderer`、`mesh_viewport.rs`、4 个 `mesh_viewport.{vert,frag}(.spv)` 着色器资产、`BuiltInMesh` 分支及 `Renderer` 全部网格上传/相机/着色参数方法。
   - 从 `ViewportRenderPassDesc` 移除 `camera`、`wireframe_overlay`、`show_grid` 三个 3D 专属字段，仅保留视口标识、清空色、深度附件开关、MSAA 采样数、色彩空间契约（`ViewportColorSpace`）与目标管理模式（`RenderTargetMode`）。
   - 将离屏视口管理器与显存账本分类统一更名为领域无关命名：`CustomViewportManager`（`custom_viewport.rs`）、`VramCategory::CustomViewport`、`VramResourceKind::CustomViewport`、`GpuMemoryLedger::custom_viewport_bytes`，并在 DevTools 展示为“自定义 GPU 视口 / Custom Viewport”。
   - 完整保留 `CustomViewportPass` v2 的受控设备上下文（`ViewportDeviceContext`）、两阶段录制（`pre_render` + `record_pass`）、确定性生命周期（`on_attach` / `on_detach`）、显存归因（`vram_bytes` / `debug_label`）与 `DeviceLost` 工厂重放能力。

2. **通用外部 GPU 视口控件与布局回调逃生舱（`unbound-widgets` & `unbound-app`）**：
   - `unbound-widgets` 仅保留领域无关的 `CustomViewport`（`WidgetCatalogId::CustomViewport`）与 2D 变换控制柄 `Gizmo`（`WidgetCatalogId::Gizmo`）；彻底移除 7 个 3D 专属控件模块与 `WidgetCatalogId::{Viewport3D, OrientationGizmo3D}`。
   - `unbound-app` 通过 `ViewBuilder::custom_viewport` / `custom_viewport_with_layout` / `custom_viewport_with_overlay`、`CustomViewportFrameEntry`、`AppContext::viewport_slot` / `set_viewport_render_scale` / `register_viewport_pass_factory` / `unregister_viewport_pass` 以及输入仲裁原语（`stop_pointer_propagation`、`consume_wheel`、`suppress_middle_auto_scroll`）承载任意外部 GPU 视口（3D、CAD、波形、GIS、计算可视化等）。
   - 提供通用布局回调控件原语 `ViewBuilder::custom_layout_widget`（传入 `CustomLayoutEmitContext` 与 `TextCtx`，配合公开的 `CONTROL_LAYER`），使独立 3D 生态及其他领域库无需向 `unbound-ui` 侵入式新增控件即可在 Taffy 布局求解后发射自定义矢量 HUD、方向指示器、光球或检视器并无缝接入通用命中与无障碍管线。

3. **零兼容层原子收缩**：
   - 不保留 `Viewport3D*`、`Mesh*`、`Viewport3DState`、`MeshViewportOp`、`MeshViewportShadow`、`AppEvent::Viewport3D` 或旧 3D 相机类型的废弃包装壳或类型别名。
   - `AppRuntime` 彻底移除硬编码 3D 指针手势跟踪器、内置导航球/工具栏/统计面板命中状态表与 3D 快捷键拦截分支，由外部视口持有方基于标准 `AppEvent`（指针、滚轮、键盘）自主实现领域交互逻辑。

4. **单向无环依赖拓扑**：
   - `unbound-ui` 永远不依赖任何 3D 渲染引擎、3D 数学场景图或模型解析库；独立 3D 生态单向依赖 `unbound-ui` 公开的 `CustomViewportPass` v2、`CustomViewport` 与 `CustomLayoutWidget` 契约进行集成。

## Considered Options

- **保留旧 `Viewport3D` 套件与 `MeshViewportRenderer` 作为废弃兼容层**：会长期拖累 `unbound-gpu` 着色器构建、`unbound-widgets` 目录穷举门禁与 `AppRuntime` 复杂度，且违背架构清晰边界原则；选择一步到位的原子收缩。
- **在 `unbound-ui` 中保留 3D 数学类型（`ViewportCamera3D` / `ViewportUpAxis`）仅删渲染器**：相机约定、坐标系手性与投影矩阵属于 3D 引擎内部契约，留在 UI 框架内仍会造成类型双写与版本耦合；一并迁出至独立 3D 生态。
- **不提供 `CustomLayoutWidget` 而强制外部 HUD 全部改用基础容器拼装**：复杂矢量 HUD（如 6 轴投影导航球、半球光向盘、动态比例尺）依赖 Taffy 布局完成后的精确矩形直接发射 SDF 矢量图元；提供通用 `CustomLayoutWidget` 回调逃生舱既保持 UI 核心领域无关，又满足高性能矢量控件扩展需求。

## Consequences

- `unbound-ui` 回归纯粹、领域无关的跨平台 Fluent 2 桌面 UI 框架定位，纯 2D 桌面应用不再承担任何 3D 着色器、3D 状态机或 3D 控件的编译与维护成本。
- 所有外部 GPU 渲染器（含独立 3D 渲染生态、2D/CAD/科学计算渲染器）统一通过 `CustomViewportPass` v2 + `CustomViewport` + `CustomLayoutWidget` 接入，拥有确定性显存归因、`DeviceLost` 恢复与输入仲裁能力。
- 关联架构基线：替代 ADR-0088；修订 ADR-0090 决策 1（及决策 5 中内置网格着色器相关段落）；承接 ADR-0041 的受控离屏通道基础设计。
