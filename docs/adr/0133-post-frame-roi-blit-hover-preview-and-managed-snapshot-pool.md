# ADR-0133：主帧后 ROI GPU Blit 悬停预览架构、硬件 sRGB 契约与托管快照缓存池

- **状态**：已采纳（2026-12-16）
- **关联工单**：`unbound-ui/unbound-ui#1901`（父 Spec）、`#1902`、`#1903`、`#1904`、`#1905`
- **取代 / 关联 ADR**：部分取代 ADR-0117（废除旧离屏子树与沙盒捕获路径，保留 `ADR-0105` `DragProxy` 元素快照契约）；对齐 ADR-0035、ADR-0062、ADR-0105、ADR-0107、ADR-0123、ADR-0126、ADR-0128

## 背景

ADR-0117 曾为框架提供了离屏子树光栅化与隔离 `ViewBuilder` 沙盒捕获原语，但在真实多标签桌面场景下暴露出四类结构性缺陷：

1. **Backdrop Scratch 互斥导致输出纹理未初始化全黑**：帧末提交路径中 `is_using_scratch()` 分支与 `record_external_snapshot_finalize` 为互斥分支，启用 scratch 缓冲时跳过超采回落 Blit，导致输出 `SharedSnapshotTexture` 保持 `UNDEFINED` 布局与全零纯黑像素。
2. **硬件 sRGB 二次伽马压暗**：`SharedSnapshotTexture`（`B8G8R8A8_SRGB`）在 Vulkan 硬件采样时已完成 `sRGB → Linear` 解码，但采样链路未全局透传 `IMAGE_FLAG_LINEAR_SOURCE`，导致深灰与暗色界面严重压暗失真。
3. **离屏子树与沙盒路径的通道盲区与显存爆炸**：离屏路径以透明黑清屏并丢弃背景、滚动态、`CanvasPass` 与 `CustomViewport` 通道，且按整页物理分辨率分配纹理，高分屏下极易触顶显存限制并产生缩小混叠锯齿。
4. **缺少框架级悬停预览托管闭环**：缺少跨窗共享且受双硬顶约束的快照缓存池、统一处理 400ms 延迟 / 300ms 同组零延迟切换 / 子节点防闪烁 / 移入卡片保活的悬停会话状态机，以及具备 L1/L2/L3 自动退化与浮层材质合规的声明式预览卡片控件。

## 决策

### 1. 主帧后 ROI GPU Blit 降采样捕获与全局硬件 sRGB 契约（`#1902`）

- **全局硬件 sRGB 线性源透传**：资产中枢（`AssetHub`）全局识别硬件 sRGB 纹理（含 `SharedSnapshotTexture`）并在着色器采样路径统一透传 `IMAGE_FLAG_LINEAR_SOURCE`，同时惠及标签悬停预览与 `DragProxy`，彻底消除二次伽马压暗（标定色块误差 `|ΔRGB| <= 2/255`）。
- **解除 `is_using_scratch()` 互斥缺陷**：重构帧末提交路径，依据当前实际最终合成 Color Attachment 精确指定 Blit 源并补齐 Vulkan 图像布局转换屏障与同步，`is_using_scratch() ∈ {false, true}` 均不得产出未初始化黑帧。
- **主帧后 ROI GPU Blit 原语**：直接从主帧最终合成结果裁切目标内容区 ROI，执行 GPU-to-GPU 线性降采样 Blit 至目标 `SharedSnapshotTexture`（物理尺寸硬封顶 `<= 512×320`，保持源 ROI 纵横比）；当源 ROI 长边超过目标尺寸 `2×` 时自动执行两步线性降采样抑制细线与文字缩小混叠。全程零二次布局、零 `app.view()` 重入、零 CPU 像素回读，自然覆盖 `Canvas`、`CustomViewport` 与滚动态。

### 2. 跨窗共享双硬顶 `SnapshotCachePool` 与旧路径零兼容清理（`#1903`）

- **进程级跨窗零拷贝共享**：新增 `SnapshotCachePool`（`Arc<Mutex<...>>`），同 `Arc<Gpu>` 下多窗口直接零拷贝共享与原位覆写，继续维持 `Tier1ZeroLayout` 与 GPU `PartialRedraw` 纯 `PAINT` 局部脏区快路径（ADR-0107）。
- **双硬顶严格 LRU 淘汰**：同时受**显存字节硬顶（默认 `16 MiB`）+ Bindless 槽位硬顶（`<= 48` 槽，占全局 512 槽 `< 10%`）**双约束严格 LRU 淘汰；淘汰、覆写与清空后的旧纹理一律经 `DeferredDestroyQueue` 按 `frames_in_flight` 延迟销毁。
- **激活态稳定后脏节流调度**：放弃脆弱的切离瞬间捕获，改由 `ActivePreviewCaptureScheduler` 在切入激活页稳定后捕获首帧，后续内容脏变更按 `<= 2 Hz`（悬停当前激活页或活跃播放态 `<= 4 Hz`）轻量刷新；切离瞬间池中热快照已 100% 就绪，零切离卡顿。
- **通用治理扩展接口（零业务耦合）**：提供 `PreviewCaptureGate` 准入拦截回调、`invalidate(key)`、`purge_all()`（1 帧内释放槽位并归零显存计数）、`MemoryPressureBudgetCallback` 外部显存压力动态收紧回调，以及主题、DPI、Resize 与 `DeviceLost` 自动失效；支持 L2 静态标准 SDR 外部纹理零拷贝查询（HDR 与自定义视口统一走 L1 主帧 ROI Blit）。
- **彻底移除旧子树与沙盒路径（零兼容层）**：删除 `capture_subtree_offscreen`、`capture_subtree_snapshot_offscreen`、`capture_sandbox_offscreen`、`capture_offscreen_sandbox_snapshot` 与 `OffscreenSnapshotHost`；**完整保留**面向 ADR-0105 `DragProxy` 的 `capture_element_snapshot` 及其底层光栅化链路。

