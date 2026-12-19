# ADR-0102：多窗 GPU 设备丢失恢复熔断与非 Panic 运行期故障报告

- **Status**: accepted
- **Relates to**: ADR-0068（Opt-in 崩溃诊断报告与框架边界）

## 背景与决策

ADR-0068 建立了基于 `std::panic::set_hook` 的结构化 `PanicReport` 与 `CrashBreadcrumbRing`，但只覆盖触发 Rust `panic!` 的致命异常。对于 `GpuError::DeviceLost`（`VK_ERROR_DEVICE_LOST`）等**非 Panic 运行期故障**：

1. 多窗协调器 `MultiWindowCoordinator` 此前在 `wait_for_previous_frame`、`acquire_outcome`、`render_into_swapchain`、`present_outcome` 遇到 `DeviceLost` 时仅执行 `invalidate_all_windows_bc7()` 并继续事件循环，未重建共享 `Gpu` 设备与各窗口 `Renderer` / `Swapchain`，导致每一帧持续输出 `[unbound-app] Waiting for previous frame failed: DeviceLost`；
2. 进程未 panic 也不退出，ADR-0068 无法感知或上报此类不可逆渲染故障。

为此我们在框架层确立以下决策：

1. **多窗共享设备全量自愈（`recover_shared_gpu`）**：
   - `MultiWindowCoordinator` 与单窗 `window_runner` 对齐，在任意帧阶段捕获 `DeviceLost` 时，先记录 `"gpu_recovery"` 内存面包屑，再按“子对象 → `Swapchain` → `Surface` → `Renderer` → 共享 `Gpu`”顺序安全释放全部失效 Vulkan 句柄、失效全部窗口的外部纹理 / 视频表面 / 3D 视口槽 / BC7 图集与布局缓存，随后重建共享 `Gpu` 与各存活窗口的 `Surface` / `Swapchain` / `Renderer` / `AtlasSet` 并请求重绘。
   - 偶发 TDR 或驱动重置若能一次自愈，则静默恢复不打扰用户；一旦任意窗口正常完成一帧 `present`，重置连续故障计数。

2. **GPU 恢复熔断（GPU Recovery Circuit Breaker）**：
   - 引入纯内存计数与时间窗熔断器 `GpuRecoveryBreaker`（默认时间窗 15 秒内连续 3 次 `DeviceLost` 或恢复失败即触发熔断）。
   - 触发熔断后停止无限重试死循环，转交运行期故障报告通道并安全返回 `Flow::Exit` 退出事件循环，杜绝无设备僵尸窗口空转刷屏。

3. **非 Panic 运行期故障报告（`RuntimeFaultReport`）**：
   - 在 `unbound-app::crash` 新增 `RuntimeFaultKind`、`RuntimeFaultReport`、`RuntimeFaultConfig`、`install_runtime_fault_handler` 与 `report_runtime_fault`，复用 ADR-0068 的 `CrashBreadcrumbRing`、`RuntimeMetadata`、无头/CI 守卫与 `unbound-platform::show_native_crash_dialog`（遵守 ADR-0062 零隐式磁盘 I/O，通过 `on_fault` 回调交由宿主决定是否落盘）。

## Considered Options

- **仅在 `multi_window.rs` 补 `recover_shared_gpu`，不设熔断与故障报告**：若显卡驱动彻底挂死或硬件故障导致重建必败，仍会陷入 `DeviceLost -> recover -> DeviceLost` 死循环，且用户与开发者均无法获取诊断现场。
- **每次 `DeviceLost` 立即弹窗报错**：Windows 桌面偶发驱动 TDR 原本可无感自愈，每次弹窗会严重打断正常使用。

## Consequences

- 多窗应用在偶发 `DeviceLost` 时可无感重建恢复；在连续恢复失败时由熔断器兜底，输出结构化 Markdown 故障报告并弹窗引导用户复制，同时回调通知宿主应用。

## 演进注记：RTSS 启动期呈现扩展自动降级、弹窗模态心跳守卫与宿主入口环境变量边界

