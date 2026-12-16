# ADR-0117：托管离屏缩略图降采样、稳定纹理槽原位覆写与隔离沙盒捕获契约

- **状态**：部分取代（2026-12-16 修订：第 3 节主窗子树离屏捕获、只读隔离 `ViewBuilder` 沙盒捕获及第 5 节 `OffscreenSnapshotHost` 已被 **ADR-0133** 主帧后 ROI GPU Blit 架构取代并彻底移除；第 1、2、4 节中面向 **ADR-0105 `DragProxy`** 的 `capture_element_snapshot`、`rasterize_primitives_offscreen_supersampled`、托管纹理槽原位覆写纯 `PAINT` 契约及标签稳定锚点/稳态查询完整保留并继续生效）
- **关联工单**：`unbound-ui/unbound-ui#1640`（父 Spec）、`#1641`、`#1642`、`#1643`、`#1750`（增量补齐 Spec）、`#1751`
- **关联 ADR**：ADR-0105、ADR-0107、**ADR-0133**（部分取代）
- **编号说明**：父 Spec `#1640` 原规划顺延编号为 `0114`，因 `0114-unified-declarative-settings-center-and-extension-architecture.md` 已先期占用，按 `docs/adr/` 连续编号顺延定号为 `ADR-0117`。

## 背景

在桌面应用中展示页面缩略图、拖拽预览或悬停浮层卡片时，存在四类跨 crate 基础设施缺口：

1. **缩小展示缩略图缺乏超采线性降采样**：既有 `Renderer::rasterize_primitives_offscreen` 直接按目标物理尺寸光栅化输出，缺少 `2x` 超采绘制后经 `vkCmdBlitImage(LINEAR)` 降采样路径，导致缩小展示界面子树时细线与文本出现明显锯齿。
2. **动态刷新离屏快照缺乏托管纹理槽原位覆写与延迟销毁**：应用层若直接持有裸 `SharedSnapshotTexture` 并频繁重建 `ExternalTextureHandle`，会引起 Bindless 槽位抖动或迫使上层触碰底层渲染器与 Vulkan 句柄；同时固定尺寸预览容器的纹理替换若触发 `DirtyFlags::ALL`，会违背 ADR-0107 的纯 `PAINT` 局部脏区快路径。
3. **缺少主窗子树离屏降采样与只读隔离沙盒捕获原语**：静态后台页在主窗口未切换时无法直接从当前 `Scene` 截取，而直接在主 `ViewBuilder` 中挂载后台页会污染主 `WidgetStateStore`、焦点管理器与命中测试树。
4. **标签栏缺少稳定 ID 锚点与抽屉展开稳态查询**：`TabsDesc` 节点键按索引而非稳定 `TabItem.id` 派生，`VerticalTabStripWidget` 缺少折叠态 `120ms` 展开稳态查询接口，导致悬停预览浮层难以对齐或与展开过渡动画冲突。

## 决策

### 1. `unbound-gpu` 离屏 `2x` 超采与 `vkCmdBlitImage(LINEAR)` 降采样（`#1641`）

- **接口与行为**：`Renderer::rasterize_primitives_offscreen_supersampled` 支持按超采倍率（如 `2.0x`）将 `SceneUpload` 绘制至临时颜色附件（支持透明清屏与可选 `SnapshotFeather` 右/下边缘羽化），并在同一命令缓冲区末尾通过 `vkCmdBlitImage(..., vk::Filter::LINEAR)` 降采样至目标物理尺寸 `SharedSnapshotTexture`。
- **资源与布局契约**：
  - `SharedSnapshotTexture::allocate` 补充 `TRANSFER_DST` 用途标志；
  - 输出 `SharedSnapshotTexture` 物理尺寸精确等于目标物理尺寸，并收敛至 `SHADER_READ_ONLY_OPTIMAL` 布局；
  - 降采样全程在 GPU 队列完成，零 `wait_idle()`、零 CPU 回读；临时超采附件在命令提交后立即经 `Renderer::retire_shared_snapshot_texture` 移交 `DeferredDestroyQueue` 按 `frames_in_flight` 延迟销毁。
  - 原 `Renderer::rasterize_primitives_offscreen` 委托至 `1.0x` 路径保持完全向后兼容。

### 2. `unbound-app` 托管 `ExternalTextureHandle` 原位覆写与局部 `PAINT` 脏区（`#1642`）

- **托管绑定与原位覆写接口**：
  - `Renderer::rebind_external_texture` 支持在已分配的 Bindless 外部槽位原地重新绑定新的 `VkImageView` 与 `VkSampler`，保持槽位号不变；
  - `AssetHub::bind_shared_snapshot_texture` / `AssetHub::overwrite_shared_snapshot_texture` 与 `ManagedExternalTextureOp::BindSnapshot` 配合，将 `SharedSnapshotTexture` 所有权交由渲染宿主（`WindowHostCore` / `OffscreenTestHarness`）托管；
  - 原位覆写时保留既有 `ExternalTextureHandle` 与同一 Bindless 槽位号，旧 `SharedSnapshotTexture` 自动移交 `Renderer::retire_shared_snapshot_texture` 延迟销毁；同一帧内未提交的连续覆写自动合并丢弃前序暂存快照。
- **纯 `PAINT` 局部脏区联动（承接 ADR-0107）**：
  - `WindowHostCore` 与 `OffscreenTestHarness` 在原位覆写时不调用 `invalidate()`，仅触发 `invalidate_paint()`；
  - `AppRuntime::frame` 消费 `dirty_in_place_external_handles` 并扫描引用该槽位的 `PrimType::Image` 图元，将精确物理像素包围盒并入 `damage_rect`，在保持 `CpuRedrawTier::Tier1ZeroLayout`（零布局重排）的同时精准命中 GPU `PartialRedraw`。

