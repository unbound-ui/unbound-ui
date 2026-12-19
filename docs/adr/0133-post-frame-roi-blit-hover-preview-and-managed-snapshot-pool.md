# ADR-0133：主帧后 ROI GPU Blit 悬停预览架构、硬件 sRGB 契约与托管快照缓存池

- **状态**：已采纳（2026-12-16，已依 `#2006` / `#2007` / `#2008`、`#2112` / `#2113` / `#2114`、`#2155` / `#2156` 及 `#2300` / `#2301` 修订）
- **关联工单**：`unbound-ui/unbound-ui#1901`（首期 Spec）、`#1902`、`#1903`、`#1904`、`#1905`；`#2006`（预浮层实时更新与零分配回收池 Spec）、`#2007`、`#2008`；`#2112`（`OverlayKind::HoverPreview` 顶层通道与 `TopMost` 子段分层 Spec）、`#2113`、`#2114`；`#2155`（标签悬停预览比例保真、去描边、视口自适应高度与放大尺寸 Spec）、`#2156`；`#2300`（多目标悬停预览实时托管与 per-ROI 内容指纹隔离 Spec）、`#2301`
- **取代 / 关联 ADR**：部分取代 ADR-0117（废除旧离屏子树与沙盒捕获路径，保留 `ADR-0105` `DragProxy` 元素快照契约）；对齐 ADR-0035、ADR-0062、ADR-0105、ADR-0107、ADR-0123、ADR-0126、ADR-0128

## 背景

ADR-0117 曾为框架提供了离屏子树光栅化与隔离 `ViewBuilder` 沙盒捕获原语，但在真实多标签桌面场景下暴露出四类结构性缺陷：

1. **Backdrop Scratch 互斥导致输出纹理未初始化全黑**：帧末提交路径中 `is_using_scratch()` 分支与 `record_external_snapshot_finalize` 为互斥分支，启用 scratch 缓冲时跳过超采回落 Blit，导致输出 `SharedSnapshotTexture` 保持 `UNDEFINED` 布局与全零纯黑像素。
2. **硬件 sRGB 二次伽马压暗**：`SharedSnapshotTexture`（`B8G8R8A8_SRGB`）在 Vulkan 硬件采样时已完成 `sRGB → Linear` 解码，但采样链路未全局透传 `IMAGE_FLAG_LINEAR_SOURCE`，导致深灰与暗色界面严重压暗失真。
3. **离屏子树与沙盒路径的通道盲区与显存爆炸**：离屏路径以透明黑清屏并丢弃背景、滚动态、`CanvasPass` 与 `CustomViewport` 通道，且按整页物理分辨率分配纹理，高分屏下极易触顶显存限制并产生缩小混叠锯齿。
4. **缺少框架级悬停预览托管闭环**：缺少跨窗共享且受双硬顶约束的快照缓存池、统一处理 400ms 延迟 / 300ms 同组零延迟切换 / 子节点防闪烁 / 移入卡片保活的悬停会话状态机，以及具备 L1/L2/L3 自动退化与浮层材质合规的声明式预览卡片控件。

首期（`#1901`）落地后，在「悬停预览实时更新」场景进一步暴露出三项演进缺口（`#2006`）：
1. **整帧末抓图把浮层截进预览**：主帧末捕获位于所有 `z >= 1000` 浮层之后，悬停预览卡自身、弹窗与菜单会被反向拍进预览，形成递归画中画与遮挡残留。
2. **实时刷新频率下的逐帧分配与显存抖动**：每次捕获均新建目标纹理与两步降采样中间纹理 `mid_tex`，高频更新下触发持续的 Vulkan 分配/销毁开销。
3. **宿主未自动闭环内容脏检测与尾帧收敛**：`ActivePreviewCaptureScheduler` 未内置托管于 `AppRuntime`，且缺少「内容层变更 `0ms` 即捕 / 连续变化节流 + 尾帧保底停表 / 排除浮层与重绑自激」的端到端调度闭环。

## 决策

### 1. 预浮层 Z 切分 ROI GPU Blit、PartialRedraw 守卫与硬件 sRGB 契约（`#1902` / `#2007`）