- **RTSS 探测下沉与启动期自动降级**：`RTSS_VULKAN_LAYER_MODULE`（`"RTSSVkLayer64.dll"`）与零依赖 Win32 FFI `detect_rtss_vulkan_layer_loaded()` 下沉至 `unbound-gpu` 作为唯一真相源，`unbound-app` 多窗与单窗协调器统一复用。`Gpu::new()` 在 `vkCreateInstance` 之后、`resolve_device_extensions` 与 `vkCreateDevice` 之前探测到 RTSS 隐式层时，自动调用 `strip_optional_present_extensions` 剥离 4 项可选呈现扩展（`VK_EXT_present_mode_fifo_latest_ready`、`VK_KHR_present_mode_fifo_latest_ready`、`VK_KHR_present_wait`、`VK_EXT_swapchain_maintenance1`），并将降级标记记入 `GpuInitDiagnostics`；非 RTSS 环境零行为变更。
- **原生崩溃弹窗模态心跳守卫**：`unbound-platform::show_native_crash_dialog` 入口通过 RAII 持有 `MainLoopHeartbeat::global().enter_modal_guard()`，确保 `MessageBoxW` 阻塞期间主循环处于 `ModalLoop` 且退出或异常展开后精确还原原阶段，消除外部看门狗在用户阅读崩溃弹窗期间产生的假阳性挂起转储。
- **跨仓环境变量与零重建红线边界**：`unbound-ui` 框架层继续严守零环境变量读取/修改红线（不触碰 `VK_LOADER_LAYERS_DISABLE` / `DISABLE_RTSS_LAYER`）以及 `AbortRtssLayerConflict` 零重建硬熔断（检测到 RTSS 或清理后 `strong_count > 1` 时 `vkCreateDevice` 调用次数严格为 `0`）；下游宿主应用可在自身绝对单线程 `main()` 入口按精准层名自主决定是否屏蔽 RTSS 隐式层，并自行维护逃生阀与外部子进程环境变量隔离。

## 演进注记：非 RTSS 设备丢失免等待销毁与 2.0s 超时熔断门控

- **失活销毁与正常关闭分离（`Gpu::destroy_after_device_lost` / `mark_device_lost`）**：在非 RTSS 环境下发生 `VK_ERROR_DEVICE_LOST` 时，部分显卡驱动在 `vkDeviceWaitIdle`、`vkGetPipelineCacheData` 或主线程同步 `vkDestroyDevice` 期间仍可能隐式等待失活队列并永久挂死。为此 `unbound-gpu` 新增 `Gpu::mark_device_lost()` 与 `Gpu::destroy_after_device_lost()`：
  - **正常关闭路径**：保持完整 `flush_pipeline_cache()`、`device_wait_idle()` 与全量 Vulkan 对象销毁，确保零资源泄漏；
  - **`DeviceLost` 路径**：一经标记失活即短路跳过全部 `wait_idle()`、`wait_graphics_queue_idle()`、`wait_for_fences()` 与 `flush_pipeline_cache()`，多窗协调器与单窗运行器均不再对失活设备调用 `wait_idle()`。
- **后台线程 `2.0s` 超时销毁门控与零叠建熔断**：`run_gpu_recovery_gate` 将唯一持有旧设备的 `destroy_after_device_lost()` 下沉至独立后台线程（`"unbound-gpu-destroy"`），经由 `2.0s` `recv_timeout` 门控：
  - **`2.0s` 内完成释放**：确认旧 `VkDevice` 彻底释放，放行既有单次保守重建（保留偶发 TDR 无感自愈）；
  - **`2.0s` 超时挂死或后台线程异常退出**：主线程脱离该后台线程不再阻塞，立即返回 `SharedGpuRecoveryError::UnrecoverableCircuitBreaker` 且 `vkCreateDevice` / 重建回调调用次数严格为 `0`（严守旧设备未释放禁止叠建新设备的红线），经 `RuntimeFaultReport` 上报并优雅退出事件循环，为宿主应用留出安全关闭资源与状态落盘的窗口。
