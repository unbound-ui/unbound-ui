//! 无锁原子 GPU 阶段面包屑与 `DeviceLost` 诊断上下文。
//!
//! 在 Swapchain 重建、Atlas 上传与 CommandBuffer 提交等高危 Vulkan 调用前后以纯原子操作
//! 记录当前执行阶段与视口/缩放/DevTools 窗口状态，确保读写路径**零堆分配、零锁竞争**；
//! 当发生 `VK_ERROR_DEVICE_LOST` 或宿主崩溃黑匣子采样时，可直接无锁读取最新现场上下文。

use core::fmt;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};

/// GPU 执行阶段面包屑（`#[repr(u8)]` 固定编码，可直接嵌入无锁黑匣子结构）。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum GpuPhaseBreadcrumb {
    /// 空闲或尚未进入任何受追踪的 GPU 阶段。
    #[default]
    Idle = 0,
    /// 正在执行交换链重建（`Swapchain::recreate` 开始前）。
    SwapchainRecreateBegin = 1,
    /// 交换链重建已完成（`Swapchain::recreate` 成功返回）。
    SwapchainRecreateEnd = 2,
    /// 正在执行图集上传（`AtlasSet` 同步/异步/启动批次上传开始）。
    AtlasUploadBegin = 3,
    /// 图集上传已完成（`AtlasSet` 上传或录制成功结束）。
    AtlasUploadEnd = 4,
    /// 正在向图形队列提交命令缓冲区（`vkQueueSubmit` / `vkQueueSubmit2` 调用前）。
    CommandBufferSubmitBegin = 5,
    /// 命令缓冲区提交已完成（队列提交及必要等待成功返回）。
    CommandBufferSubmitEnd = 6,
    /// 正在获取下一张交换链图像（`vkAcquireNextImageKHR` 调用前）。
    SwapchainAcquireBegin = 7,
    /// 交换链图像获取已完成。
    SwapchainAcquireEnd = 8,
    /// 正在呈现交换链图像（`vkQueuePresentKHR` 调用前）。
    SwapchainPresentBegin = 9,
    /// 交换链图像呈现已完成。
    SwapchainPresentEnd = 10,
}

