# CustomViewportPass v2 宿主契约升级、两阶段录制与内置网格视口色彩闭环（承接 ADR-0041 / ADR-0088）

- **Status**: accepted

在 ADR-0041 与 ADR-0088 确立的轻 UI 宿主边界下，`unbound-ui` 坚持不在核心框架内演进重型 3D 引擎，而以受控离屏渲染通道承载外部 3D 渲染内核。然而原有 `CustomViewportPass` 仅提供单阶段 `record_pass` 回调，存在五类结构性缺口：

1. **缺少受控设备上下文**：外部渲染器无法在不触碰宿主裸 `vk::Queue` 与 `Swapchain` 的前提下获取物理设备属性、内存类型辅助、Bindless 描述符集布局或执行加锁的一次性命令提交；
2. **缺少确定性生命周期与显存计量钩子**：注销 Pass、替换 Pass、销毁 `Renderer` 或 `DeviceLost` 拆旧设备时无法通知外部释放 `vk::Pipeline`/`vk::Buffer`/`vk::Image`，也无法将外部 GPU 显存纳入 DevTools VRAM 盘点；
3. **缺少帧同步代次与只读 Bindless 视图**：外部渲染器无法拿到 `frame_index`、`frame_slot`、`completed_generation` 与只读 `bindless_set`，难以安全驱动自身的延迟销毁队列与 Per-Frame Ring；
4. **单阶段录制锁死在主 `cmd_begin_rendering` 内**：无法在同一命令缓冲区内于主离屏 Pass 之前执行 Shadow Map、Compute 调度、环境预滤波或自定义 `cmd_pipeline_barrier2`，也未预留外部自管多 Pass 渲染图模式；
5. **门面工厂缺失与内置网格着色器色彩断层**：`unbound-ui` 门面 `UnboundApp` 尚未透出自定义视口 Pass 工厂注册入口；同时 `mesh_viewport.frag` 未对 Albedo 纹理做 `srgb_to_linear` 解码，输出端亦缺少 ACES Filmic 色调映射与 `linear_to_srgb` 编码，与主 UI 着色器 `uber.frag` 默认 `flags: 0`（执行 `srgb_to_linear`）叠加产生二次伽马压暗。

## 关键架构裁决

1. **原地演进 `CustomViewportPass` v2（首期不拆独立 ABI crate）**：
   - 继续在 `unbound-gpu::custom_pass` 内演进宿主契约，守住 `unbound-ui` 永不反向依赖外部 3D 引擎的单向无环拓扑；`Viewport3D` 容器套件与 `Viewport3DState` 保留在 UI 框架层，保障纯 2D 桌面应用保持零重型 3D 编译负担。
   - **ADR-0093 修订注记**：经 [ADR-0093](0093-custom-viewport-boundary-and-3d-decoupling.md) 裁决，3D 专属控件套件（`Viewport3D` 等 7 个控件）、`Viewport3DState`、`AppEvent::Viewport3D` 与内置网格渲染器（`MeshViewportRenderer` 及着色器）均已整体剥离至独立 3D 生态；`ViewportRenderPassDesc` 已移除 `camera` / `wireframe_overlay` / `show_grid` 三字段，`Viewport3DManager` 与 `VramCategory::Viewport3D` 更名为领域无关的 `CustomViewportManager` 与 `VramCategory::CustomViewport`；本文档确立的 `CustomViewportPass` v2 受控设备上下文、两阶段录制、确定性生命周期、显存归因与 `DeviceLost` 工厂重放契约保持有效并作为唯一离屏 GPU 视口宿主契约继续演进。

2. **受控设备上下文（`ViewportDeviceContext`）**：
   - 仅向生命周期钩子暴露 `instance`、`physical`、`device`、`properties`、`memory_properties`、`graphics_queue_family`、`frames_in_flight`、`khr_dynamic_rendering`、`khr_synchronization2`、`bindless_set_layout`、`memory_type_index_for_bits(...)` 与加锁的 `with_single_time_cmd(...)`。
   - **安全红线**：严禁裸露 `vk::Queue` 或 `Swapchain`，所有一次性上传与提交均由宿主在命令池锁与图形队列互斥锁保护下完成，杜绝 Vulkan 外部同步违例。

