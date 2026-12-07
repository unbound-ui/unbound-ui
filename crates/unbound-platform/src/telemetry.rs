//! 宿主机硬件与进程内存轻量遥测探针。
//!
//! 零重依赖采集当前宿主机的物理内存总量、可用物理内存、当前进程常驻集（RSS）
//! 与逻辑 CPU 核心数，并提供精细化跨平台进程内存（RAM）账本探针：
//!
//! * **Windows**：复用 `windows` crate 的 `GlobalMemoryStatusEx` 与 `GetProcessMemoryInfo`
//!   （含 `PROCESS_MEMORY_COUNTERS_EX` 的 `WorkingSetSize` / `PeakWorkingSetSize` / `PrivateUsage`）；
//! * **Linux**：直接解析 `/proc/meminfo` 与 `/proc/self/status`（`VmRSS` / `VmHWM` / `VmSize` / `RssAnon` / `RssFile`，严禁读取 `smaps`）；
//! * **其余平台**：基础接口安全回退为 `0`，精细化探针显式返回 `Err("unsupported_platform")`，绝不 panic。

/// 宿主机物理内存、当前进程常驻集（RSS）与逻辑 CPU 核心数遥测快照。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct HostMemoryTelemetry {
    /// 宿主机总物理内存（字节）；采集失败或不支持的平台返回 `0`。
    pub total_physical_bytes: u64,
    /// 宿主机当前可用物理内存（字节）；采集失败或不支持的平台返回 `0`。
    pub available_physical_bytes: u64,
    /// 当前进程常驻集大小（Resident Set Size / Working Set，字节）；采集失败或不支持的平台返回 `0`。
    pub process_rss_bytes: u64,
    /// 宿主机可用逻辑 CPU 核心数；探测失败时安全回退为 `0`。
    pub logical_cpu_cores: u32,
}

/// 跨平台进程内存详细采样快照（字节）。
///
/// 由 [`query_process_ram_detailed`] 返回，显式区分平台不可用字段（`None`）与真实零值。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessRamSample {
    /// 进程常驻集 / 工作集字节数（Windows `WorkingSetSize`，Linux `VmRSS`）。
    pub working_set_bytes: u64,
    /// 进程峰值常驻集 / 峰值工作集字节数（Windows `PeakWorkingSetSize`，Linux `VmHWM`）。
    pub peak_working_set_bytes: u64,
    /// 进程私有内存字节数（Windows `PrivateUsage` Commit Charge，Linux `RssAnon`）。
    pub private_bytes: Option<u64>,
    /// 进程虚拟地址空间字节数（Linux `VmSize`，Windows 为 `None`）。
    pub virtual_bytes: Option<u64>,
    /// 进程文件映射常驻集字节数（Linux `RssFile`，Windows 为 `None`）。
    pub rss_file_bytes: Option<u64>,
}

impl HostMemoryTelemetry {
    /// 同步采集一次宿主机硬件与进程内存遥测快照。
    #[must_use]
    pub fn sample() -> Self {
        query_host_memory_telemetry()
    }
}

/// 同步采集宿主机物理内存、当前进程常驻集（RSS）与逻辑 CPU 核心数。
///
/// 任何平台读取失败或权限受限时均安全回退为 `0`，绝不 panic。
#[must_use]
pub fn query_host_memory_telemetry() -> HostMemoryTelemetry {
    let logical_cpu_cores = std::thread::available_parallelism()
        .ok()
        .and_then(|count| u32::try_from(count.get()).ok())
        .unwrap_or(0);
    let (total_physical_bytes, available_physical_bytes, process_rss_bytes) =
        query_platform_memory_bytes();

    HostMemoryTelemetry {
        total_physical_bytes,
        available_physical_bytes,
        process_rss_bytes,
        logical_cpu_cores,
    }
}

/// 同步采集当前进程的跨平台精细化 RAM 指标。
///
/// * **Windows**：使用 `GetProcessMemoryInfo` + `PROCESS_MEMORY_COUNTERS_EX` 采集
///   `working_set_bytes`、`peak_working_set_bytes`、`private_bytes`；
/// * **Linux**：读取 `/proc/self/status`（严禁读取 `smaps`）解析 `VmRSS`、`VmHWM`、`VmSize`、`RssAnon`、`RssFile`；
/// * **其他平台**：返回 `Err("unsupported_platform")`。
pub fn query_process_ram_detailed() -> Result<ProcessRamSample, &'static str> {
    query_platform_process_ram_detailed()
}

