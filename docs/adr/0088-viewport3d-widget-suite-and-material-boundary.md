# 三维视口套件、单一权威状态机与轻量网格表面着色边界（承接 ADR-0041）

- **Status**: superseded (by [ADR-0093](0093-custom-viewport-boundary-and-3d-decoupling.md))

> **替代说明（ADR-0093）**：本文档确立的 `Viewport3D` 套件、`Viewport3DState`、`AppEvent::Viewport3D` 及内置轻量网格着色器（`MeshViewportRenderer`）均已由 [ADR-0093](0093-custom-viewport-boundary-and-3d-decoupling.md) 正式剥离至独立 3D 生态；`unbound-ui` 仅保留领域无关的 `CustomViewport`、`CustomViewportPass` v2 与通用布局回调控件原语。

在 ADR-0041 确立`自定义离屏渲染通道（Custom Offscreen Pass）`、`MeshViewportRenderer` 与`三维视口容器（Viewport3D）`之后，真实消费方（`dunting` 资产预览器与 `chahu-render-debugger` 渲染调试器）暴露出四类结构性缺口：其一，`unbound-app` 虽然采集了视口手势却未经 `AppEvent` 回灌至 `Application::reduce`，迫使下游各自维护“业务相机 ↔ `ViewportCamera3D`”双向防抖同步；其二，`ViewBuilder::viewport_3d_with_layout` 仅输出图像节点，下游为叠加导航球与 HUD 命中不得不双节点同坐标叠放或自研拖拽状态机与工具栏；其三，`MeshViewportParams` 受限于 128B Push Constants 且采用固定 Blinn-Phong 与硬编码三点光，缺乏粗糙度/金属度、可调主光、自适应主/次网格与基础贴图采样，迫使调试器用 `base_color` 灰度模拟粗糙度；其四，缺少统一的 Y-up/Z-up 坐标系约定、DCC 导航键位预设与可拆用的相机/光照检视控件。

因此我们在继续**严格守住 ADR-0041 核心边界**（不在 `unbound-ui` 内置 3D 场景图、骨骼动画、模型文件解析器或多贴图重型 PBR 引擎）的前提下，确立`三维视口套件（Viewport3D Suite）`、`三维视口状态机（Viewport3D State）`与`轻量网格表面着色（Lightweight Mesh Surface Shading）`三层架构裁决。

## 关键架构裁决

1. **严格守住轻量视口边界（不演进为 3D 引擎）**：
   - `unbound-ui` 仅沉淀跨应用通用的 3D 视口容器、HUD 装饰、检视控件、相机/手势/动态降采编排与单网格调试着色能力。
   - 多格式模型文件解析与 CPU 软件光栅化降级器（如 `dunting-3d`）保留在下游业务仓；多实体场景图、射线拾取与 `TransformGizmo3D` 暂不纳入一期核心，避免在缺乏真实编辑宿主时固化过重抽象。

2. **内建槽位 + 独立可拆双形态的`三维视口套件（Viewport3D Suite）`**：
   - `Viewport3D` 升级为单一容器节点，支持声明式配置内建 HUD 装饰（6 轴 `OrientationGizmo3D`、`Viewport3DToolbar`、`Viewport3DStatsOverlay`、`Viewport3DScaleBar`）并接受自定义 `overlay` 子视图，上层 HUD 命中自动优先于底层轨道/平移手势，彻底消除双节点叠放变通。
   - 同步将 `Viewport3DToolbar`、`Viewport3DCameraInspector`（6 视图预设 + Yaw/Pitch/Distance/Target/FOV 数值编辑）、`Viewport3DStatsOverlay`（窄宽度自动折叠）、`Viewport3DScaleBar` 与 `LightDirectionPad3D`（虚拟半球主光方向 + 材质参数组）作为独立公开控件导出，支持在侧边停靠面板中自由拆装。

3. **单一权威状态机与 `AppEvent::Viewport3D` 闭环**：
   - 引入统一权威状态体 `Viewport3DState`（承载 `ViewportCamera3D`、`ViewportUpAxis`、预设过渡动画、转盘旋转、交互期`动态渲染缩放（Dynamic Render Scale）`状态与轻量表面着色参数），消除下游双份相机状态同步。
   - `MultiWindowCoordinator` 将视口交互统一聚合为单一事件变体 `AppEvent::Viewport3D { id: ViewportId, event: Viewport3DEvent }`（涵盖轨道/平移/缩放手势、导航球轴点击、工具栏动作、光球方向与相机参数变更）回传至 `Application::reduce`。
   - 提供 `Viewport3DState::apply_event(&mut self, &Viewport3DEvent) -> bool` 与托管自动更新双模式：简单场景零样板全托管，复杂停靠面板可在 `reduce` 中直接拦截、持久化或双向绑定同一份状态。
   - 交互导航内置 `Viewport3DNavigationPreset`（默认 `Standard`，可选 `Blender` / `Maya`）、灵敏度/反转 Y、标准快捷键（`F`/双击聚焦、`R` 重置、`5` 透视/正交、`1/3/7`+`Ctrl` 6 视图）、交互期自动降采与遵循系统减弱动画的轻度惯性阻尼。

