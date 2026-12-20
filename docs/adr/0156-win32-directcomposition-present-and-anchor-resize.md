# ADR 0156：Win32 DirectComposition 呈现后端与双轨零抖动锚定缩放

- **Status**：accepted
- **关联议题**：#2417（主 Spec）、#2418（`unbound-gpu` 后端与回退修复）、#2419（`unbound-platform` 窗口样式隔离与锚定钩子）、#2420（`unbound-app` 建窗时序收口与原子提交）、#2421（Windows 2025 DComp+WARP 实测门禁与文档收口）
- **演进关系**：承接并互引 `ADR-0128`（透明窗口条件化 sRGB-Premul Resolve 与双 ThemeLut raw-byte 等价契约）、`ADR-0146`（窗口内容护盾与 `DWMWA_CLOAK` 独立正交契约）。

## Context

在 Windows 11 无边框自绘标题栏窗口中，拖拽上边缘或左边缘缩放时，客户区左上角坐标与交换链尺寸需要同步变化。此前 PR #2397 基于 `VK_KHR_win32_surface` + `Swapchain` 重建的方案仍存在以下局限：

1. **DXGI/DWM 呈现路径缺乏 Visual 偏移锚定能力**：单纯依赖 `VK_KHR_win32_surface` 无法在 `WM_NCCALCSIZE` 阶段与 DWM 合成器共享同一个 Visual 事务来锁定右/下不动边，高频拖拽时仍会出现 1–2 帧的边缘回弹/抖动。
2. **回退路径 `PresentGravity` 校验缺失**：`crates/unbound-gpu/src/surface.rs` 中 `resolve_present_scaling_info` 缺少对 `supported_present_gravity_x/y` 的校验，且 `PreMultiplied` 合成模式下 `PresentGravity` 实际不生效。
3. **建窗样式与动态隐身耦合**：`UnboundUiWindowClass` 带有 `CS_HREDRAW | CS_VREDRAW`，且 `WS_EX_NOREDIRECTIONBITMAP` 无法在 `CreateWindowExW` 之后动态补加；同时 Soft Rasterizer（如 Mesa Lavapipe）依赖 GDI redirection bitmap，误设 `WS_EX_NOREDIRECTIONBITMAP` 会导致黑屏/呈现失败。
4. **门禁“假绿”风险**：云端 Windows 热机为 Lavapipe 软光栅，仅依赖纯逻辑 mock 单测无法验证真实 Win32 DirectComposition API 行为。

## Decision

### 1. `Swapchain` 双后端封装（`VulkanKhr` / `Win32DComp`）

- 在 `crates/unbound-gpu/src/win32_dcomp.rs` 与 `Swapchain` 内部引入枚举后端 `VulkanKhr` / `Win32DComp`，**公开 API 保持 100% 兼容零破坏**。
- `Win32DComp` 采用 **D3D11 + `IDXGIFactory2::CreateSwapChainForComposition`（`DXGI_FORMAT_B8G8R8A8_UNORM` + `DXGI_SWAP_EFFECT_FLIP_DISCARD` + `DXGI_SCALING_STRETCH`）+ 离屏 NT-Handle 共享纹理 + `VK_KHR_win32_keyed_mutex`** 互操作方案。
- 选型由纯函数 `select_swapchain_backend` 统一仲裁：仅在 Windows 平台、非软光栅（`!is_software_rasterizer`）、同时启用 `VK_KHR_external_memory_win32` 与 `VK_KHR_win32_keyed_mutex` 且窗口策略允许时启用 `Win32DComp`；其余环境（Linux/Wayland、Lavapipe、缺少互操作扩展、幽灵窗/纯穿透浮窗、DComp 初始化失败）一律无缝回退 `VulkanKhr`。

### 2. 双轨偏移锚定与零阻塞热路径