3. **确定性生命周期与显存计量钩子**：
   - 为 `CustomViewportPass` 新增 `on_attach(&mut self, dev: &ViewportDeviceContext<'_>) -> Result<(), GpuError>`、`on_detach(&mut self, dev: &ViewportDeviceContext<'_>)` 与 `vram_bytes(&self) -> u64`（均提供默认实现以保持兼容）。
   - 注册时触发 `on_attach`（失败自动回滚 Bindless 槽位且不调用 `on_detach`）；替换、注销与 `Renderer::destroy`（先于 `Pipelines::destroy`，确保 `bindless_set_layout` 仍有效）按 `ViewportId` 升序确定性触发 `on_detach`（幂等防重入）。
   - `CustomViewportPass::vram_bytes()` 汇总至 `Viewport3DManager::vram_bytes()`、`GpuMemoryLedger::viewport_3d_bytes` 与 DevTools `vram_inventory_snapshot`。

4. **帧同步视图（`ViewportFrameInfo`）与两阶段录制**：
   - 新增 `ViewportFrameInfo`（`frame_index`、`frame_slot`、`completed_generation`、只读 `bindless_set`），在录制阶段透传给 `pre_render` 与 `record_pass`。
   - 新增 `pre_render(&mut self, ctx: &ViewportPrePassContext<'_>)`，在宿主前置屏障与 `cmd_begin_rendering` 之前执行（命令缓冲区处于 Pass 之外），支持 Shadow Map、Compute 与自定义 `cmd_pipeline_barrier2`。
   - 在 `ViewportRenderPassDesc` 新增 `target_mode: RenderTargetMode`（默认 `HostManaged`，预留 `ExternalGraph`）：`ExternalGraph` 模式下跳过宿主 `cmd_begin_rendering`/`cmd_end_rendering`，由外部渲染图自行起止 Dynamic Rendering，结束后仍由宿主统一执行 `COLOR_ATTACHMENT_OPTIMAL -> SHADER_READ_ONLY_OPTIMAL` 屏障兜底。

5. **离屏色彩空间契约（`ViewportColorSpace`）与内置网格视口色彩闭环**：
   - 在 `ViewportRenderPassDesc` 新增 `color_space: ViewportColorSpace`，默认锁定 `SrgbEncodedUnorm8`（`R8G8B8A8_UNORM`，与 `Viewport3D` 默认 `flags: 0` 及 `readback_viewport_rgba8` 100% 闭环），预留 `LinearRgba16F` 供后续按需接入 `IMAGE_FLAG_LINEAR_SOURCE`。
   - 修复 `crates/unbound-gpu/shaders/mesh_viewport.frag`：对 Albedo 纹理输入执行 `srgb_to_linear`，在统一线性空间完成 GGX 光照后执行 ACES Filmic 色调映射与 `linear_to_srgb` 输出编码，消除二次伽马压暗并维持中灰与高光准确性。

6. **门面工厂注册与 `DeviceLost` 确定性重放**：
   - 在 `unbound-ui` 门面层新增 `ViewportPassRegistrar` 与 `UnboundApp::register_viewport_pass_factory(&mut self, registrar: &mut ViewportPassRegistrar)`，并重导出 `CustomViewportPass` v2 相关类型，使高层应用无需直接耦合 `WindowedRunner`。
   - `unbound-app` 的 `recover_gpu`（以及 `OffscreenTestHarness::simulate_device_lost_recovery`）严格执行“失效 GPU 槽位 → `wait_idle` → 销毁旧 `Renderer`（触发全部旧 Pass `on_detach`）→ 重建新设备与 `Renderer` → 重放全部工厂并触发新实例 `on_attach` → 首帧离屏像素恢复”。

## Considered Options

- **首期拆出独立 `unbound-viewport-abi` crate**：虽然能让外部渲染内核跳过 `unbound-gpu` UI 着色器编译，但会增加工作区跨 crate 维护面；一期直接在 `unbound-gpu` 演进成本最低，且类型边界已清晰隔离，未来可无痛下沉。
- **直接向外部 Pass 暴露 `&Gpu` 或裸 `vk::Queue`**：容易绕过宿主 `graphics_queue_lock` 与 `single_time_lock` 引发 Vulkan 队列外部同步竞态，也会泄露 `Swapchain` 内部实现；改用受控 `ViewportDeviceContext` 与加锁 `with_single_time_cmd`。
- **首期同步实现 `LinearRgba16F` 全链路运行时切换与回读转码**：会放大一期变更面并增加软光栅回归复杂度；一期锁定 `SrgbEncodedUnorm8` 默认闭环并仅预留 `LinearRgba16F` 枚举。

## Consequences

- 外部独立 3D 渲染引擎可通过稳定的公开契约接入 `unbound-ui`，在零循环依赖与零裸队列风险前提下实现多 Pass PBR/阴影/计算管线与确定性资源回收。
- 既有仅实现 `viewport_id` 与 `record_pass` 的轻量 `CustomViewportPass` 与 `MeshViewportRenderer` 保持源代码与运行期向后兼容。
- 关联架构基线：承接 ADR-0041 与 ADR-0088。