impl GpuPhaseBreadcrumb {
    /// 返回稳定的 `u8` 判别值，供外部 `#[repr(C)]` 黑匣子快照零拷贝存储。
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// 从 `u8` 判别值还原阶段枚举；未知值回退为 [`Self::Idle`]。
    #[must_use]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::SwapchainRecreateBegin,
            2 => Self::SwapchainRecreateEnd,
            3 => Self::AtlasUploadBegin,
            4 => Self::AtlasUploadEnd,
            5 => Self::CommandBufferSubmitBegin,
            6 => Self::CommandBufferSubmitEnd,
            7 => Self::SwapchainAcquireBegin,
            8 => Self::SwapchainAcquireEnd,
            9 => Self::SwapchainPresentBegin,
            10 => Self::SwapchainPresentEnd,
            _ => Self::Idle,
        }
    }

    /// 返回面向诊断日志与报告的静态英文阶段名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::SwapchainRecreateBegin => "SwapchainRecreateBegin",
            Self::SwapchainRecreateEnd => "SwapchainRecreateEnd",
            Self::AtlasUploadBegin => "AtlasUploadBegin",
            Self::AtlasUploadEnd => "AtlasUploadEnd",
            Self::CommandBufferSubmitBegin => "CommandBufferSubmitBegin",
            Self::CommandBufferSubmitEnd => "CommandBufferSubmitEnd",
            Self::SwapchainAcquireBegin => "SwapchainAcquireBegin",
            Self::SwapchainAcquireEnd => "SwapchainAcquireEnd",
            Self::SwapchainPresentBegin => "SwapchainPresentBegin",
            Self::SwapchainPresentEnd => "SwapchainPresentEnd",
        }
    }

    /// 无锁记录进程级最新 GPU 阶段，并返回单调递增的切换序号。
    #[inline]
    pub fn record(phase: Self) -> u64 {
        GLOBAL_GPU_PHASE_TRACKER.record(phase)
    }

    /// 无锁读取进程级当前 GPU 阶段。
    #[inline]
    #[must_use]
    pub fn current() -> Self {
        GLOBAL_GPU_PHASE_TRACKER.current()
    }

    /// 无锁读取进程级前一个 GPU 阶段。
    #[inline]
    #[must_use]
    pub fn previous() -> Self {
        GLOBAL_GPU_PHASE_TRACKER.previous()
    }

    /// 无锁读取进程级阶段切换序号。
    #[inline]
    #[must_use]
    pub fn sequence() -> u64 {
        GLOBAL_GPU_PHASE_TRACKER.sequence()
    }

    /// 无锁更新进程级当前交换链物理尺寸 `(width, height)`。
    #[inline]
    pub fn set_extent(width: u32, height: u32) {
        GLOBAL_GPU_PHASE_TRACKER.set_extent(width, height);
    }

    /// 无锁读取进程级当前交换链物理尺寸 `(width, height)`。
    #[inline]
    #[must_use]
    pub fn extent() -> (u32, u32) {
        GLOBAL_GPU_PHASE_TRACKER.extent()
    }

    /// 无锁更新进程级当前有效缩放倍率 `effective_scale`（由运行时同步）。
    #[inline]
    pub fn set_effective_scale(scale: f32) {
        GLOBAL_GPU_PHASE_TRACKER.set_effective_scale(scale);
    }

    /// 无锁读取进程级当前有效缩放倍率 `effective_scale`。
    #[inline]
    #[must_use]
    pub fn effective_scale() -> f32 {
        GLOBAL_GPU_PHASE_TRACKER.effective_scale()
    }

    /// 无锁更新进程级当前 DevTools 窗口状态（由运行时同步）。
    #[inline]
    pub fn set_devtools_window_state(state: DevToolsWindowState) {
        GLOBAL_GPU_PHASE_TRACKER.set_devtools_window_state(state);
    }

    /// 无锁读取进程级当前 DevTools 窗口状态。
    #[inline]
    #[must_use]
    pub fn devtools_window_state() -> DevToolsWindowState {
        GLOBAL_GPU_PHASE_TRACKER.devtools_window_state()
    }

    /// 零堆分配捕获进程级最新 [`DeviceLostReport`] 快照。
    #[inline]
    #[must_use]
    pub fn snapshot() -> DeviceLostReport {
        GLOBAL_GPU_PHASE_TRACKER.snapshot()
    }

    /// 重置进程级追踪器至初始状态（供设备恢复后清理或测试隔离使用）。
    #[inline]
    pub fn reset() {
        GLOBAL_GPU_PHASE_TRACKER.reset();
    }
}

impl fmt::Display for GpuPhaseBreadcrumb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// DevTools 窗口运行态（纯框架级枚举，供 `DeviceLost` 与崩溃诊断输出）。
#[repr(u8)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum DevToolsWindowState {
    /// DevTools 未开启。
    #[default]
    Closed = 0,
    /// DevTools 已开启并停靠在宿主主窗口内。
    Docked = 1,
    /// DevTools 已开启并作为独立原生窗口运行。
    Undocked = 2,
}

impl DevToolsWindowState {
    /// 返回稳定的 `u8` 判别值。
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// 从 `u8` 判别值还原状态枚举；未知值回退为 [`Self::Closed`]。
    #[must_use]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Docked,
            2 => Self::Undocked,
            _ => Self::Closed,
        }
    }

    /// 返回面向诊断报告的静态英文状态名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Docked => "docked",
            Self::Undocked => "undocked",
        }
    }
}