- **控制器解耦**：提供线程安全轻量句柄 `Win32DCompVisualController`，跨 `Swapchain` 重建稳定持有，供平台层直接调用 `set_offset` / `reset_offset` / `set_opacity` 与 `commit`。
- **`WM_NCCALCSIZE` 锚定阶段**：`ResizeAnchor` 激活时，由 `NCCALCSIZE_PARAMS.rgrc[1]`（旧）与 `rgrc[0]`（新）经纯函数 `compute_dcomp_anchor_offset` 计算 `dx = old_left - new_left, dy = old_top - new_top`，立即执行 `SetOffsetX2/Y2` + `Commit()` 锁定右/下不动边。
- **`WM_SIZE` 原子提交阶段**：同步完成新帧渲染、Vulkan `vkCmdCopyImage` 写入共享纹理、`KeyedMutex`（`0 -> 1 -> 0`）交接 D3D11 `CopyResource`、`IDXGISwapChain1::Present(0, 0)`，并在同一同步点将 Visual 偏移归零 + `Commit()`。
- **零阻塞不变量**：拖拽 resize 热路径**严禁**调用 `DwmFlush()`、`WaitForCommitCompletion()` 或在 `Win32DComp` 重建时调用全局 `gpu.wait_idle()`；仅等待本后端独享的 `copy_fence`。

### 3. `WS_EX_NOREDIRECTIONBITMAP` 分层隔离与 Visual Opacity 隐身

- **`CreateWindowExW` 与 `Gpu` 时序收口**：仅在确认启用硬件 `Win32DComp` 的普通顶层窗设置 `WS_EX_NOREDIRECTIONBITMAP`；**严禁**在 Lavapipe 软光栅路径启用该扩展样式。
- **窗口类样式清理**：移除 `UnboundUiWindowClass` 的 `CS_HREDRAW | CS_VREDRAW`，避免缩放时无谓整窗重绘失效。
- **DComp 视觉隐身替代动态 `WS_EX_LAYERED`**：启用 `Win32DComp` 的窗口通过 `IDCompositionEffectGroup::SetOpacity2` + `Commit()` 实现 `set_visual_stealth` 与透明度切换，保留 `WS_EX_TRANSPARENT` 穿透语义，不再动态切换 `WS_EX_LAYERED`。幽灵窗（`UnboundUiGhostClass`）、纯穿透浮窗、覆盖层及回退路径维持原 `WS_EX_LAYERED` + `VK_KHR_win32_surface`。
- **与 `ADR-0146` 正交**：DComp Visual Opacity 与 `DWMWA_CLOAK` 相互独立，不干扰 `DWM_CLOAKED_APP` 与外部遮挡位掩码区分，亦不阻塞 Cloak-Before-Reveal 净帧呈现。

### 4. `ADR-0128` Raw-Byte 等价契约

- 离屏共享纹理使用 `DXGI_FORMAT_B8G8R8A8_TYPELESS`（附带 `D3D11_RESOURCE_MISC_SHARED_NTHANDLE | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX`）。
- Vulkan 侧以 `VK_FORMAT_B8G8R8A8_SRGB` + `MUTABLE_FORMAT` 导入并通过 `vkCmdCopyImage` 零转换写入共享纹理；D3D11 `CopyResource` 零转换写入 `DXGI_FORMAT_B8G8R8A8_UNORM` 交换链背缓冲。
- `CompositeAlphaMode::PreMultiplied` 映射为 `DXGI_ALPHA_MODE_PREMULTIPLIED`（1），`Opaque` 映射为 `DXGI_ALPHA_MODE_IGNORE`（3）。
- 完全复用既有 `srgb_premul_resolve.frag`、`R8_UNORM` 字形权重 MRT、双 ThemeLut 与 `OPAQUE_SURFACE` 契约，**严禁**在 DXGI 侧二次 sRGB 编码。

### 5. 回退路径修复与三层测试门禁