- **全局硬件 sRGB 线性源透传**：资产中枢（`AssetHub`）全局识别硬件 sRGB 纹理（含 `SharedSnapshotTexture`）并在着色器采样路径统一透传 `IMAGE_FLAG_LINEAR_SOURCE`，同时惠及标签悬停预览与 `DragProxy`，彻底消除二次伽马压暗（标定色块误差 `|ΔRGB| <= 2/255`）。
- **预浮层（Pre-Overlay）Z 切分插入点**：`PostFrameRoiCaptureRequest` 新增 `max_z_cutoff: Option<u16>`（默认 `Some(DEFAULT_PRE_OVERLAY_Z_CUTOFF)` = `Some(1000)`）。在主帧合成序列中，渲染器在 `z < max_z_cutoff` 的内容层及其对应的 `BackdropComposite` 完成后、任何 `z >= max_z_cutoff` 的浮层/弹窗/菜单/预览卡片提交之前，从当前最终合成目标（支持 `is_using_scratch() ∈ {false, true}` 与 `SurfaceStyle::Solid/Mica/Acrylic`）执行 ROI GPU Blit，彻底杜绝预览卡片或弹窗进入自身截图。当显式指定 `max_z_cutoff: None` 时退化为整帧末捕获。
- **`PartialRedrawGuards` 局部重绘守卫**：当该帧存在预浮层 ROI 捕获请求（`req.max_z_cutoff.is_some()`）或需要镜像回拷（`needs_mirror`）时，强制该帧跳过 `PartialRedraw` 局部脏区裁剪并走全帧提交（`FullRedrawReason::PostFrameRoiCapture`），确保整块 ROI 像素完整且不被上一帧残留浮层或局部裁剪污染；不捕获的常规帧继续享受 `PartialRedraw` 快路径。
- **两步线性降采样与零回读**：目标 `SharedSnapshotTexture` 物理尺寸硬封顶对称包络 `<= 768×768`（保持源 ROI 纵横比）；源 ROI 长边超过目标尺寸 `2×` 时执行两步线性降采样抑制细线与文字缩小混叠（瞬态中间纹理封顶 `<= 1536×1536`）。全程零二次布局、零 `app.view()` 重入、零 CPU 像素回读，天然覆盖 `Canvas`、`CustomViewport` 与滚动态。

### 2. 围栏退役快照回收池与持久 `mid_tex` Scratch（`#2007` / `#2008`）

- **围栏退役零分配复用（`RecycledSnapshotPool`）**：被覆写或淘汰的 `SharedSnapshotTexture` 经 `DeferredDestroyQueue` 按 `frames_in_flight` 围栏退役后，在尺寸与格式完全匹配且未超过回收池预算上限（`MAX_RECYCLED_SNAPSHOT_COUNT = 4`、`MAX_RECYCLED_SNAPSHOT_BYTES = 6 MiB`）时回流至回收池，供后续同尺寸 ROI 捕获直接复用，实现稳态高频实时更新期间 `snapshot_gpu_alloc_count` 零增长。
- **持久可复用 `mid_tex` Scratch**：两步降采样所需的中间纹理持久化缓存于渲染器内部，仅在中间尺寸变化时按需重建，避免每帧创建销毁。
- **单帧归零联防红线**：`Renderer::purge_snapshot_recycle_pool(&mut self)` 与 `SnapshotCachePool::purge_all()`、外部显存压力动态归零（`effective_max_bytes() == 0`）、`DeviceLost` 与窗口 Resize 联动，保证 `purge_all()` 后 1 帧内同时清零池中条目、回收池与 `mid_tex` 临时缓冲（`snapshot_recycle_and_scratch_bytes() == 0`）。

### 3. 跨窗共享双硬顶 `SnapshotCachePool` 与内置实时捕获调度闭环（`#1903` / `#2008`）

