# ADR-0107：声明式动画保活、控件 `tick` 协议、两级零布局重绘与 Swapchain Damage Ring 局部重绘

- **状态**：已采纳（2026-12-13）
- **关联工单**：`unbound-ui/unbound-ui#1402`（父 Spec）、`#1403`、`#1404`、`#1405`、`#1406`
- **关联 ADR**：ADR-0030、ADR-0037

## 背景

在本次架构治理之前，`unbound-ui` 的动画保活与局部重绘链路存在四类结构性瓶颈：

1. **动画保活散落且与布局脏错误耦合**：持续动画活跃性散落在 `has_active_icon_animations` 等局部标志中，且窗口主循环的 `keep_animating` 误绑定 `DirtyFlags::LAYOUT`（`needs_rebuild()`），缺乏统一的帧级需求聚合与声明式控件 `tick` 协议；Facade 层 `UnboundApp::draw(&mut self, ctx: &AppContext, canvas: &mut UiCanvas<'_>)` 也缺少零破坏的绘制期保活入口。
2. **保活路径误触忙等绕过 `FramePacer`**：`WindowedRunner`、`MultiWindowCoordinator` 与 `unbound-ui/src/app.rs` 在 `keep_animating == true` 时调用了 `window.request_redraw()` / `pacer.request_immediate()`，触发 Win32/X11/Wayland 后端的 `any_redraw -> continue` 短路，绕过 `FramePacer::next_wake(now)` 与高精度定时器休眠，在 `MAILBOX`/高刷/软件光栅环境下造成单核忙等。
3. **纯视觉动画触发全量视图重建与布局**：`AppRuntime` 在纯视觉动画帧误置 `force_rebuild = true`，迫使每 16ms 重跑整棵 `app.view()`、Taffy 布局与 `HitRouter` 重建，在重型页面下造成毫秒级 CPU 抖动。
4. **GPU 端缺乏局部重绘闭环**：即便每帧仅有一个小尺寸加载环旋转，GPU 仍执行全屏 `AttachmentLoadOp::CLEAR` 与全场景剔除、排序和光栅化，缺少自动物理像素脏区推导、多缓冲交换链每图脏区历史追踪与着色器级脏区剔除。

## 决策

### 1. 框架级动画保活与零破坏 `UiWidget::tick` 协议（`#1403`）

- **帧级动画需求聚合（`AnimationDemand`，`crates/unbound-app/src/lib.rs`）**：在 `AppRuntime` 引入 `AnimationDemand` 枚举（`Continuous` / `AtFps(u32)` / `After(Duration)`），经内部 `AnimationDemandTracker` 聚合为连续节拍保活或单次离散唤醒。`AppRuntime::has_active_animations()` 统一收口活跃持续动画、未收敛 `PAINT` 过渡、ScaleOSD 与 Splash，彻底解除 `WindowedRunner` 与 `MultiWindowCoordinator` 的 `keep_animating` 对 `DirtyFlags::LAYOUT`（`needs_rebuild()`）的错误绑定。
- **零破坏 `UiWidget::tick` 协议（`crates/unbound-widgets/src/ergonomics.rs`）**：在 `UiWidget` trait 新增带默认空实现的 `fn tick(&self, _state: &mut Self::State, _dt: f32, _policy: MotionPolicy) -> WidgetTickOutcome`；`WidgetTickOutcome` 以 `repaint`、`relayout`、`keep_animating` 三个正交布尔字段（及 `IDLE`、`repaint_once()`、`repaint_and_continue()`、`relayout_and_continue()` 构造器）精确区分纯重绘、重排与持续保活。运行时在挂载探测阶段支持传入 `dt == 0.0` 查询初始活跃性而不推进相位，并维护活跃可 `tick` 控件索引表自动步进内置动画控件。
- **声明即注册与 Facade 零破坏保活**：
  - `AnimatedIcon`、`ProgressDesc::indeterminate()` 与框架自驱 `SpinnerDesc::spinning()`（`crates/unbound-widgets/src/spinner.rs`，内部以负值哨兵相位标识自驱模式并保留显式 `SpinnerDesc::new(rect, phase)` 向后兼容，配合持久化 `SpinnerState` 与 `SPINNER_ROTATIONS_PER_SEC`）在声明发射时自动注册动画需求；
  - `AppContext::request_animation_frame()`（`crates/unbound-ui/src/app.rs`）与 `UiCanvas::request_animation_frame()`（`crates/unbound-ui/src/canvas.rs`）通过内部可变性实现，使 Facade `UnboundApp::draw` 在不修改签名、零破坏的前提下支持绘制期保活。