impl fmt::Display for DevToolsWindowState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `VK_ERROR_DEVICE_LOST` 发生时的结构化诊断上下文快照（`Copy`、零堆分配、`#[repr(C)]`）。
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DeviceLostReport {
    /// 捕获瞬间的最新 GPU 阶段面包屑。
    pub phase: GpuPhaseBreadcrumb,
    /// 紧邻当前阶段之前记录的上一 GPU 阶段。
    pub previous_phase: GpuPhaseBreadcrumb,
    /// 当前 DevTools 窗口状态（关闭 / 停靠 / 独立）。
    pub devtools_window_state: DevToolsWindowState,
    /// 单调递增的阶段切换序号。
    pub transition_seq: u64,
    /// 当前交换链物理宽度（像素）。
    pub extent_width: u32,
    /// 当前交换链物理高度（像素）。
    pub extent_height: u32,
    /// 当前有效缩放倍率 `effective_scale`。
    pub effective_scale: f32,
}

impl DeviceLostReport {
    /// 从进程级全局追踪器零堆分配捕获当前 `DeviceLost` 上下文快照。
    #[inline]
    #[must_use]
    pub fn capture() -> Self {
        GLOBAL_GPU_PHASE_TRACKER.snapshot()
    }

    /// 从指定 [`AtomicGpuPhaseTracker`] 实例零堆分配捕获快照。
    #[inline]
    #[must_use]
    pub fn from_tracker(tracker: &AtomicGpuPhaseTracker) -> Self {
        tracker.snapshot()
    }

    /// 以 `(width, height)` 元组返回当前交换链物理尺寸。
    #[inline]
    #[must_use]
    pub const fn extent(&self) -> (u32, u32) {
        (self.extent_width, self.extent_height)
    }
}

impl fmt::Display for DeviceLostReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "GPU phase breadcrumb: {} (previous={}, seq={})",
            self.phase.as_str(),
            self.previous_phase.as_str(),
            self.transition_seq,
        )?;
        writeln!(
            f,
            "Swapchain extent: {}x{}",
            self.extent_width, self.extent_height,
        )?;
        writeln!(f, "Effective scale: {:.2}", self.effective_scale)?;
        write!(
            f,
            "DevTools window state: {}",
            self.devtools_window_state.as_str()
        )
    }
}

/// 打包交换链宽高至单个 `u64`，确保原子读写无撕裂。
#[inline]
const fn pack_extent(width: u32, height: u32) -> u64 {
    ((width as u64) << 32) | (height as u64)
}

/// 解包交换链宽高。
#[inline]
const fn unpack_extent(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, packed as u32)
}

/// 默认有效缩放倍率的 IEEE-754 位模式（`1.0_f32`）。
const DEFAULT_EFFECTIVE_SCALE_BITS: u32 = 1.0_f32.to_bits();

/// 无锁原子 GPU 阶段与几何上下文追踪器。
///
/// 全部字段均基于标准原子类型实现，支持任意线程并发读写而无堆分配、无互斥锁竞争。
#[derive(Debug)]
pub struct AtomicGpuPhaseTracker {
    phase: AtomicU8,
    previous_phase: AtomicU8,
    transition_seq: AtomicU64,
    packed_extent: AtomicU64,
    effective_scale_bits: AtomicU32,
    devtools_window_state: AtomicU8,
}