/// 解析 Linux `/proc/meminfo` 文本内容，返回 `(total_physical_bytes, available_physical_bytes)`。
///
/// 优先读取 `MemAvailable`；若旧版内核未提供 `MemAvailable`，则回退使用 `MemFree`。
/// 遇到格式异常、缺失字段或空输入时安全返回 `0`，绝不 panic。
#[must_use]
pub fn parse_proc_meminfo(contents: &str) -> (u64, u64) {
    let mut total_bytes: Option<u64> = None;
    let mut available_bytes: Option<u64> = None;
    let mut free_bytes: Option<u64> = None;

    for line in contents.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_bytes = parse_proc_memory_value(rest);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available_bytes = parse_proc_memory_value(rest);
        } else if let Some(rest) = line.strip_prefix("MemFree:") {
            free_bytes = parse_proc_memory_value(rest);
        }
        if total_bytes.is_some() && available_bytes.is_some() {
            break;
        }
    }

    (
        total_bytes.unwrap_or(0),
        available_bytes.or(free_bytes).unwrap_or(0),
    )
}

/// 解析 Linux `/proc/self/status` 文本内容中的 `VmRSS` 字段并返回字节数。
///
/// 缺失或格式非法时安全返回 `0`，绝不 panic。
#[must_use]
pub fn parse_proc_status_vm_rss(contents: &str) -> u64 {
    for line in contents.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return parse_proc_memory_value(rest).unwrap_or(0);
        }
    }
    0
}

/// 解析 Linux `/proc/self/status` 文本内容，一次提取 `VmRSS`、`VmHWM`、`VmSize`、`RssAnon`、`RssFile`。
///
/// 若 `VmRSS` 缺失或文本非法则返回 `None`，绝不将不可用伪造为 `0`。
#[must_use]
pub fn parse_proc_status_detailed(contents: &str) -> Option<ProcessRamSample> {
    let mut vm_rss: Option<u64> = None;
    let mut vm_hwm: Option<u64> = None;
    let mut vm_size: Option<u64> = None;
    let mut rss_anon: Option<u64> = None;
    let mut rss_file: Option<u64> = None;

    for line in contents.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            vm_rss = parse_proc_memory_value(rest);
        } else if let Some(rest) = line.strip_prefix("VmHWM:") {
            vm_hwm = parse_proc_memory_value(rest);
        } else if let Some(rest) = line.strip_prefix("VmSize:") {
            vm_size = parse_proc_memory_value(rest);
        } else if let Some(rest) = line.strip_prefix("RssAnon:") {
            rss_anon = parse_proc_memory_value(rest);
        } else if let Some(rest) = line.strip_prefix("RssFile:") {
            rss_file = parse_proc_memory_value(rest);
        }
    }

    let working_set_bytes = vm_rss?;
    let peak_working_set_bytes = vm_hwm.unwrap_or(working_set_bytes);
    Some(ProcessRamSample {
        working_set_bytes,
        peak_working_set_bytes,
        private_bytes: rss_anon,
        virtual_bytes: vm_size,
        rss_file_bytes: rss_file,
    })
}

/// 解析 `/proc` 内存行冒号后的数值与可选单位（默认按 KiB 换算为字节）。
fn parse_proc_memory_value(raw: &str) -> Option<u64> {
    let mut parts = raw.split_whitespace();
    let value: u64 = parts.next()?.parse().ok()?;
    let multiplier = match parts.next() {
        Some("B" | "b") => 1u64,
        Some("mB" | "MB" | "MiB") => 1024u64 * 1024u64,
        Some("gB" | "GB" | "GiB") => 1024u64 * 1024u64 * 1024u64,
        // Linux `/proc/meminfo` 与 `/proc/self/status` 默认使用 `kB`（KiB = 1024 字节）。
        _ => 1024u64,
    };
    Some(value.saturating_mul(multiplier))
}