4. **Uniform Buffer 化的`轻量网格表面着色（Lightweight Mesh Surface Shading）`**：
   - 将 `MeshViewportRenderer` 参数从 128B Push Constants 升级为 Uniform Buffer，提供基于轻量 GGX 直接光的 `roughness` / `metallic`、可调主光方向与强度、视口纯色/垂直渐变背景、线框颜色与不透明度、10x 自适应主/次网格与主轴高亮，并统一 `ViewportUpAxis`（`YUp` 默认 / `ZUp` 可选）在相机、导航球与网格中的一致性，同时修复正交投影视觉一致性。
   - 纹理能力限定为单槽枚举 `MeshSurfaceTexture`（`None` / `Albedo(ExternalTextureHandle)` / `MatCap(ExternalTextureHandle)`），直接复用 `unbound-gpu` 现有 Bindless 外部纹理槽，明确不引入多贴图（Normal/Roughness/AO）材质图或阴影贴图管线。

## Considered Options

- **在 `unbound-ui` 内建完整 PBR 材质管线与 3D 场景图（推翻 ADR-0041）**：会显著膨胀 `unbound-gpu` 编译与维护成本，与通用桌面 UI 框架定位背离，且现有下游均不需要重型引擎。
- **一期即引入 `TransformGizmo3D` 与多实体射线拾取**：当前下游（`dunting`、`chahu-render-debugger`）均为预览/调试器而非场景编辑器，缺乏真实消费方验证容易做出脱离实际的 API；留待二期按需立项。
- **把 3D 交互拆分为多个顶层 `AppEvent` 变体或保持纯无状态事件流**：顶层拆分会污染全局 `AppEvent` 枚举，纯无状态流则继续迫使每个下游重写相机平滑过渡、转盘与拖拽降采状态机；改为单一 `AppEvent::Viewport3D` + 统一 `Viewport3DState`。
- **保持 128B Push Constants 与固定 Blinn-Phong 不动**：无法消除 `chahu` 的粗糙度灰度模拟变通，也无法利用已上传的顶点 `uv` 提供基础贴图与 MatCap 检视。

## Consequences

- `unbound-ui` 在 `apps/showcase` 与独立集成测试中完成全套 3D 视口套件验收后，下游仓（`dunting`、`chahu-render-debugger`）可以独立 Spec 逐步收敛，删除自研拖拽状态机、双节点叠放 hack、粗糙度灰度模拟与重复工具栏。
- `MeshViewportRenderer` 着色器参数演进不再受 128B Push Constants 硬上限束缚，但任何新增纹理槽若突破“单槽 `Albedo | MatCap`”边界须另行发起 ADR 评审。
- 关联架构基线：承接 ADR-0041。

## 修订说明（Issue #1240）

在不突破“单槽 `Albedo | MatCap` 轻量着色、不内置 3D 场景图与骨骼解算器”边界的前提下，为支撑下游多材质静态模型与骨骼蒙皮动画预览（`dunting-3d` / FBX / glTF 资产），补充以下三项轻量扩展：

1. **多材质子网格切片与透明/剔除管线（`MeshSubmesh` / `MeshAlphaMode`）**：
   - 在 `unbound-gpu` 新增 `MeshAlphaMode`（`Opaque` / `Mask { cutoff }` / `Blend`）与 `MeshSubmesh`，为实体三角形补齐背面剔除与半透明混合管线变体（`depth_write = false, blend_enable = true`），并在 `mesh_viewport.frag` 通过 `ubo.material_params.z` 支持 `Mask` 阈值丢弃；`record_viewport` 按“先 `Opaque`/`Mask`、后 `Blend`”两阶段复用现有 512 槽动态 UBO 环逐切片绘制，`submeshes` 为空时完全保持原单 draw 行为。
   - 在 `unbound-app` 配套提供 `MeshSubmeshMaterial`（承载逻辑 `MeshSurfaceTexture` 句柄），在同步至 GPU 及 `DeviceLost` 恢复重放时自动解析为 Bindless 槽位。
2. **动画顶点零分配热更新（`vbo_ring` + `UpdateVertices`）**：
   - `MeshGpuSlot` 引入按在飞帧数惰性分配的 `vbo_ring`，静态网格仍仅占用 1 份 VBO；新增 `MeshViewportRenderer::update_vertices`、`MeshViewportOp::UpdateVertices` 与 `AppContext::update_viewport_mesh_vertices`，在等待当帧槽位围栏退役后原地 `memcpy` 覆写对应环形 VBO 槽位，不重建 `ibo` 与 `edge_ibo`，并支持按需跳过 AABB 重算；`MeshViewportShadow` 同步记录最新顶点与子网格列表以保障 `DeviceLost` 完整恢复。
3. **统计卡片通用扩展行（`Viewport3DStatsOverlayDesc::extra_rows`）**：
   - 为 `Viewport3DStatsOverlayDesc` 新增默认空切片的 `extra_rows: &'a [(&'a str, &'a str)]`，按 `5 + extra_rows.len()` 动态计算展开高度并渲染自定义指标行（如材质数、动画帧率等），免去下游二次叠放自定义卡片。
