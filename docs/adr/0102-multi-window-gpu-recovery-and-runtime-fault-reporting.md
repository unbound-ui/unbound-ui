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