- 修复 `crates/unbound-gpu/src/surface.rs` 中 `resolve_present_scaling_info` 缺少 `supported_present_gravity_x/y` 校验的缺陷并补单测，明确标注 `PreMultiplied` 模式下 `PresentGravity` 不生效。
- 门禁分层：
  1. 全平台纯逻辑单测（后端选型、偏移饱和计算、alpha 映射、KeyedMutex 键值交替、控制器无绑定钳制）；
  2. `x86_64-pc-windows-msvc` 目标编译与 `clippy -D warnings`；
  3. 云端 Windows 2025 桌面热机实跑真实 **Win32 DComp + WARP D3D11** 集成测试（`win32_dcomp::dcomp_warp_tests`），覆盖 `WS_EX_NOREDIRECTIONBITMAP` 建窗、`IDCompositionDevice`、`CreateTargetForHwnd`、`CreateSwapChainForComposition`、`SetOffsetX2/Y2`、`SetOpacity2`、`Commit()`、`ResizeBuffers`、清屏 `Present(0, 0)` 与 `PrintWindow(PW_RENDERFULLCONTENT)`。

## Considered Options

| 被否决方案 | 否决原因 |
|------------|----------|
| 直接将 DXGI Composition SwapChain backbuffer NT-Handle 导入 Vulkan | DXGI flip-model backbuffer 在规范与多数驱动上不允许直接携带 `D3D11_RESOURCE_MISC_SHARED_NTHANDLE`，兼容风险高。 |
| 引入 D3D12 互操作栈 | 仓库零 D3D12 依赖与现有 helper（而 D3D11 + DComp + `KeyedMutex` 均已具备复用基础），改造成本高且无额外防抖收益。 |
| 在 `WM_NCCALCSIZE` 内同步完成重建 + 整帧渲染 + `Commit()` + `DwmFlush()` | 重型应用会在 `WM_NCCALCSIZE` 阻塞 Win32 消息泵，`DwmFlush()` 在高频拖拽下锁死 vsync 并放大延迟。 |
| 全局给所有窗口强加 `WS_EX_NOREDIRECTIONBITMAP` 并强改所有 `WS_EX_LAYERED` | 会破坏 `UnboundUiGhostClass`、纯穿透浮窗/覆盖层及 Lavapipe 软光栅回退，回归面过大。 |
| 仅依赖纯状态机 mock 单测作为 DComp 门禁 | 云端 Windows 热机为 Lavapipe，无法覆盖真实 DComp API 行为，存在“假绿”风险。 |

## Consequences

- **正面收益**：硬件 Windows 11 环境下上/左边缘拖拽缩放可通过 DComp Visual 双轨偏移锚定锁定不动边，且全程零 `DwmFlush` / 全局 `wait_idle` 阻塞；软光栅与非 Windows 平台保持零回归无缝回退。
- **边界与成本**：`Win32DComp` 路径额外维护一份 D3D11 设备、离屏共享纹理与本地 `copy_fence`，但避免了在 Vulkan 侧重做整套 DXGI/DComp 语义。

## Windows 11 物理 GPU 人工回归矩阵清单

| 编号 | 验收场景 | 验证要点 | 通过判据 |
|------|----------|----------|----------|
| **M1** | Mica / Tabbed / Acrylic 后景 | 深浅双主题切换、窗口激活/失焦、移动与缩放 | 后景材质透出正常、无黑边/闪烁、`WS_EX_NOREDIRECTIONBITMAP` 下标题栏与客户区无缝衔接 |
| **M2** | `ADR-0128` sRGB-Premul 色差 | 对比透明云母窗与不透明实底子树中的卡片、控件、抗锯齿字形 | 无二次 gamma 转换导致的发白/发暗，字形墨量与 PR #2397 基线一致 |
| **M3** | 上/左边缘拖拽帧序列 | 快速往返拖拽上边缘、左边缘、左上角 3–5 秒（录屏逐帧检查） | 右/下不动边稳定锚定无 1–2px 抖动，无拉伸残影、无黑闪、无消息泵卡顿 |
| **M4** | `ADR-0146` 内容护盾与 Cloak | 启用护盾执行最小化/恢复、锁屏解锁、瞬隐瞬显与 `set_visual_stealth` | 无历史脏帧闪现，`SetOpacity(0.0)` 与 `DWMWA_CLOAK` 互不死锁，Iconic 缩略图正常 |
| **M5** | RTSS / 第三方叠加层环境 | 开启 RivaTuner Statistics Server (RTSS) 帧率叠加后启动并拖拽缩放 | 若发生挂钩异常或互操作创建失败，可平滑回退 `VulkanKhr` 且不崩溃、不黑屏 |