impl Default for AtomicGpuPhaseTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl AtomicGpuPhaseTracker {
    /// 创建一个初始化为默认空闲态的追踪器（支持 `static` 常量初始化）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: AtomicU8::new(GpuPhaseBreadcrumb::Idle.as_u8()),
            previous_phase: AtomicU8::new(GpuPhaseBreadcrumb::Idle.as_u8()),
            transition_seq: AtomicU64::new(0),
            packed_extent: AtomicU64::new(pack_extent(0, 0)),
            effective_scale_bits: AtomicU32::new(DEFAULT_EFFECTIVE_SCALE_BITS),
            devtools_window_state: AtomicU8::new(DevToolsWindowState::Closed.as_u8()),
        }
    }

    /// 无锁记录新的 GPU 阶段，更新上一阶段并递增切换序号。
    #[inline]
    pub fn record(&self, next: GpuPhaseBreadcrumb) -> u64 {
        let prev = self.phase.swap(next.as_u8(), Ordering::AcqRel);
        self.previous_phase.store(prev, Ordering::Release);
        self.transition_seq
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1)
    }

    /// 无锁读取当前 GPU 阶段。
    #[inline]
    #[must_use]
    pub fn current(&self) -> GpuPhaseBreadcrumb {
        GpuPhaseBreadcrumb::from_u8(self.phase.load(Ordering::Acquire))
    }

    /// 无锁读取上一 GPU 阶段。
    #[inline]
    #[must_use]
    pub fn previous(&self) -> GpuPhaseBreadcrumb {
        GpuPhaseBreadcrumb::from_u8(self.previous_phase.load(Ordering::Acquire))
    }

    /// 无锁读取当前切换序号。
    #[inline]
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.transition_seq.load(Ordering::Acquire)
    }

    /// 无锁更新当前交换链物理尺寸 `(width, height)`。
    #[inline]
    pub fn set_extent(&self, width: u32, height: u32) {
        self.packed_extent
            .store(pack_extent(width, height), Ordering::Release);
    }

    /// 无锁读取当前交换链物理尺寸 `(width, height)`。
    #[inline]
    #[must_use]
    pub fn extent(&self) -> (u32, u32) {
        unpack_extent(self.packed_extent.load(Ordering::Acquire))
    }

    /// 无锁更新当前有效缩放倍率；非有限或非正数自动回退为 `1.0`。
    #[inline]
    pub fn set_effective_scale(&self, scale: f32) {
        let sanitized = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        self.effective_scale_bits
            .store(sanitized.to_bits(), Ordering::Release);
    }

    /// 无锁读取当前有效缩放倍率。
    #[inline]
    #[must_use]
    pub fn effective_scale(&self) -> f32 {
        f32::from_bits(self.effective_scale_bits.load(Ordering::Acquire))
    }

    /// 无锁更新当前 DevTools 窗口状态。
    #[inline]
    pub fn set_devtools_window_state(&self, state: DevToolsWindowState) {
        self.devtools_window_state
            .store(state.as_u8(), Ordering::Release);
    }

    /// 无锁读取当前 DevTools 窗口状态。
    #[inline]
    #[must_use]
    pub fn devtools_window_state(&self) -> DevToolsWindowState {
        DevToolsWindowState::from_u8(self.devtools_window_state.load(Ordering::Acquire))
    }

    /// 零堆分配捕获当前追踪器的 [`DeviceLostReport`] 快照。
    #[inline]
    #[must_use]
    pub fn snapshot(&self) -> DeviceLostReport {
        let (extent_width, extent_height) = self.extent();
        DeviceLostReport {
            phase: self.current(),
            previous_phase: self.previous(),
            devtools_window_state: self.devtools_window_state(),
            transition_seq: self.sequence(),
            extent_width,
            extent_height,
            effective_scale: self.effective_scale(),
        }
    }

    /// 重置全部原子状态至初始默认值。
    #[inline]
    pub fn reset(&self) {
        self.phase
            .store(GpuPhaseBreadcrumb::Idle.as_u8(), Ordering::Release);
        self.previous_phase
            .store(GpuPhaseBreadcrumb::Idle.as_u8(), Ordering::Release);
        self.transition_seq.store(0, Ordering::Release);
        self.packed_extent
            .store(pack_extent(0, 0), Ordering::Release);
        self.effective_scale_bits
            .store(DEFAULT_EFFECTIVE_SCALE_BITS, Ordering::Release);
        self.devtools_window_state
            .store(DevToolsWindowState::Closed.as_u8(), Ordering::Release);
    }
}