### 3. 托管悬停会话 `HoverPreviewSession` 与声明式 `TabHoverPreviewCard`（`#1904`）

- **独立托管 `HoverPreviewSession`**（`unbound-widgets`，并经 `unbound-app` 与 `unbound-ui` Facade 重导出）：
  - 封装 `400ms` 冷态延迟（`TAB_HOVER_PREVIEW_DELAY_MS`）、`300ms` 同组零延迟切换预热窗口（`TAB_HOVER_PREVIEW_WARMUP_MS`）与跨组严格隔离；
  - 支持 `HoverPreviewTarget::owned_nodes` 归属判定，指针在标签主体与关闭按钮等子节点间移动时不重置计时、不闪烁；
  - 支持指针移入预览卡片自身区域保活（Interactive Bridge，附带 `180ms` 过渡宽限期）；
  - 自动联动拖拽抑制（`is_hover_preview_suppressed()`）与垂直标签栏展开稳态（`is_expand_steady()`），非稳态或抑制期间强制收起并清空预热窗口；
  - 提供 `needs_timer_tick()` / `next_deadline_ms()` 支持静止零唤醒停表。
- **声明式 `TabHoverPreviewCardDesc` & `emit_tab_hover_preview_card`**：
  - 严格通过 `SurfaceChrome::overlay` 渲染非阻断浮层底板（`OverlaySurface::floating_chrome`），纳入 `scripts/check_overlay_hygiene.py` 静态防回退门禁零告警；
  - 自动响应四档 `SurfaceStyle` 与 `reduced_motion` 零延迟瞬切契约（ADR-0123 / ADR-0126）；
  - 内置三层退化模型（`TabPreviewMedia` / `resolve_tab_preview_media`）：L1 主帧热快照 → L2 静态 SDR 零拷贝 → L3 结构化元数据兜底卡（图标 + 标题 + 摘要 + 可选状态徽章），当纹理缺失、`Pending`、失效或被门控拦截时自动退化至 L3，**结构性消灭纯黑占位块**；
  - 首期默认采用主窗非阻断内联浮层（`TabPreviewHostMode::InlineOverlay`），并在平台层与浮窗宿主预留 `GhostPurpose::PreviewPopup`、`TabPreviewHostMode::FloatingHostOverflow` 及 `FloatingWindowSpec::preview_popup_ghost` 原生透明溢出浮窗扩展口。

## 不变量与红线

1. **单向隔离与零业务耦合**：所有类型、接口、文档与测试均以通用 GUI 原语建模，严禁耦合任何下游应用概念。
2. **零 CPU 像素回读与无磁盘 I/O（ADR-0062 / ADR-0105）**：捕获与缓存全驻留 GPU/内存，严禁 GPU→CPU 回读再上传或磁盘持久化读写。
3. **色彩与配额硬不变量**：`SharedSnapshotTexture` 采样标定误差 `|ΔRGB| <= 2/255`；单张预览物理尺寸 `<= 512×320`；池严格受字节硬顶与 `<= 48` Bindless 槽位硬顶约束；`purge_all()` 在 1 帧内显存归零。
4. **浮层材质门禁与 `DragProxy` 无损保留**：`tab_hover_preview.rs` 严禁手写 `Token::OVERLAY_BG`、`Token::SURFACE_RAISED` 或独立 `BackdropRequest`；`capture_element_snapshot` 与跨窗 `DragProxy` 链路保持完整可用。

## 后果

- **收益**：彻底根治高分屏黑帧、二次伽马压暗、自定义视口盲区与关闭按钮悬停闪烁，同时大幅降低维护复杂度并统一多窗口显存治理。
- **约束**：冷启动未激活页与被 `PreviewCaptureGate` 拦截的标签不再尝试离线沙盒重绘，而是统一呈现清晰、零闪黑的 L3 结构化元数据兜底卡；原生溢出浮窗由 `GhostPurpose::PreviewPopup` 扩展口在后续独立演进。