- **进程级跨窗零拷贝共享**：`SnapshotCachePool`（`Arc<Mutex<...>>`）在同 `Arc<Gpu>` 多窗口间零拷贝共享与原位覆写，继续维持 `Tier1ZeroLayout` 与 GPU `PartialRedraw` 纯 `PAINT` 局部脏区快路径（ADR-0107）。
- **双硬顶严格 LRU 淘汰**：同时受**显存字节硬顶（默认 `16 MiB`）+ Bindless 槽位硬顶（`<= 48` 槽，占全局 512 槽 `< 10%`）**双约束严格 LRU 淘汰；淘汰、覆写与清空后的旧纹理一律经 `DeferredDestroyQueue` 按 `frames_in_flight` 延迟销毁或回流回收池。
- **内置托管实时捕获调度（`AppRuntime` + `ActivePreviewCaptureScheduler`，`#2300` / `#2301` 多目标扩展）**：
  - 业务侧可通过 `AppRuntime::set_active_preview_capture_targets`（或 `BeforeRenderContext` 同名接口）一次性声明单窗口内所有可见激活标签组的 `ActivePreviewCaptureTarget`（`SnapshotCacheKey`、内容区逻辑 ROI、悬停/播放态标志与可选显式 `content_revision`）；既有单目标 `set_active_preview_capture_target(Option<ActivePreviewCaptureTarget>)` 保留为单行薄委托兼容入口。
  - **Per-key 状态隔离 + 单帧单票据优先级仲裁 + 尾帧保底停表**：`ActivePreviewCaptureScheduler` 按 `SnapshotCacheKey` 独立维护 `active_since_ms`、`pending_trailing`、`trailing_deadline_ms` 与 `pending_trailing_revision`，目标集合更新时自动回收已移出旧键状态。切入激活页首帧与静态空闲后的首次离散变化默认 `0ms` 即捕（`stable_delay_ms = 0.0`）；连续变化期间默认悬停/活跃播放 `33ms`（`~30 Hz`）、非悬停后台 `100ms`（`~10 Hz`），并支持 `ActivePreviewCaptureConfig::realtime()`（`0ms` 逐帧实时）。`prepare_post_frame_roi_capture` 每帧严格按 `hovering > active_playback > missing/Stale > dirty` 优先级至多排入 **1** 个主帧预浮层 ROI Blit 票据，其余变更键保留独立 `trailing_deadline_ms` 并由 `AppRuntime::next_wake_in()` 汇集最小剩余唤醒时长，静止后自动停表归零唤醒；`has_pending_post_frame_roi_capture_work` 与 `should_request_redraw_after_snapshot_commit` 同步覆盖完整多目标集合。
  - **Per-ROI 内容层轻量修订指纹与零自激保证**：`AppRuntime::compute_active_preview_content_revision` 纳入 `roi_logical` 量化尺寸（捕获分屏拖拽子面板尺寸变化）、仅对与目标 `roi_logical`（含 `aabb_clip`）相交的 `CanvasPass` / `UiPass` / `BackdropRequest` / `CustomViewport` 参与哈希，并将全局视频帧上传计数严格门控于 `target.active_playback == true`，与可选显式 `content_revision` 合并；严格排除 `z >= max_z_cutoff` 的浮层变化（含悬停预览卡片自身）及 `sync_snapshot_cache_pool` 重绑引起的纯 `PAINT` 重绘，杜绝跨分屏误触发与自激重捕循环。
  - **统一闭环提交**：`WindowRunner`、`MultiWindowRunner` 与 `OffscreenTestHarness` 统一通过 `prepare_post_frame_roi_capture` 与 `finish_post_frame_roi_capture` 经由 `ActivePreviewCaptureScheduler::commit_capture` 完成提交与陈旧票据退役，彻底消除绕过调度器的割裂路径。
- **通用治理扩展接口（零业务耦合）**：提供 `PreviewCaptureGate` 准入拦截回调、`invalidate(key)`、`purge_all()`、`MemoryPressureBudgetCallback` 外部显存压力动态收紧回调，以及主题、DPI、Resize 与 `DeviceLost` 自动失效；支持 L2 静态标准 SDR 外部纹理零拷贝查询（HDR 与自定义视口统一走 L1 主帧 ROI Blit）。
- **彻底移除旧子树与沙盒路径（零兼容层）**：删除 `capture_subtree_offscreen`、`capture_subtree_snapshot_offscreen`、`capture_sandbox_offscreen`、`capture_offscreen_sandbox_snapshot` 与 `OffscreenSnapshotHost`；**完整保留**面向 ADR-0105 `DragProxy` 的 `capture_element_snapshot` 及其底层光栅化链路。

### 4. 托管悬停会话 `HoverPreviewSession` 与声明式 `TabHoverPreviewCard`（`#1904`）

- **独立托管 `HoverPreviewSession`**（`unbound-widgets`，并经 `unbound-app` 与 `unbound-ui` Facade 重导出）：
  - 封装 `400ms` 冷态延迟（`TAB_HOVER_PREVIEW_DELAY_MS`）、`300ms` 同组零延迟切换预热窗口（`TAB_HOVER_PREVIEW_WARMUP_MS`）与跨组严格隔离；
  - 支持 `HoverPreviewTarget::owned_nodes` 归属判定，指针在标签主体与关闭按钮等子节点间移动时不重置计时、不闪烁；
  - 支持指针移入预览卡片自身区域保活（Interactive Bridge，附带 `180ms` 过渡宽限期）；
  - 自动联动拖拽抑制（`is_hover_preview_suppressed()`）与垂直标签栏展开稳态（`is_expand_steady()`），非稳态或抑制期间强制收起并清空预热窗口；
  - 提供 `needs_timer_tick()` / `next_deadline_ms()` 支持静止零唤醒停表。