/// 进程级全局无锁 GPU 阶段与诊断上下文追踪器。
pub static GLOBAL_GPU_PHASE_TRACKER: AtomicGpuPhaseTracker = AtomicGpuPhaseTracker::new();

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// 串行化访问进程级全局追踪器的测试守卫，避免多线程 `cargo test` 互相干扰。
    static GLOBAL_BREADCRUMB_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn gpu_phase_breadcrumb_u8_roundtrip_and_unknown_fallback() {
        let all = [
            GpuPhaseBreadcrumb::Idle,
            GpuPhaseBreadcrumb::SwapchainRecreateBegin,
            GpuPhaseBreadcrumb::SwapchainRecreateEnd,
            GpuPhaseBreadcrumb::AtlasUploadBegin,
            GpuPhaseBreadcrumb::AtlasUploadEnd,
            GpuPhaseBreadcrumb::CommandBufferSubmitBegin,
            GpuPhaseBreadcrumb::CommandBufferSubmitEnd,
            GpuPhaseBreadcrumb::SwapchainAcquireBegin,
            GpuPhaseBreadcrumb::SwapchainAcquireEnd,
            GpuPhaseBreadcrumb::SwapchainPresentBegin,
            GpuPhaseBreadcrumb::SwapchainPresentEnd,
        ];
        for phase in all {
            assert_eq!(GpuPhaseBreadcrumb::from_u8(phase.as_u8()), phase);
            assert!(!phase.as_str().is_empty());
            assert_eq!(phase.to_string(), phase.as_str());
        }
        assert_eq!(GpuPhaseBreadcrumb::from_u8(255), GpuPhaseBreadcrumb::Idle);
    }

    #[test]
    fn devtools_window_state_u8_roundtrip_and_unknown_fallback() {
        let all = [
            DevToolsWindowState::Closed,
            DevToolsWindowState::Docked,
            DevToolsWindowState::Undocked,
        ];
        for state in all {
            assert_eq!(DevToolsWindowState::from_u8(state.as_u8()), state);
            assert_eq!(state.to_string(), state.as_str());
        }
        assert_eq!(
            DevToolsWindowState::from_u8(99),
            DevToolsWindowState::Closed
        );
    }

    #[test]
    fn tracker_records_phase_transitions_and_context_fields() {
        let tracker = AtomicGpuPhaseTracker::new();
        assert_eq!(tracker.current(), GpuPhaseBreadcrumb::Idle);
        assert_eq!(tracker.previous(), GpuPhaseBreadcrumb::Idle);
        assert_eq!(tracker.sequence(), 0);
        assert_eq!(tracker.extent(), (0, 0));
        assert!((tracker.effective_scale() - 1.0).abs() < f32::EPSILON);
        assert_eq!(tracker.devtools_window_state(), DevToolsWindowState::Closed);

        tracker.set_extent(1920, 1080);
        tracker.set_effective_scale(3.5);
        tracker.set_devtools_window_state(DevToolsWindowState::Docked);

        let seq1 = tracker.record(GpuPhaseBreadcrumb::SwapchainRecreateBegin);
        assert_eq!(seq1, 1);
        assert_eq!(
            tracker.current(),
            GpuPhaseBreadcrumb::SwapchainRecreateBegin
        );
        assert_eq!(tracker.previous(), GpuPhaseBreadcrumb::Idle);

        let seq2 = tracker.record(GpuPhaseBreadcrumb::SwapchainRecreateEnd);
        assert_eq!(seq2, 2);
        assert_eq!(tracker.current(), GpuPhaseBreadcrumb::SwapchainRecreateEnd);
        assert_eq!(
            tracker.previous(),
            GpuPhaseBreadcrumb::SwapchainRecreateBegin
        );

        let seq3 = tracker.record(GpuPhaseBreadcrumb::AtlasUploadBegin);
        assert_eq!(seq3, 3);
        let seq4 = tracker.record(GpuPhaseBreadcrumb::AtlasUploadEnd);
        assert_eq!(seq4, 4);
        let seq5 = tracker.record(GpuPhaseBreadcrumb::CommandBufferSubmitBegin);
        assert_eq!(seq5, 5);

        let report = DeviceLostReport::from_tracker(&tracker);
        assert_eq!(report.phase, GpuPhaseBreadcrumb::CommandBufferSubmitBegin);
        assert_eq!(report.previous_phase, GpuPhaseBreadcrumb::AtlasUploadEnd);
        assert_eq!(report.transition_seq, 5);
        assert_eq!(report.extent(), (1920, 1080));
        assert!((report.effective_scale - 3.5).abs() < f32::EPSILON);
        assert_eq!(report.devtools_window_state, DevToolsWindowState::Docked);

        let formatted = report.to_string();
        assert!(formatted.contains("CommandBufferSubmitBegin"));
        assert!(formatted.contains("previous=AtlasUploadEnd"));
        assert!(formatted.contains("seq=5"));
        assert!(formatted.contains("1920x1080"));
        assert!(formatted.contains("3.50"));
        assert!(formatted.contains("docked"));
    }

    #[test]
    fn tracker_sanitizes_non_finite_or_non_positive_effective_scale() {
        let tracker = AtomicGpuPhaseTracker::new();
        tracker.set_effective_scale(2.25);
        assert!((tracker.effective_scale() - 2.25).abs() < f32::EPSILON);

        for invalid in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -2.0] {
            tracker.set_effective_scale(invalid);
            assert!((tracker.effective_scale() - 1.0).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn tracker_is_lock_free_under_concurrent_updates() {
        let tracker = Arc::new(AtomicGpuPhaseTracker::new());
        let mut handles = Vec::new();
        for tid in 0..4u32 {
            let shared = Arc::clone(&tracker);
            handles.push(std::thread::spawn(move || {
                for step in 0..200u32 {
                    let phase = match (tid + step) % 6 {
                        0 => GpuPhaseBreadcrumb::SwapchainRecreateBegin,
                        1 => GpuPhaseBreadcrumb::SwapchainRecreateEnd,
                        2 => GpuPhaseBreadcrumb::AtlasUploadBegin,
                        3 => GpuPhaseBreadcrumb::AtlasUploadEnd,
                        4 => GpuPhaseBreadcrumb::CommandBufferSubmitBegin,
                        _ => GpuPhaseBreadcrumb::CommandBufferSubmitEnd,
                    };
                    shared.record(phase);
                    shared.set_extent(640 + step, 360 + tid);
                    shared.set_effective_scale(1.0 + f32::from((step % 4) as u8));
                    shared.set_devtools_window_state(match step % 3 {
                        0 => DevToolsWindowState::Closed,
                        1 => DevToolsWindowState::Docked,
                        _ => DevToolsWindowState::Undocked,
                    });
                    let snap = shared.snapshot();
                    assert!(snap.effective_scale.is_finite() && snap.effective_scale > 0.0);
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker thread completed");
        }
        assert_eq!(tracker.sequence(), 800);
    }

    #[test]
    fn device_lost_error_formats_global_breadcrumb_context() {
        let _guard = GLOBAL_BREADCRUMB_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        GpuPhaseBreadcrumb::reset();
        GpuPhaseBreadcrumb::set_extent(1280, 720);
        GpuPhaseBreadcrumb::set_effective_scale(4.0);
        GpuPhaseBreadcrumb::set_devtools_window_state(DevToolsWindowState::Undocked);
        GpuPhaseBreadcrumb::record(GpuPhaseBreadcrumb::SwapchainRecreateBegin);

        let err = crate::device::GpuError::DeviceLost;
        let structured = err
            .device_lost_report()
            .expect("DeviceLost yields structured report");
        assert_eq!(structured.phase, GpuPhaseBreadcrumb::SwapchainRecreateBegin);
        assert_eq!(structured.extent(), (1280, 720));
        assert!((structured.effective_scale - 4.0).abs() < f32::EPSILON);
        assert_eq!(
            structured.devtools_window_state,
            DevToolsWindowState::Undocked
        );

        let display = err.to_string();
        assert!(display.contains("VK_ERROR_DEVICE_LOST"));
        assert!(display.contains("SwapchainRecreateBegin"));
        assert!(display.contains("1280x720"));
        assert!(display.contains("4.00"));
        assert!(display.contains("undocked"));

        let diag = err.diagnostic_report();
        assert!(diag.contains("GPU phase breadcrumb: SwapchainRecreateBegin"));
        assert!(diag.contains("Swapchain extent: 1280x720"));
        assert!(diag.contains("Effective scale: 4.00"));
        assert!(diag.contains("DevTools window state: undocked"));

        assert!(
            crate::device::GpuError::Allocation("oom".into())
                .device_lost_report()
                .is_none()
        );
        GpuPhaseBreadcrumb::reset();
    }
}