- **解析矢量描边红线不变**：旋转图标与加载环继续使用 `primitive::arc_stroke`（`PRIM_ARC`）直绘，严禁引入三角函数贴点或图集帧动画。

### 2. `FramePacer` 节拍唤醒与防空转契约（`#1403`）

- **彻底移除保活路径忙等绕过**：帧末 `keep_animating == true` 时**仅**置位 `pacer.set_animating(true)`，移除 `WindowedRunner`、`MultiWindowCoordinator` 与 `unbound-ui/src/app.rs` 保活路径中对 `window.request_redraw()` 与 `pacer.request_immediate()` 的误调，恢复 `pacer.next_wake(now)` + 高精度定时器休眠。
- **可见性与无障碍守卫**：严格遵循 ADR-0030（失焦可见不降帧；最小化、隐藏或完全遮挡时进入 `Suspended` 零唤醒）与 ADR-0037（`motion_policy.reduced_motion == true` 时停止旋转类连续动画保活并切回静态帧）。
- **离散定时不拉起连续节拍**：`CaretBlink` 等离散定时任务继续通过 `AnimationDemand::After(Duration)` 与 `app.next_wake()` 走单次唤醒，不得置位 `pacer.animating`。

### 3. CPU 侧两级零布局局部重绘快路径与自动脏区推导（`#1405`）

- **Tier 1（`CpuRedrawTier::Tier1ZeroLayout`，通用零布局 Paint-Only）**：移除纯视觉动画对 `force_rebuild = true` 的误置；当本帧仅存在 `DirtyFlags::PAINT`（无 `LAYOUT`/`ALL` 或输入拓扑变更）时，跳过 Taffy 布局并在热区未变时跳过 `HitRouter` 重建，直接复用既有布局 `Rect`。
- **Tier 2（`CpuRedrawTier::Tier2DirectPatch`，内置动画槽位原语直写，跳过 `app.view()`）**：
  - `UiWidget::supports_tier2_direct_patch(&self) -> bool` 显式声明控件是否满足「恒定图元数 + 恒定载荷数 + 纯视觉自驱推进」契约（覆盖 `AnimatedIcon`、`ProgressDesc::indeterminate()` 与 `SpinnerDesc::spinning()`）；
  - 完整帧记录活跃槽位元信息 `RetainedAnimSlot`；当本帧**仅由内置动画槽位 `tick` 触发**且无任何外部业务脏、用户输入或覆盖层变更时，跳过整棵 `app.view()`、布局与 `HitRouter`，仅原地重新发射活跃动画槽位并直写 `collector.primitives` / `payloads` 切片；
  - 一旦检测到任一槽位图元数、载荷数或结构变化，完整恢复缓冲并自动无感退回 Tier 1 / 全帧。运行时暴露 `last_cpu_redraw_tier()` 及 Tier 1、Tier 2 与回退次数的确定性计数器。
- **自动物理像素脏区推导（`diff_primitives_with_damage`，`crates/unbound-widgets/src/diff.rs`）**：对比前后帧图元与载荷表，同步产出增量上传计划 `SceneDiff` 与物理像素 `DamageRect`（`SceneDiffWithDamage`）。即便图元本体未变、仅引用载荷（如 `PRIM_ARC` 旋转角）变化，也纳入脏区并集；计算物理像素 AABB 时完整计入 `GpuTransform`、`shadow * 3.0` + 2px AA 外扩，并与 `clip_idx` 及视口求交。遇 `SceneDiff::Whole` 或载荷表长度变化时返回 `damage: None` 触发全帧回退。

### 4. GPU 侧 Swapchain Damage Ring 局部重绘与安全回退守卫（`#1404`）

