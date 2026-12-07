# 跨平台进程内存（RAM）与 Vulkan 显存预算（VRAM）一手探测接口调研报告

> 调研日期：2026-12-07  
> 关联工单：[unbound-ui/unbound-ui#862](https://github.com/unbound-ui/unbound-ui/issues/862)  
> 调研范围：Khronos Vulkan 官方规范、`ash` 0.38.0、Microsoft Win32 PSAPI 官方文档、`windows` 0.62.2 crate、Linux 内核 `/proc` 官方文档、Microsoft `mimalloc` 与 `libmimalloc-sys` 一手接口，以及 `unbound-ui` 现有仓库源码（`Cargo.toml`、`crates/unbound-gpu/src/device.rs`、`crates/unbound-platform/src/telemetry.rs`、`crates/unbound-app/src/telemetry.rs`、`crates/unbound-host/src/lib.rs`）审计。

---

## 1. 核心结论与决策摘要

1. **仓库已有良好底座，但存在“静默回退为 `0`/估算值”而非显式 `unavailable` 的契约缺口**：
   - `unbound-gpu` 已在 `crates/unbound-gpu/src/device.rs:1011, 1258, 2090–2120` 将 `VK_EXT_memory_budget` 注册为可选设备扩展，并通过 `ash` 0.38 的 `vkGetPhysicalDeviceMemoryProperties2` 实现了无阻塞显存预算查询 `Gpu::query_vram_telemetry`。
   - `unbound-platform` 已在 `crates/unbound-platform/src/telemetry.rs:107–164` 基于工作区已有的 `windows = "0.62.2"` 与 Linux `/proc` 实现了零重依赖主机/进程内存采集。
   - **关键差距**：现有 `HostMemoryTelemetry`（`unbound-platform/src/telemetry.rs:12–21`）与 `GpuVramTelemetry`（`unbound-gpu/src/device.rs:150–161`）在不支持、失败或无 GPU 时均静默回退为 `0` 或近似值；Windows 侧尚未升级至 `PROCESS_MEMORY_COUNTERS_EX`/`EX2`（缺少 `PrivateUsage` / `PeakWorkingSetSize` / `PrivateWorkingSetSize`）；Linux 侧仅解析 `VmRSS`（缺少 `VmSize`、`VmHWM`、`RssAnon`、`RssFile`）；Vulkan 侧尚未对驱动违约上报 `heapBudget > heap.size` 做钳位防护，也未区分硬件 GPU 与软光栅（Lavapipe/SwiftShader）的模拟显存堆。
2. **Vulkan 显存预算（`VK_EXT_memory_budget`）**：
   - 由于 `unbound-gpu` 硬性要求物理设备 API `>= 1.2.0`（`crates/unbound-gpu/src/device.rs:1444`），`VK_KHR_get_physical_device_properties2` 已内建于 **Vulkan 1.1 核心**，**无需额外请求实例扩展**；直接通过 `ash::Instance::get_physical_device_memory_properties2` 链入 `vk::PhysicalDeviceMemoryBudgetPropertiesEXT` 即可实现零队列同步、无 GPU 停顿的只读查询。
   - 必须对单堆执行 `heap_budget.min(heap.size)` 钳位（防范 Windows Intel iGPU 驱动真实存在的 `heapBudget > heap.size` 违约 Bug），并对 `budget.saturating_sub(usage)` 做饱和减法（规范明确允许 `heapUsage > heapBudget`）。
3. **跨平台进程内存（RAM）零重依赖方案**：
   - **Windows**：复用工作区已启用的 `windows` 0.62.2 `Win32_System_ProcessStatus` 特性（`Cargo.toml:109`），使用 `GetProcessMemoryInfo` / `K32GetProcessMemoryInfo` 配合 `PROCESS_MEMORY_COUNTERS_EX`（Windows Vista+ 稳定获取 `WorkingSetSize`、`PeakWorkingSetSize`、`PrivateUsage`），并可按需优先探测 `PROCESS_MEMORY_COUNTERS_EX2`（Windows 10/11 22H2 2023-09+ 额外获取与任务管理器一致的 `PrivateWorkingSetSize`），失败自动回退 `EX`。单次系统调用耗时微秒级。
   - **Linux / WSL2**：优先读取 `/proc/self/status` 一次提取 `VmSize`、`VmRSS`、`VmHWM`、`RssAnon`、`RssFile`、`RssShmem`（建议复用固定栈缓冲避免堆分配）；若仅需极速 `VmSize`/`VmRSS`/`shared` 三元组，可选读单行 `/proc/self/statm` 并乘以 `libc::sysconf(libc::_SC_PAGESIZE)`。严禁在低频心跳路径读取需要遍历 VMA 页表的 `/proc/self/smaps*`。
4. **`mimalloc` 与无头/Mock GPU 降级策略**：
   - 当前工作区 `Cargo.toml:91` 仅预声明了 `mimalloc = "0.1"`，**没有任何 crate 实际依赖它**。`mimalloc` 的 `mi_process_info` 底层只是封装 OS 进程内存 API（并非堆内部分配计数），而堆内部统计（`mi_stats_get_json` / `mi_stats_print_out`）仅当宿主二进制显式将 `MiMalloc` 设为 `#[global_allocator]` 时才有效。
   - 框架层**严禁**声明 `#[global_allocator]` 或强绑 `libmimalloc-sys`，应通过可选的只读回调接口（`AllocatorStatsProvider`）由宿主按需注入；未注入时显式报告 `Unavailable`。
   - 无头/Mock GPU 与软光栅环境采用四态显式降级模型（硬件+扩展 / 硬件无扩展 / 软光栅模拟堆 / 无 GPU `Unavailable`），杜绝“不可用”与“真实 0 字节”混淆。

---

## 2. Vulkan 显存预算：`VK_EXT_memory_budget` 与 `ash` 0.38 深度调研

### 2.1 一手官方规范契约

依据 Khronos 官方 Vulkan 手册：

- **扩展依赖与核心晋升**：`VK_EXT_memory_budget`（扩展号 238，Revision 1，Ratified）是**设备扩展**，其唯一前置依赖为 `VK_KHR_get_physical_device_properties2` 或 **Vulkan 1.1+**（[Khronos `VK_EXT_memory_budget(3)`](https://registry.khronos.org/vulkan/specs/latest/man/html/VK_EXT_memory_budget.html)）。
- **查询入口与无阻塞特性**：通过 Vulkan 1.1 核心函数 `vkGetPhysicalDeviceMemoryProperties2(VkPhysicalDevice, VkPhysicalDeviceMemoryProperties2*)` 查询，并在 `pNext` 链中挂载 `VkPhysicalDeviceMemoryBudgetPropertiesEXT`（`sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MEMORY_BUDGET_PROPERTIES_EXT = 1000237000`）（[Khronos `vkGetPhysicalDeviceMemoryProperties2(3)`](https://registry.khronos.org/vulkan/specs/latest/man/html/vkGetPhysicalDeviceMemoryProperties2.html)、[Khronos `VkPhysicalDeviceMemoryProperties2(3)`](https://registry.khronos.org/vulkan/specs/latest/man/html/VkPhysicalDeviceMemoryProperties2.html)、[Khronos `VkStructureType(3)`](https://registry.khronos.org/vulkan/specs/latest/man/html/VkStructureType.html)）。该函数仅作用于 `VkPhysicalDevice`，不提交命令缓冲也不需要队列同步，规范明确推荐应用按帧或每数秒周期性轮询以监控是否超预算。
- **结构体与字段语义**（[Khronos `VkPhysicalDeviceMemoryBudgetPropertiesEXT(3)`](https://registry.khronos.org/vulkan/specs/latest/man/html/VkPhysicalDeviceMemoryBudgetPropertiesEXT.html)）：
  - `heapBudget[VK_MAX_MEMORY_HEAPS]`：当前进程在不触发分配失败或严重性能退化的前提下，每个内存堆建议使用的总字节上限；该值随系统中其他进程负载动态变化。
  - `heapUsage[VK_MAX_MEMORY_HEAPS]`：当前进程在每个内存堆上的估算总占用字节数。
  - **规范不变量**：
    1. 对 `i >= memoryHeapCount`，`heapBudget[i]` 与 `heapUsage[i]` 必须为 `0`；
    2. 对 `i < memoryHeapCount`，`heapBudget[i]` 必须为非零，且规范要求 `heapBudget[i] <= VkMemoryHeap::size`；
    3. **`heapUsage[i]` 允许大于 `heapBudget[i]`**（例如其他进程突然抢占显存导致本进程预算骤降），因此剩余可用显存必须使用饱和减法 `budget.saturating_sub(usage)` 计算。
- **UMA 与多堆语义**（[Khronos `VkPhysicalDeviceMemoryProperties(3)`](https://registry.khronos.org/vulkan/specs/latest/man/html/VkPhysicalDeviceMemoryProperties.html)）：
  - 规范要求至少存在一个带 `VK_MEMORY_HEAP_DEVICE_LOCAL_BIT` 的堆。独显常见 2~3 个堆（大块纯 `DEVICE_LOCAL` 显存堆 + 系统 RAM 堆 + 可选的约 256 MiB CPU 可映射 `DEVICE_LOCAL` BAR 窗口堆）；核显/UMA 架构通常仅有 1 个与系统 RAM 共享的 `DEVICE_LOCAL` 堆。

### 2.2 `ash` 0.38 与 `unbound-gpu` 现有实现审计

- **依赖版本**：工作区 `Cargo.toml:75` 与 `Cargo.lock` 锁定 `ash = "0.38.0+1.3.281"`（启用 `["loaded", "debug"]`），原生包含 `vk::PhysicalDeviceMemoryProperties2`、`vk::PhysicalDeviceMemoryBudgetPropertiesEXT` 以及 `ash::Instance::get_physical_device_memory_properties2`（[`ash` 0.38.0 docs.rs](https://docs.rs/ash/latest/ash/vk/struct.PhysicalDeviceFeatures.html)）。
- **现有初始化路径**（`crates/unbound-gpu/src/device.rs`）：
  1. **API 版本兜底**：`device.rs:1284` 请求最高 Vulkan 1.3 实例，`device.rs:1444` 拒绝 `< 1.2.0` 的物理设备，因此 Vulkan 1.1 核心的 `get_physical_device_memory_properties2` 在所有通过筛选的设备上均保证存在，**不需要**在实例扩展列表中额外请求 `VK_KHR_get_physical_device_properties2`。
  2. **可选扩展协商**：`device.rs:1011` 将 `"VK_EXT_memory_budget"` 列入 `is_optional_device_extension`，`device.rs:1258` 在 `Gpu::new_inner` 默认追加请求，经 `resolve_device_extensions`（`device.rs:1536–1545`）按驱动实际暴露的设备扩展过滤后启用，并将结果缓存至 `Gpu::supports_memory_budget_ext`（`device.rs:840, 1982–1984, 2079`）。
  3. **无阻塞查询与聚合**：`Gpu::query_vram_telemetry`（`device.rs:2090–2120`）在 `self.supports_memory_budget_ext == true` 时通过 `vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget_props)` 调用 `self.instance.get_physical_device_memory_properties2(self.physical, &mut mem_props2)`，再调用 `build_gpu_vram_telemetry`（`device.rs:182–223`）仅累加含 `vk::MemoryHeapFlags::DEVICE_LOCAL` 标志的堆。
  4. **心跳节流**：`crates/unbound-app/src/telemetry.rs:19, 172–293` 已提供 `ResourceTelemetrySampler`，默认 `DEFAULT_TELEMETRY_SAMPLE_INTERVAL = 1500 ms`，避免逐帧调用内核/驱动查询。

### 2.3 驱动兼容性矩阵与实测风险

| 平台 / 驱动栈 | `VK_EXT_memory_budget` 支持情况 | 行为特征与注意事项 | 一手来源 |
| :--- | :--- | :--- | :--- |
| **Windows — NVIDIA / AMD 独显** | 广泛支持（WDDM 2.x 映射 DXGI 预算） | 存在 ReBAR 或 256 MiB 可映射 BAR 窗口堆时，可能出现多个 `DEVICE_LOCAL` 堆（`crates/unbound-gpu/src/device.rs:38–43`） | [Khronos `VK_EXT_memory_budget(3)`](https://registry.khronos.org/vulkan/specs/latest/man/html/VK_EXT_memory_budget.html) |
| **Windows — Intel iGPU / Arc** | 支持，但**存在驱动违约 Bug** | 部分 Intel Windows 驱动（如 Arc B390 / UHD 770 驱动 `32.0.101.7088`、`101.8992`）上报 `heapBudget > heap.size`，导致未钳位的下游计算下溢 | [ggml-org/llama.cpp#29277](https://github.com/ggml-org/llama.cpp/issues/29277) |
| **Linux — Mesa RADV / ANV / NVK** | 全面支持（`anv`, `hasvk`, `nvk`, `radv`, `tu`, `v3dv`） | 内核 DRM/TTM 按进程显存配额实时上报；早期 Mesa 21.3 曾修复 ANV 未识别 device-local 堆的问题 | [Mesa features list](https://android.googlesource.com/platform/external/mesa3d/+/0dcdeff049415cbd4f073bdba99bcf4cd61baa03%5E1..0dcdeff049415cbd4f073bdba99bcf4cd61baa03/), [Mesa 21.3.0 Release Notes](https://docs.mesa3d.org/relnotes/21.3.0.html) |
| **WSL2 — Mesa Dozen (`dzn` over D3D12)** | 支持（如 Mesa 26.2.2 实测正常） | 经 D3D12 转译查询宿主机 WDDM 显存预算，实测数值正常 | [ggml-org/llama.cpp#29277](https://github.com/ggml-org/llama.cpp/issues/29277) |
| **Linux / CI — Mesa Lavapipe (`lvp`)** | 自 **Mesa 23.2** 起支持 | 属于 `VK_PHYSICAL_DEVICE_TYPE_CPU` 软光栅，其 `DEVICE_LOCAL` 堆实际由系统 RAM 支撑，不可与真实独立显存混为一谈 | [Mesa 23.2.1 Release Notes](https://docs.mesa3d.org/relnotes/23.2.1.html), `crates/unbound-gpu/src/device.rs:2030` |
| **CI — SwiftShader / 旧驱动 / 虚拟 GPU** | 视版本而定（部分不支持或仅模拟） | 必须保持为可选扩展；不支持时安全降级并显式标记 `unavailable` | [Chromium Issue #357081808](https://issues.chromium.org/357081808), `crates/unbound-gpu/src/device.rs:1011` |

**针对 `unbound-gpu` 的三项加固建议**：
1. 在 `build_gpu_vram_telemetry`（`device.rs:211`）中对单堆预算执行 `budgets[index].min(heap.size)` 防呆钳位，消除 Intel Windows 驱动违约导致的预算大于总容量异常。
2. 保留 `supports_memory_budget_ext` 的同时，在上层遥测契约中将驱动实时 `budget_bytes`/`usage_bytes` 改为 `Option<u64>`（或显式状态枚举），不再将“无扩展时的回退估算值”直接覆写进同一语义字段。
3. 暴露 `device_type` / `is_software_rasterizer` 标签，避免 Lavapipe/SwiftShader 在 CI 中把系统 RAM 预算伪装成硬件 VRAM。

---

## 3. 跨平台进程内存（RAM）零重依赖探测接口调研

### 3.1 仓库依赖与现有实现审计

- **零新依赖基础**：工作区 `Cargo.toml:97–122` 已引入 `windows = "0.62.2"` 且**已启用** `Win32_System_ProcessStatus`（第 109 行）和 `Win32_System_SystemInformation`（第 111 行）；`crates/unbound-platform/Cargo.toml:21, 33` 在 Windows 依赖 `windows.workspace = true`，在 Linux 依赖 `libc = "0.2"`。因此**完全无需引入 `sysinfo`、`procfs` 等外部重依赖**。
- **现有探针局限**（`crates/unbound-platform/src/telemetry.rs:107–164`）：
  - Windows 侧使用 `PROCESS_MEMORY_COUNTERS` 仅读取 `WorkingSetSize`（缺少 `PrivateUsage` 与 `PeakWorkingSetSize`）；
  - Linux 侧使用 `std::fs::read_to_string("/proc/self/status")` 仅解析 `VmRSS`（每次采样分配堆字符串，且丢弃了 `VmSize`、`VmHWM`、`RssAnon`、`RssFile`）；
  - 采集失败或非 Windows/Linux 平台统一返回 `0`，无法区分“不支持/失败（`unavailable`）”与真实数值。

### 3.2 Windows：`K32GetProcessMemoryInfo` / `GetProcessMemoryInfo` 与 `PROCESS_MEMORY_COUNTERS_EX`

- **API 版本与 DLL 绑定**（[Microsoft Learn `GetProcessMemoryInfo`](https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo)）：
  - 自 Windows 7 / Server 2008 R2 起，`PSAPI_VERSION >= 2` 时函数实际导出于 `Kernel32.dll` 的 `K32GetProcessMemoryInfo`；`Psapi.dll` 中的 `GetProcessMemoryInfo` 仅为转发至 `K32GetProcessMemoryInfo` 的包装器。
  - 在 `windows` 0.62.2 crate 中，两者均位于 `windows::Win32::System::ProcessStatus`：
    - [`GetProcessMemoryInfo`](https://microsoft.github.io/windows-docs-rs/doc/windows/Win32/System/ProcessStatus/fn.GetProcessMemoryInfo.html) 返回 `windows_core::Result<()>`；
    - [`K32GetProcessMemoryInfo`](https://microsoft.github.io/windows-docs-rs/doc/windows/Win32/System/ProcessStatus/fn.K32GetProcessMemoryInfo.html) 返回 `BOOL` 且直连 `Kernel32.dll`（免额外加载 `Psapi.dll`）。
  - 对当前进程可传入伪句柄 `HANDLE(-1isize as *mut c_void)`（与 `GetCurrentProcess()` 等价，天然具备 `PROCESS_QUERY_LIMITED_INFORMATION` 权限且无需 `CloseHandle`，与 `crates/unbound-platform/src/telemetry.rs:128` 现有做法一致）。
- **结构体演进与关键指标对照**：

| 结构体 | 最低系统要求 | 关键新增字段 | 语义说明 | 一手来源 |
| :--- | :--- | :--- | :--- | :--- |
| `PROCESS_MEMORY_COUNTERS` | Windows XP | `WorkingSetSize`, `PeakWorkingSetSize`, `PagefileUsage` | `WorkingSetSize` 含共享 DLL/映射页；文档建议用 `EX::PrivateUsage` 替代 `PagefileUsage` | [Microsoft Learn `GetProcessMemoryInfo`](https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo) |
| **`PROCESS_MEMORY_COUNTERS_EX`**（推荐基线） | Windows Vista+ | `PrivateUsage` | `PrivateUsage` 为进程 **Commit Charge**（私有已提交内存字节数），加上 `WorkingSetSize` 与 `PeakWorkingSetSize` 即可完整覆盖 Win10/Win11 | [Microsoft Learn `PROCESS_MEMORY_COUNTERS_EX`](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex), [`windows` crate docs](https://microsoft.github.io/windows-docs-rs/doc/windows/Win32/System/ProcessStatus/struct.PROCESS_MEMORY_COUNTERS_EX.html) |
| **`PROCESS_MEMORY_COUNTERS_EX2`**（可选探测） | Win10 22H2 / Win11 22H2（2023-09 累积更新+） | `PrivateWorkingSetSize`, `SharedCommitUsage` | `PrivateWorkingSetSize` 与 Windows 任务管理器默认“内存（专用工作集）”口径完全一致 | [Microsoft Learn `PROCESS_MEMORY_COUNTERS_EX2`](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex2) |

- **Rust 调用要点**：`windows` 0.62 中 `GetProcessMemoryInfo` / `K32GetProcessMemoryInfo` 的第二参数类型为 `*mut PROCESS_MEMORY_COUNTERS`；传入 `PROCESS_MEMORY_COUNTERS_EX`（或 `EX2`）时须将 `cb` 设为 `size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32`（或 `EX2` 大小）并将结构体指针强转为 `*mut PROCESS_MEMORY_COUNTERS`（规范明确允许此多态扩展约定）。若需获取 `PrivateWorkingSetSize`，可先尝试 `EX2`，返回错误时无缝回退 `EX`（此时 `private_working_set_bytes` 显式标为 `None` / `unavailable`）。
- **开销**：底层映射为单次 `NtQueryInformationProcess(ProcessVmCounters)` 系统调用，仅读取内核 `EPROCESS` 维护的统计计数器，不扫描页表，典型延迟 **1–5 µs**。

### 3.3 Linux / WSL2：`/proc/self/statm` 与 `/proc/self/status`

依据 [Linux Kernel Documentation — The `/proc` Filesystem](https://docs.kernel.org/filesystems/proc.html)：

| 数据源 | 字段与语义 | 换算方式 | 典型单次开销 | 适用场景与局限 |
| :--- | :--- | :--- | :--- | :--- |
| **`/proc/self/status`**（推荐默认） | `VmSize`（虚拟内存总大小）、`VmRSS`（常驻集，Linux 4.5+ 明确等于 `RssAnon + RssFile + RssShmem`）、`VmHWM`（峰值常驻集）、`RssAnon`（私有匿名常驻页，最接近堆+栈物理占用）、`RssFile`（文件映射常驻页）、`RssShmem`（共享内存/tmpfs 常驻页） | 原文单位为 `kB`（实为 KiB = `1024 B`） | ~20–50 µs（约 1.2–1.6 KB 文本，可用 2–4 KiB 栈缓冲 `read` 消除 `String` 堆分配） | **维度最完整**，单次 `open+read+close` 同时拿到 RSS、峰值 RSS 与匿名/文件拆分 |
| **`/proc/self/statm`**（极速轻量备选） | 单行 7 个以页为单位的整数：`size`（= `VmSize`）、`resident`（= `VmRSS`）、`shared`（= `RssFile + RssShmem`）、`text`、`lib`、`data`、`dt` | 乘以运行期 `libc::sysconf(libc::_SC_PAGESIZE)`（**禁止硬编码 4096**，兼容 ARM64 16K/64K 页） | ~5–15 µs（单行 < 64 字节，零堆分配） | 缺少 `VmHWM`（峰值）且无法区分 `RssFile` 与 `RssShmem`；适合极高频或仅需 `VmRSS`/`VmSize` 场景 |
| `/proc/self/smaps_rollup`（**禁止用于心跳**） | 精确 PSS（Proportional Set Size）与 `Private_Dirty` | `kB`（KiB） | **毫秒级**（需持 `mmap_lock` 遍历全部 VMA 与页表） | 仅适合离线深度泄漏诊断，严禁在 UI 心跳采样中调用 |

- **精度与延迟注意**：Linux 内核为降低多线程页错误时的锁竞争启用了每线程 RSS 计数器缓存（`SPLIT_RSS_COUNTING`，每 64 次页表变更才聚合回 `mm_struct`），因此 `/proc/self/status` 与 `/proc/self/statm` 的 RSS 读数在多线程高频分配瞬间可能存在最高约 `64 × 线程数 × PAGE_SIZE` 的瞬时滞后，对 1.5 s 节流的宏观水位监控无实质影响。

### 3.4 跨平台口径对照表

| 统一语义指标 | Windows 一手字段 | Linux / WSL2 一手字段 | 语义一致性说明 |
| :--- | :--- | :--- | :--- |
| **进程常驻集（RSS / Working Set）** | `WorkingSetSize` | `VmRSS`（`/proc/self/status`）或 `resident * page_size`（`statm`） | 均包含进程当前驻留物理内存的私有页 + 共享页（DLL / `.so` / 文件映射） |
| **进程峰值常驻集（Peak RSS）** | `PeakWorkingSetSize` | `VmHWM`（`/proc/self/status`） | 语义高度一致，均由内核单调维护 |
| **进程私有占用（Private）** | `PrivateUsage`（Commit Charge）；Win10/11 22H2+ 可选 `PrivateWorkingSetSize` | `RssAnon`（私有匿名常驻页） | **存在本质口径差异**：`PrivateUsage` 为已提交虚拟内存（含换出页），`RssAnon` 与 `PrivateWorkingSetSize` 为常驻物理内存；UI/文档须明确标注字段语义而非强行等同 |
| **进程虚拟地址空间（Virtual Size）** | （需额外 API，常规监控不必需） | `VmSize`（`/proc/self/status`） | Linux 下零额外成本可得；Windows 下可标记 `unavailable` |

---

## 4. `mimalloc` 安全探测与无头/Mock GPU 降级策略

### 4.1 `mimalloc`（工作区 `0.1`）现状与不劫持宿主 `#[global_allocator]` 方案

1. **仓库现状确认**：
   - `Cargo.toml:91` 仅在 `[workspace.dependencies]` 声明了 `mimalloc = "0.1"`，全仓各 member crate 的 `Cargo.toml` 中**均未实际依赖**，`Cargo.lock` 亦未引入 `mimalloc` 或 `libmimalloc-sys`。
   - `crates/unbound-host/src/lib.rs:702–717` 与 `crates/unbound-abi/src/plugin.rs:41–42` 明确规定：宿主二进制掌握进程唯一的 `#[global_allocator]`，框架库（`unbound-ui` / `unbound-app` / `unbound-platform`）绝不能在库内声明 `#[global_allocator]`，否则下游应用自定义分配器时会触发链接冲突。
2. **一手 API 实情与两大陷阱**：
   - `mimalloc` 0.1 crate（`purpleprotocol/mimalloc_rust`）仅导出实现 `GlobalAlloc` 的 `MiMalloc`，**未封装统计 API**；底层 C 统计符号位于 `libmimalloc-sys`（需启用 `extended` feature，见 [purpleprotocol/mimalloc_rust#42](https://github.com/purpleprotocol/mimalloc_rust/issues/42)、[`libmimalloc-sys` docs.rs](https://docs.rs/libmimalloc-sys)）。
   - **陷阱 A（`mi_process_info` 并非堆统计）**：`mi_process_info(elapsed, user, sys, current_rss, peak_rss, current_commit, peak_commit, page_faults)`（[microsoft/mimalloc#335](https://github.com/microsoft/mimalloc/issues/335)）底层直接调用操作系统 API（Windows `GetProcessMemoryInfo` / Linux `/proc/self/statm` + `getrusage`），与第 3 节的零依赖 OS 探针完全重叠；为了调用它而把 C 版 `mimalloc` 编进框架库既无增量信息又增加编译与二进制体积负担。
   - **陷阱 B（未接管全局分配器时的“假零”误导）**：真正反映 mimalloc 内部堆状态（已请求字节、已提交页、保留段、跨线程延迟释放等）的接口是 `mi_stats_print_out` / `mi_stats_get_json`（[`libmimalloc-sys` docs.rs](https://docs.rs/libmimalloc-sys)）。如果宿主二进制并未将 `MiMalloc` 设为 `#[global_allocator]`，即使强行链接 `libmimalloc-sys` 并调用这些函数，读到的也只是未承载 Rust 堆的空统计（假零）。
3. **推荐架构（可选宿主注入 + 显式 `unavailable`）**：
   - 框架层保持**不依赖 `mimalloc` / `libmimalloc-sys`**、**不触碰 `#[global_allocator]`**；
   - 在遥测层定义轻量只读 Trait / 回调（例如 `pub trait AllocatorStatsProvider: Send + Sync { fn sample(&self) -> Option<AllocatorMemoryStats>; }`），仅由**实际安装了 `MiMalloc`（或其他支持统计的分配器）的宿主二进制**在初始化时可选注册；
   - 未注册或探测失败时，分配器统计字段显式输出 `Unavailable(AllocatorNotInstrumented)`，绝不回退为 `0`。

### 4.2 无头 / Mock GPU 与软光栅环境降级契约

结合 `crates/unbound-gpu/src/device.rs:598–607, 2030`（`TestGpuMode` / `is_software_rasterizer`）与 `crates/unbound-app/src/telemetry.rs:129–155`（`ResourceTelemetryInput::collect`），建议将所有内存与显存指标统一建模为**显式可用性类型**（如 `ProbeValue<T> = Available(T) | Unavailable(UnavailableReason)`），按四类运行环境执行确定性降级：

| 运行环境 | 进程 RAM 探针 | GPU `device_local_total` | GPU 驱动 `budget` / `usage` | 框架自追踪 `tracked_vram` | 降级状态标注 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **1. 硬件 GPU + `VK_EXT_memory_budget`** | `Available`（OS 实测） | `Available`（`DEVICE_LOCAL` 堆之和） | `Available`（`heapBudget.min(heap.size)` / `heapUsage`） | `Available`（`AssetHub` + `TileAtlasPool`） | `VramProbeSource::DriverMemoryBudget` |
| **2. 硬件 GPU 无 `VK_EXT_memory_budget`** | `Available`（OS 实测） | `Available`（静态堆上限） | **`Unavailable(ExtensionNotSupported)`** | `Available`（独立字段，不冒充驱动 `usage`） | `VramProbeSource::StaticHeapOnly` |
| **3. 软光栅 GPU（Lavapipe / SwiftShader）** | `Available`（OS 实测） | `Available`（标注为软光栅共享堆） | 若扩展存在则 `Available`，但必须携带 `is_software_rasterizer = true` | `Available` | `VramProbeSource::SoftwareRasterizer` |
| **4. 纯无头 / Mock GPU（`gpu: None`）** | `Available`（OS 实测） | **`Unavailable(NoGpuDevice)`** | **`Unavailable(NoGpuDevice)`** | `Available`（资产侧估算仍可观测） | `VramProbeSource::NoGpuDevice` |
| **5. 非 Windows/Linux 或 `/proc` 不可读** | **`Unavailable(PlatformUnsupported / IoError)`** | 取决于 GPU 状态 | 取决于 GPU 状态 | `Available` | `HostProbeStatus::Unavailable` |

- **测试友好性**：继续沿用 `ResourceTelemetrySampler::sample_throttled_at` / `sample_now_at`（`crates/unbound-app/src/telemetry.rs:270–292`）的依赖注入设计，使无头单测无需真实 GPU 或系统调用即可完整验证 `Available`、`Unavailable`、软光栅标记与超预算（`usage > budget`）告警路径。

---

## 5. 一手参考来源索引

1. **Khronos Vulkan 官方规范**：
   - `VK_EXT_memory_budget(3)`：<https://registry.khronos.org/vulkan/specs/latest/man/html/VK_EXT_memory_budget.html>
   - `VkPhysicalDeviceMemoryBudgetPropertiesEXT(3)`：<https://registry.khronos.org/vulkan/specs/latest/man/html/VkPhysicalDeviceMemoryBudgetPropertiesEXT.html>
   - `vkGetPhysicalDeviceMemoryProperties2(3)`：<https://registry.khronos.org/vulkan/specs/latest/man/html/vkGetPhysicalDeviceMemoryProperties2.html>
   - `VkPhysicalDeviceMemoryProperties2(3)`：<https://registry.khronos.org/vulkan/specs/latest/man/html/VkPhysicalDeviceMemoryProperties2.html>
   - `VkPhysicalDeviceMemoryProperties(3)`：<https://registry.khronos.org/vulkan/specs/latest/man/html/VkPhysicalDeviceMemoryProperties.html>
   - `VkStructureType(3)`：<https://registry.khronos.org/vulkan/specs/latest/man/html/VkStructureType.html>
2. **Vulkan 驱动兼容性与 `ash` 0.38**：
   - `ash` 0.38.0+1.3.281 文档：<https://docs.rs/ash/latest/ash/vk/struct.PhysicalDeviceFeatures.html>
   - Mesa 23.2.1 发布说明（Lavapipe `VK_EXT_memory_budget` 支持）：<https://docs.mesa3d.org/relnotes/23.2.1.html>
   - Mesa 21.3.0 发布说明（ANV `VK_EXT_memory_budget` 修复）：<https://docs.mesa3d.org/relnotes/21.3.0.html>
   - Mesa Vulkan 特性矩阵（`anv, hasvk, lvp, nvk, radv, tu, v3dv, vn`）：<https://android.googlesource.com/platform/external/mesa3d/+/0dcdeff049415cbd4f073bdba99bcf4cd61baa03%5E1..0dcdeff049415cbd4f073bdba99bcf4cd61baa03/>
   - Intel Windows iGPU `heapBudget > heap.size` 违约实测与 WSL2 Mesa Dozen (`dzn`) 对照：<https://github.com/ggml-org/llama.cpp/issues/29277>
3. **Windows Win32 PSAPI 与 `windows` crate 官方文档**：
   - `GetProcessMemoryInfo` / `K32GetProcessMemoryInfo`：<https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-getprocessmemoryinfo>
   - `PROCESS_MEMORY_COUNTERS_EX`：<https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex>
   - `PROCESS_MEMORY_COUNTERS_EX2`：<https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex2>
   - `windows` crate `GetProcessMemoryInfo`：<https://microsoft.github.io/windows-docs-rs/doc/windows/Win32/System/ProcessStatus/fn.GetProcessMemoryInfo.html>
   - `windows` crate `K32GetProcessMemoryInfo`：<https://microsoft.github.io/windows-docs-rs/doc/windows/Win32/System/ProcessStatus/fn.K32GetProcessMemoryInfo.html>
   - `windows` crate `PROCESS_MEMORY_COUNTERS_EX`：<https://microsoft.github.io/windows-docs-rs/doc/windows/Win32/System/ProcessStatus/struct.PROCESS_MEMORY_COUNTERS_EX.html>
4. **Linux 内核官方文档**：
   - The `/proc` Filesystem（`/proc/[pid]/status` 与 `/proc/[pid]/statm`）：<https://docs.kernel.org/filesystems/proc.html>
5. **`mimalloc` 与 `libmimalloc-sys` 一手文档与 Issue**：
   - `libmimalloc-sys` docs.rs（`mi_process_info`、`mi_stats_print_out`、`mi_stats_get_json`）：<https://docs.rs/libmimalloc-sys>
   - `purpleprotocol/mimalloc_rust#42`（`mimalloc` 0.1 未直接封装 `mi_process_info`，需 `libmimalloc-sys` `extended` feature）：<https://github.com/purpleprotocol/mimalloc_rust/issues/42>
   - `microsoft/mimalloc#335`（`mi_process_info` 上报 OS 级 RSS/commit 与堆内统计差异）：<https://github.com/microsoft/mimalloc/issues/335>
6. **`unbound-ui` 仓库源码引用**：
   - `Cargo.toml:75, 91, 97–122`（`ash`、`mimalloc`、`windows` 0.62.2 工作区依赖与特性）
   - `crates/unbound-gpu/src/device.rs:38–43, 148–223, 598–607, 840, 1011, 1258, 1284, 1444, 1536–1545, 1982–1984, 2030, 2079, 2090–2120`
   - `crates/unbound-platform/Cargo.toml:20–34` 与 `crates/unbound-platform/src/telemetry.rs:1–165`
   - `crates/unbound-app/src/telemetry.rs:1–294`
   - `crates/unbound-host/src/lib.rs:702–717` 与 `crates/unbound-abi/src/plugin.rs:41–42`