#[cfg(windows)]
fn query_platform_memory_bytes() -> (u64, u64, u64) {
    use ::windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut total_physical_bytes = 0u64;
    let mut available_physical_bytes = 0u64;

    let mut mem_status = MEMORYSTATUSEX {
        dwLength: core::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `mem_status` 为栈上有效可写结构体且已正确填充 `dwLength`。
    if unsafe { GlobalMemoryStatusEx(&mut mem_status) }.is_ok() {
        total_physical_bytes = mem_status.ullTotalPhys;
        available_physical_bytes = mem_status.ullAvailPhys;
    }

    let process_rss_bytes = query_platform_process_ram_detailed()
        .map(|sample| sample.working_set_bytes)
        .unwrap_or(0);

    (
        total_physical_bytes,
        available_physical_bytes,
        process_rss_bytes,
    )
}

#[cfg(windows)]
fn query_platform_process_ram_detailed() -> Result<ProcessRamSample, &'static str> {
    use ::windows::Win32::Foundation::HANDLE;
    use ::windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };

    // Win32 当前进程伪句柄固定为 `(HANDLE)-1`，与 `GetCurrentProcess()` 等价且无需关闭。
    let current_process = HANDLE((-1isize) as *mut core::ffi::c_void);
    let counters_size = core::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: counters_size,
        ..Default::default()
    };
    let counters_ptr = core::ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>();
    // SAFETY: `current_process` 为当前进程伪句柄，`counters` 为栈上有效可写结构体，
    // `cb` 精确等于 `size_of::<PROCESS_MEMORY_COUNTERS_EX>()`，Win32 规范允许将扩展结构体指针转为基类型指针传入。
    if unsafe { GetProcessMemoryInfo(current_process, counters_ptr, counters_size) }.is_ok() {
        Ok(ProcessRamSample {
            working_set_bytes: counters.WorkingSetSize as u64,
            peak_working_set_bytes: counters.PeakWorkingSetSize as u64,
            private_bytes: Some(counters.PrivateUsage as u64),
            virtual_bytes: None,
            rss_file_bytes: None,
        })
    } else {
        Err("win32_get_process_memory_info_failed")
    }
}

#[cfg(target_os = "linux")]
fn query_platform_memory_bytes() -> (u64, u64, u64) {
    let (total_physical_bytes, available_physical_bytes) = std::fs::read_to_string("/proc/meminfo")
        .map(|content| parse_proc_meminfo(&content))
        .unwrap_or((0, 0));
    let process_rss_bytes = query_platform_process_ram_detailed()
        .map(|sample| sample.working_set_bytes)
        .unwrap_or(0);
    (
        total_physical_bytes,
        available_physical_bytes,
        process_rss_bytes,
    )
}

#[cfg(target_os = "linux")]
fn query_platform_process_ram_detailed() -> Result<ProcessRamSample, &'static str> {
    use std::io::{ErrorKind, Read};

    let mut file =
        std::fs::File::open("/proc/self/status").map_err(|_| "proc_self_status_open_failed")?;
    let mut buf = [0u8; 4096];
    let mut filled = 0usize;
    let mut reached_eof = false;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]) {
            Ok(0) => {
                reached_eof = true;
                break;
            }
            Ok(n) => {
                filled += n;
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return Err("proc_self_status_read_failed"),
        }
    }
    if reached_eof {
        let text =
            core::str::from_utf8(&buf[..filled]).map_err(|_| "proc_self_status_invalid_utf8")?;
        return parse_proc_status_detailed(text).ok_or("proc_self_status_parse_failed");
    }
    let text =
        std::fs::read_to_string("/proc/self/status").map_err(|_| "proc_self_status_read_failed")?;
    parse_proc_status_detailed(&text).ok_or("proc_self_status_parse_failed")
}

#[cfg(not(any(windows, target_os = "linux")))]
fn query_platform_memory_bytes() -> (u64, u64, u64) {
    (0, 0, 0)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn query_platform_process_ram_detailed() -> Result<ProcessRamSample, &'static str> {
    Err("unsupported_platform")
}

#[cfg(test)]
mod tests {
    use super::parse_proc_status_detailed;

    #[test]
    fn parse_proc_status_detailed_extracts_all_fields() {
        let sample = "\
Name:\tunbound-app
VmSize:\t  524288 kB
VmHWM:\t   65536 kB
VmRSS:\t   49152 kB
RssAnon:\t   32768 kB
RssFile:\t   16384 kB
";
        let parsed = parse_proc_status_detailed(sample).expect("parsed sample");
        assert_eq!(parsed.working_set_bytes, 49_152 * 1024);
        assert_eq!(parsed.peak_working_set_bytes, 65_536 * 1024);
        assert_eq!(parsed.private_bytes, Some(32_768 * 1024));
        assert_eq!(parsed.virtual_bytes, Some(524_288 * 1024));
        assert_eq!(parsed.rss_file_bytes, Some(16_384 * 1024));
    }

    #[test]
    fn parse_proc_status_detailed_returns_none_when_vm_rss_missing() {
        let sample = "Name:\tunbound-app\nVmSize:\t1024 kB\n";
        assert!(parse_proc_status_detailed(sample).is_none());
    }
}