- **Swapchain Per-Image Damage Ring（`SwapchainDamageRing` / `DamageRect`，`crates/unbound-gpu/src/damage.rs`）**：为交换链每张图像维护自上次渲染以来的错帧脏区历史并集与 `rendered` 标记。首帧或从未渲染过的图像强制走 `VK_IMAGE_LAYOUT_UNDEFINED + AttachmentLoadOp::CLEAR` 完成初始化；已渲染过的图像在满足全部守卫条件时走 `PRESENT_SRC_KHR -> COLOR_ATTACHMENT_OPTIMAL`。
- **零额外缓冲着色器脏区剔除（128B `PushConstants` 铁律）**：严格维持 `PushConstants` 128 字节上限不变，复用 `cull.comp` 阶段未占用的 `scratch_bda5`（偏移 120，8B），经 `DamageRect::pack_u64` / `unpack_u64` 按小端 4×`u16` 打包物理像素 `render_damage` `[x0, y0, x1, y1]`；`cull.comp` 在 `pc.scratch_bda5 != 0ul` 时直接剔除脏区外所有静态图元，同步削减 RadixSort 与片元着色开销。
- **防重影局部 RenderPass**：局部渲染路径采用 `AttachmentLoadOp::LOAD` + `cmd_set_scissor(render_damage)` + Pass 内 `cmd_clear_attachments(COLOR | DEPTH, render_damage)`，彻底消除半透明与预乘 Alpha 残影。
- **全帧安全回退守卫（`PartialRedrawGuards` / `FullRedrawReason`）**：命中以下任一条件即确定性退回全帧 `AttachmentLoadOp::CLEAR`：
  1. `UnrenderedTarget`（首帧/未渲染交换链图像）或 `ExtentChanged`（窗口缩放/交换链重建）；
  2. `SceneDiffWhole`（全量场景上传）、`CameraChanged`（相机/视口/DPI 变更）或 `ThemeChanged`（主题 LUT/清屏色变更）；
  3. `BackdropActive`（毛玻璃 Kawase 跨像素模糊活跃）、`CustomViewportActive`（外部 3D 视口 Pass 活跃）、`CanvasLayerActive`（独立前导画布层活跃）或 `AlphaEraseActive`（离屏 Alpha 擦除羽化通道）；
  4. `WsiNoPreserve`（WSI 后端不保证历史帧保真）；
  5. `FullDamageRequested`、`EmptyDamage`、`AreaThresholdExceeded`（合并脏区面积超过视口 40% 默认阈值）或 `CoordinatesOutOfRange`（坐标超过 `u16::MAX`）。
- **渲染闭环与可选增量呈现**：`Renderer::render_into_swapchain_ring`（`crates/unbound-gpu/src/frame.rs`）统一调度脏区规划、回退守卫与渲染提交，并返回 `(FrameStats, Option<DamageRect>)` 透传给 `Swapchain::present_outcome_with_damage`（`crates/unbound-gpu/src/surface.rs`）；设备层可选协商 `VK_KHR_incremental_present`，在驱动支持时经 `VkPresentRegionsKHR` 向合成器透传局部脏区，不支持该扩展的驱动（含 Lavapipe）自动静默跳过。

## 备选方案与淘汰理由

- **淘汰特判式保活补丁**：仅修补 `has_active_icon_animations` / `ProgressState` 无法覆盖通用 `AnimatedIcon`、`SpinnerDesc`、Facade `UnboundApp` 与未来动画控件，会持续积累特判债。
- **淘汰保活路径保留 `window.request_redraw()` 靠 FIFO 背压限帧**：绕过 `FramePacer::next_wake` 与高精度定时器休眠，在 `MAILBOX`/高刷/Lavapipe 下导致单核忙等，违背 ADR-0030。
- **淘汰仅做 Tier 1 不做 Tier 2 原语直写**：在重型页面下每 16ms 重跑整棵 `app.view()` 仍有毫秒级 CPU 抖动，无法兑现「仅重绘变化区域」的性能目标。
- **淘汰 Retained Offscreen Color Surface + Blit**：额外常驻一张全屏 RGBA8 显存（4K 约 32MB）且每帧增加一次显存拷贝带宽，综合收益逊于零额外显存的 Swapchain Damage Ring。

## 影响与验证

- **回归与门禁覆盖**：
  - `crates/unbound-app/tests/integration/animation_keepalive_regression.rs`：覆盖声明式保活、`UiWidget::tick`、`FramePacer` 禁忙等、`reduced_motion` 停转与 Facade `request_animation_frame()`；
  - `crates/unbound-app/tests/integration/partial_redraw_regression.rs`：覆盖 CPU Tier 1 / Tier 2 命中与结构变更自动回退、自动脏区推导与端到端局部重绘链路；
  - `crates/unbound-gpu/tests/partial_redraw_parity.rs`：断言 partial redraw 与 full redraw 输出逐像素等价，覆盖首帧 `UNDEFINED + CLEAR`、全帧守卫回退及 `VK_KHR_incremental_present` 可选协商。
- **跨仓兼容边界**：`unbound-ui` 对外公共 API 保持零破坏兼容（`chahu-render-debugger`、`pengj-env`、`unbound-3d` 无需同步改造）；下游 `dunting` 后续仅需推进 submodule 并将状态栏 2 处手工相位 `SpinnerDesc` 迁移至 `SpinnerDesc::spinning()`。