### 3. 主窗 `Scene` 子树捕获与只读隔离离屏 `ViewBuilder` 沙盒（`#1642`）【已由 ADR-0133 取代并移除】

- **主窗子树降采样捕获**：`AppRuntime::capture_subtree_snapshot_offscreen` 基于 `capture_element_snapshot` 直接从最近帧 `SceneCollector` 与 `World` 提取目标宿主容器键子树并执行 GPU 超采降采样，绝不二次触发 `app.view()`。
- **只读隔离沙盒**：`AppRuntime::build_offscreen_sandbox_snapshot` 与 `capture_offscreen_sandbox_snapshot` 通过临时隔离的 `World`、`SceneCollector`、`LayoutSolver`、`WidgetStateStore`、`FocusManager`、`OverlayManager`、`AssetHub` 与事件通道运行声明式视图与 `layout_pending(true)`，并在返回前完整还原主运行时状态；`AppState` 仅以不可变 `&A::State` 传入，严禁修改主 `WidgetStateStore`、焦点状态、悬停命中树或触发主 `AssetHub` 懒加载。

### 4. `unbound-widgets` 标签栏稳定 ID 锚点与折叠展开稳态（`#1643`）

- `TabsDesc` 与 `VerticalTabStripWidget` 暴露基于稳定标签 ID 的单项锚点键与可视矩形查询，同时保留原有索引键向后兼容；
- `VerticalTabStripWidget` 与 `VerticalTabStripHoverState` 暴露折叠态 `120ms` 展开动画完成后的稳态判定接口，供上层抑制过渡期冲突弹卡并精准锚定预览浮层。

### 5. 真窗受管离屏快照宿主 `OffscreenSnapshotHost<'a>` 与沙盒图集同步（`#1751`）【宿主路径已由 ADR-0133 取代并移除，富内容提示与待绑纹理唤醒契约保留】

- **对称受管帧前上下文**：新增窄封装句柄 `OffscreenSnapshotHost<'a>`（内部托管 `&mut unbound_gpu::Renderer`，严禁向外暴露裸 `Renderer` 或 Vulkan 句柄），仅暴露 `capture_subtree_offscreen` 与 `capture_sandbox_offscreen` 两项受管能力；由 `BeforeRenderContext<'a, A>` 统一承载当前 `AppRuntime<A>` 与 `Option<OffscreenSnapshotHost<'a>>`，在单窗宿主（`WindowedRunner::with_on_before_render_context` / `run_windowed_with_before_render_context`）、多窗宿主（`MultiWindowConfig::with_on_before_render_context` / `MultiWindowCoordinator::with_on_before_render_context`）与离屏测试宿主（`OffscreenTestHarness::with_on_before_render_context`）对称暴露。
- **沙盒只读 `AssetHub` 视图**：`AppRuntime::build_offscreen_sandbox_snapshot` 期间通过 `AssetHub::readonly_sandbox_view` 为沙盒 `ViewBuilder` 提供主资产中心的只读查询视图，允许查询已有外部纹理就绪态（`external_texture_slot` / `external_texture_state` 等）与已驻留图集元数据，但所有写操作与队列均落于临时沙盒实例并在返回时销毁，绝不污染主资产表。
- **光栅化前强制图集 flush**：`build_offscreen_sandbox_snapshot` 保留沙盒内收集的 `extra_atlas_uploads` 至 `deferred_atlas_uploads`；`capture_offscreen_sandbox_snapshot` 在调用 `Renderer::rasterize_primitives_offscreen_supersampled` 之前强制通过 `renderer.atlases()` 将 `glyph_cache`、`icon_atlas` 与 `extra_atlas_uploads` 全部脏区 flush 上传至 GPU，确保后台页首次渲染的未缓存文字与图标在离屏快照中完整呈现而非空白。
- **富内容托管提示与待绑纹理首帧刷新**：`emit_tooltip_shell` 将外壳固定于所属 `OverlayKind::Tooltip` 的基准层级且内容容器抬升至 `z_base + 1`，避免遮挡低层级自定义子内容；控件自带 `OverlaySurface` 的命中节点归属（`overlay_hit_owners`）纳入 `is_key_in_overlay_subtree` 判定，使折叠垂直标签栏展开浮层内的合法锚点不被误拦截；`AppRuntime::has_pending_dirty` 纳入外部纹理待提交脏状态，确保待绑外部纹理完成宿主绑定后必定唤醒下一帧重绘。

## 不变量与红线

- **零 CPU 回读与分层隔离（ADR-0105）**：严禁像素回读再上传；应用业务层不得直接持有或操作裸 `Renderer` 与 Vulkan 图像/视图句柄。
- **零主树状态污染**：只读离屏 `ViewBuilder` 沙盒执行前后，主 `WidgetStateStore`、焦点节点与命中路由区域必须完全一致。
- **在飞帧安全回收**：`SharedSnapshotTexture` 原位覆写与释放必须经 `DeferredDestroyQueue` 等待 `frames_in_flight` 帧退役后再销毁底层 Vulkan 资源。

## 后果

- **收益**：消除缩小展示缩略图的锯齿，消除动态刷新预览时的 Bindless 槽位抖动与全树重排开销，并在框架层确立跨页面静态预览与悬浮锚定的通用基础设施。
- **约束**：新增固定容器内预览刷新需通过 `AssetHub::overwrite_shared_snapshot_texture` 保持同一 `ExternalTextureHandle`，且不得在业务层绕过 `AssetHub` 直接销毁仍在渲染器绑定的快照句柄。