- **声明式 `TabHoverPreviewCardDesc` & `emit_tab_hover_preview_card`**：
  - 严格通过 `SurfaceChrome::overlay` 渲染顶层交互非阻断浮层底板（`OverlaySurface::hover_preview` / `OverlayKind::HoverPreview`，落入 `ZBand::TopMost` 低段 `60_000..=61_999`，严格高于 `WindowOverlay` 浮动抽屉并低于 `Tooltip` 高段 `62_000+`），暴露单一真源 `TabHoverPreviewCardDesc::overlay_entry(overlay_node, anchor_node) -> OverlayEntry` 并由 `emit_tab_hover_preview_card` 内部复用，保留命中热区以支撑 Interactive Bridge，同时保持 `z >= DEFAULT_PRE_OVERLAY_Z_CUTOFF (1_000)` 自动排除于预浮层 ROI 捕获，纳入 `scripts/check_overlay_hygiene.py` 静态防回退门禁零告警；
  - 自动响应四档 `SurfaceStyle` 与 `reduced_motion` 零延迟瞬切契约（ADR-0123 / ADR-0126）；
  - **真实纵横比自适应高度、去内描边与放大默认宽度（`#2155` / `#2156`）**：默认卡片宽度 `TAB_PREVIEW_CARD_WIDTH = 360.0dp`（内容槽宽 `336.0dp`），已物理移除固定图像高度配置（`TAB_PREVIEW_CARD_IMAGE_HEIGHT` / `image_height` / `with_image_height`）；L1/L2 有效纹理依据真实 `physical_size` 推导自然图像高度并经 `place_adaptive_popup`（ADR-0106 单一真源）按窗口安全视口自适应落位，不设固定像素高度上限；高度受限时维持稳定外框宽度并在可用槽内执行严格 `contain` 等比缩放与水平居中（极小槽 `< 16.0dp` 或零维纹理安全跳过图像槽）；移除 `media_rect` 上的 1px `Token::CONTROL_STROKE` 内描边，保留图像 `4.0dp` 内圆角与外层 `SurfaceChrome::overlay` 浮层边框；
  - 内置三层退化模型（`TabPreviewMedia` / `resolve_tab_preview_media`）：L1 主帧热快照 → L2 静态 SDR 零拷贝 → L3 结构化元数据兜底卡（图标 + 标题 + 摘要 + 可选状态徽章），当纹理缺失、`Pending`、失效或被门控拦截时自动退化至 L3，**结构性消灭纯黑占位块**；
  - 首期默认采用主窗非阻断内联浮层（`TabPreviewHostMode::InlineOverlay`），并在平台层与浮窗宿主预留 `GhostPurpose::PreviewPopup`、`TabPreviewHostMode::FloatingHostOverflow` 及 `FloatingWindowSpec::preview_popup_ghost` 原生透明溢出浮窗扩展口。

## 不变量与红线

1. **单向隔离与零业务耦合**：所有类型、接口、文档与测试均以通用 GUI 原语建模，严禁耦合任何下游应用概念。
2. **零 CPU 像素回读与无磁盘 I/O（ADR-0062 / ADR-0105）**：捕获与缓存全驻留 GPU/内存，严禁 GPU→CPU 回读再上传或磁盘持久化读写。
3. **色彩、预浮层洁净与配额硬不变量**：`SharedSnapshotTexture` 采样标定误差 `|ΔRGB| <= 2/255`；默认 `max_z_cutoff = Some(1000)` 严禁浮层进入预览截图；单张预览物理尺寸 `<= 768×768`（两步降采样中间纹理 `<= 1536×1536`，回收池预算 `<= 6 MiB`）；池严格受字节硬顶与 `<= 48` Bindless 槽位硬顶约束；稳态连续更新零新增 GPU 分配；`purge_all()` 在 1 帧内将池、回收池与 `mid_tex` 显存一并归零。
4. **静止停表与零自激不变量**：内容未变化时不得因悬停卡片展示或 `sync_snapshot_cache_pool` 重绑触发新一轮捕获，尾帧收敛后 `next_deadline_ms()` 必须归零停表。
5. **浮层材质门禁与 `DragProxy` 无损保留**：`tab_hover_preview.rs` 严禁手写 `Token::OVERLAY_BG`、`Token::SURFACE_RAISED` 或独立 `BackdropRequest`；`capture_element_snapshot` 与跨窗 `DragProxy` 链路保持完整可用。

## 后果

- **收益**：彻底根治高分屏黑帧、二次伽马压暗、自定义视口盲区、浮层画中画自拍与实时刷新显存抖动；业务侧只需声明 `ActivePreviewCaptureTarget` 即可自动获得 0ms 离散即捕、33ms/100ms 连续节流、尾帧保底收敛与静止停表的实时悬停预览。
- **约束**：冷启动未激活页与被 `PreviewCaptureGate` 拦截的标签不尝试离线沙盒重绘，统一呈现清晰、零闪黑的 L3 结构化元数据兜底卡；原生溢出浮窗由 `GhostPurpose::PreviewPopup` 扩展口在后续独立演进。
