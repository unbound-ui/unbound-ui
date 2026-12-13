//! 无锁主线程心跳探针（`MainLoopHeartbeat`）。
//!
//! 供平台主事件循环（Win32 / X11 / Wayland）在休眠等待、事件派发、渲染与系统模态循环
//! 之间原子上报当前执行阶段与进入时间戳；外部看门狗线程可在完全无锁的前提下读取快照，
//! 精准区分「合法零功耗休眠 / 系统模态循环」与「主线程真正卡死」。

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

/// 平台主事件循环的当前执行阶段。
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainLoopPhase {
    /// 空闲休眠等待系统消息或定时器唤醒（零功耗休眠态，绝不判定为卡死）。
    IdleSleep = 0,
    /// 正在派发平台输入、窗口或应用事件。
    EventDispatch = 1,
    /// 正在执行布局、绘制或帧提交。
    Rendering = 2,
    /// 处于操作系统托管的模态循环中（如 Win32 `WM_ENTERSIZEMOVE`..`WM_EXITSIZEMOVE`、
    /// `WM_ENTERMENULOOP`..`WM_EXITMENULOOP` 与 OLE `DoDragDrop`，绝不判定为卡死）。
    ModalLoop = 3,
    /// 正在执行共享或单窗 GPU 设备丢失恢复与资源重建（受有界看门狗宽限保护）。
    GpuRecovery = 4,
}

impl MainLoopPhase {
    const fn as_u8(self) -> u8 {
        self as u8
    }

    const fn from_u8(raw: u8) -> Self {
        match raw {
            0 => Self::IdleSleep,
            1 => Self::EventDispatch,
            2 => Self::Rendering,
            3 => Self::ModalLoop,
            4 => Self::GpuRecovery,
            _ => Self::EventDispatch,
        }
    }

    /// 返回当前阶段是否纳入卡死超时监控（`IdleSleep` 与 `ModalLoop` 恒返回 `false`）。
    #[must_use]
    pub const fn is_stall_monitored(self) -> bool {
        matches!(
            self,
            Self::EventDispatch | Self::Rendering | Self::GpuRecovery
        )
    }
}

/// 主线程心跳探针的一致性只读快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainLoopHeartbeatSnapshot {
    /// 主事件循环当前所处阶段。
    pub phase: MainLoopPhase,
    /// 进入当前阶段时的单调毫秒时间戳。
    pub entered_at_ms: u64,
    /// 每次阶段切换严格单调递增的写入序号。
    pub seq: u64,
}

/// 全局进程单调时钟原点，确保 `entered_at_ms` 不受系统墙钟回拨影响。
static PROCESS_EPOCH: OnceLock<Instant> = OnceLock::new();

/// 进程级全局主线程心跳探针单例。
static GLOBAL_HEARTBEAT: MainLoopHeartbeat = MainLoopHeartbeat::new();

/// 返回自进程首次采样以来的单调递增毫秒数。
#[must_use]
pub(crate) fn monotonic_now_ms() -> u64 {
    let epoch = PROCESS_EPOCH.get_or_init(Instant::now);
    let elapsed = Instant::now().saturating_duration_since(*epoch).as_millis();
    u64::try_from(elapsed).unwrap_or(u64::MAX)
}

/// 无锁主线程心跳探针。
///
/// 内部仅使用 `AtomicU8`、`AtomicU32` 与 `AtomicU64`，主线程写入路径零锁、零分配；
/// 看门狗线程可通过 [`Self::snapshot`]、[`Self::is_stalled_at`] 或 [`Self::is_stalled`]
/// 安全采样当前主循环状态。
#[derive(Debug)]
pub struct MainLoopHeartbeat {
    phase: AtomicU8,
    modal_depth: AtomicU32,
    gpu_recovery_depth: AtomicU32,
    entered_at_ms: AtomicU64,
    seq: AtomicU64,
}

impl Default for MainLoopHeartbeat {
    fn default() -> Self {
        Self::new()
    }
}

impl MainLoopHeartbeat {
    /// 返回进程级全局无锁主线程心跳探针引用。
    #[must_use]
    pub fn global() -> &'static Self {
        &GLOBAL_HEARTBEAT
    }

    /// 创建一个新的主线程心跳探针（初始阶段为 [`MainLoopPhase::IdleSleep`]，时间戳、深度与序号均为 `0`）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: AtomicU8::new(MainLoopPhase::IdleSleep.as_u8()),
            modal_depth: AtomicU32::new(0),
            gpu_recovery_depth: AtomicU32::new(0),
            entered_at_ms: AtomicU64::new(0),
            seq: AtomicU64::new(0),
        }
    }

    /// 内部无条件写入阶段、时间戳与递增序号。
    fn record_phase_at(&self, phase: MainLoopPhase, now_ms: u64) {
        self.entered_at_ms.store(now_ms, Ordering::Relaxed);
        self.phase.store(phase.as_u8(), Ordering::Release);
        self.seq.fetch_add(1, Ordering::AcqRel);
    }

    /// 返回当前活跃的模态循环嵌套深度（`0` 表示未处于受守卫的模态循环）。
    #[must_use]
    pub fn modal_depth(&self) -> u32 {
        self.modal_depth.load(Ordering::Acquire)
    }

    /// 使用当前单调时钟记录主循环进入指定阶段，并原子递增单调序号。
    pub fn set_phase(&self, phase: MainLoopPhase) {
        self.set_phase_at(phase, monotonic_now_ms());
    }

    /// 使用调用方显式提供的单调毫秒时间戳记录主循环阶段切换（便于纯逻辑确定性测试）。
    ///
    /// 若当前仍处于嵌套模态循环中（`modal_depth > 0`），除显式传入 [`MainLoopPhase::ModalLoop`]
    /// 外不会提前覆写阶段，防止嵌套消息或外部回调误解除模态保护。
    pub fn set_phase_at(&self, phase: MainLoopPhase, now_ms: u64) {
        if self.modal_depth.load(Ordering::Acquire) > 0 && phase != MainLoopPhase::ModalLoop {
            self.record_phase_at(MainLoopPhase::ModalLoop, now_ms);
            return;
        }
        if self.gpu_recovery_depth.load(Ordering::Acquire) > 0
            && phase != MainLoopPhase::GpuRecovery
        {
            self.record_phase_at(MainLoopPhase::GpuRecovery, now_ms);
            return;
        }
        self.record_phase_at(phase, now_ms);
    }

    /// 返回当前活跃的 GPU 恢复阶段守卫嵌套深度（`0` 表示未处于受守卫的 GPU 恢复阶段）。
    #[must_use]
    pub fn gpu_recovery_depth(&self) -> u32 {
        self.gpu_recovery_depth.load(Ordering::Acquire)
    }

    fn push_gpu_recovery_at(&self, now_ms: u64) -> MainLoopPhase {
        let prev = self.snapshot().phase;
        let previous_phase = if prev == MainLoopPhase::GpuRecovery {
            MainLoopPhase::EventDispatch
        } else {
            prev
        };
        self.gpu_recovery_depth.fetch_add(1, Ordering::AcqRel);
        self.record_phase_at(MainLoopPhase::GpuRecovery, now_ms);
        previous_phase
    }

    fn pop_gpu_recovery_at(&self, restore_phase: MainLoopPhase, now_ms: u64) {
        let mut cur = self.gpu_recovery_depth.load(Ordering::Acquire);
        let prev = loop {
            let next = cur.saturating_sub(1);
            match self.gpu_recovery_depth.compare_exchange_weak(
                cur,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(p) => break p,
                Err(actual) => cur = actual,
            }
        };
        if prev <= 1 {
            let target = if restore_phase == MainLoopPhase::GpuRecovery {
                MainLoopPhase::EventDispatch
            } else {
                restore_phase
            };
            self.set_phase_at(target, now_ms);
        } else {
            self.record_phase_at(MainLoopPhase::GpuRecovery, now_ms);
        }
    }

    /// 压入一层操作系统模态循环并切入 [`MainLoopPhase::ModalLoop`]（支持嵌套调用）。
    pub fn push_modal_loop(&self) {
        self.push_modal_loop_at(monotonic_now_ms());
    }

    /// 使用显式单调毫秒时间戳压入一层操作系统模态循环（便于确定性测试）。
    pub fn push_modal_loop_at(&self, now_ms: u64) {
        self.modal_depth.fetch_add(1, Ordering::AcqRel);
        self.record_phase_at(MainLoopPhase::ModalLoop, now_ms);
    }

    /// 弹出一层操作系统模态循环；仅当嵌套深度归零时恢复为 [`MainLoopPhase::EventDispatch`]。
    pub fn pop_modal_loop(&self) {
        self.pop_modal_loop_at(monotonic_now_ms());
    }

    /// 使用显式单调毫秒时间戳弹出一层操作系统模态循环（便于确定性测试）。
    pub fn pop_modal_loop_at(&self, now_ms: u64) {
        let mut cur = self.modal_depth.load(Ordering::Acquire);
        let prev = loop {
            let next = cur.saturating_sub(1);
            match self.modal_depth.compare_exchange_weak(
                cur,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(p) => break p,
                Err(actual) => cur = actual,
            }
        };
        if prev <= 1 {
            self.record_phase_at(MainLoopPhase::EventDispatch, now_ms);
        } else {
            self.record_phase_at(MainLoopPhase::ModalLoop, now_ms);
        }
    }

    /// 进入嵌套安全的模态循环 RAII 守卫，确保正常返回或 panic unwind 时自动恢复阶段。
    pub fn enter_modal_guard(&self) -> MainLoopModalGuard<'_> {
        MainLoopModalGuard::enter(self)
    }

    /// 进入 GPU 恢复阶段 RAII 守卫，确保正常返回、早退熔断或 panic unwind 时自动恢复先前阶段。
    pub fn enter_gpu_recovery_guard(&self) -> MainLoopGpuRecoveryGuard<'_> {
        MainLoopGpuRecoveryGuard::enter(self)
    }

    /// 无锁读取当前主线程心跳一致性快照。
    #[must_use]
    pub fn snapshot(&self) -> MainLoopHeartbeatSnapshot {
        // 有限次重试以对齐同代写入，同时保证严格无阻塞（bounded wait-free）。
        for _ in 0..8 {
            let seq_before = self.seq.load(Ordering::Acquire);
            let phase = MainLoopPhase::from_u8(self.phase.load(Ordering::Acquire));
            let entered_at_ms = self.entered_at_ms.load(Ordering::Relaxed);
            let seq_after = self.seq.load(Ordering::Acquire);
            if seq_before == seq_after {
                return MainLoopHeartbeatSnapshot {
                    phase,
                    entered_at_ms,
                    seq: seq_after,
                };
            }
        }
        MainLoopHeartbeatSnapshot {
            phase: MainLoopPhase::from_u8(self.phase.load(Ordering::Acquire)),
            entered_at_ms: self.entered_at_ms.load(Ordering::Relaxed),
            seq: self.seq.load(Ordering::Acquire),
        }
    }

    /// 基于指定当前时间戳 `now_ms` 与卡死阈值 `threshold_ms` 判断主线程是否卡死。
    ///
    /// [`MainLoopPhase::IdleSleep`] 与 [`MainLoopPhase::ModalLoop`] 永远返回 `false`，
    /// 防止零功耗空闲休眠或操作系统模态循环触发误报。
    #[must_use]
    pub fn is_stalled_at(&self, now_ms: u64, threshold_ms: u64) -> bool {
        let snap = self.snapshot();
        match snap.phase {
            MainLoopPhase::IdleSleep | MainLoopPhase::ModalLoop => false,
            MainLoopPhase::EventDispatch
            | MainLoopPhase::Rendering
            | MainLoopPhase::GpuRecovery => {
                now_ms.saturating_sub(snap.entered_at_ms) >= threshold_ms
            }
        }
    }

    /// 使用当前单调时钟判断主线程是否超过 `threshold_ms` 毫秒未推进阶段。
    #[must_use]
    pub fn is_stalled(&self, threshold_ms: u64) -> bool {
        self.is_stalled_at(monotonic_now_ms(), threshold_ms)
    }
}

/// 操作系统模态循环 RAII 心跳守卫。
///
/// 构造时通过 [`MainLoopHeartbeat::push_modal_loop`] 进入 [`MainLoopPhase::ModalLoop`]，
/// 析构时（无论正常退出还是 panic unwind）自动调用 [`MainLoopHeartbeat::pop_modal_loop`]
/// 递减嵌套计数并在最外层退出时恢复为 [`MainLoopPhase::EventDispatch`]。
#[derive(Debug)]
#[must_use = "guard must be bound for the duration of the modal loop"]
pub struct MainLoopModalGuard<'a> {
    heartbeat: &'a MainLoopHeartbeat,
}

impl<'a> MainLoopModalGuard<'a> {
    /// 使用当前单调时钟进入受守卫的模态循环。
    pub fn enter(heartbeat: &'a MainLoopHeartbeat) -> Self {
        heartbeat.push_modal_loop();
        Self { heartbeat }
    }

    /// 使用显式单调毫秒时间戳进入受守卫的模态循环（便于确定性单元测试）。
    pub fn enter_at(heartbeat: &'a MainLoopHeartbeat, now_ms: u64) -> Self {
        heartbeat.push_modal_loop_at(now_ms);
        Self { heartbeat }
    }
}

impl Drop for MainLoopModalGuard<'_> {
    fn drop(&mut self) {
        self.heartbeat.pop_modal_loop();
    }
}

/// GPU 设备恢复阶段的 RAII 心跳守卫。
///
/// 构造时记录进入前的 [`MainLoopPhase`] 并切换为 [`MainLoopPhase::GpuRecovery`]，
/// 析构时（无论正常退出、早退熔断还是 panic unwind）自动恢复进入前的阶段
/// （若进入前已处于 `GpuRecovery`，则回落为 [`MainLoopPhase::EventDispatch`]，绝不残留恢复态）。
#[derive(Debug)]
#[must_use = "guard must be bound for the duration of GPU recovery"]
pub struct MainLoopGpuRecoveryGuard<'a> {
    heartbeat: &'a MainLoopHeartbeat,
    previous_phase: MainLoopPhase,
}

impl<'a> MainLoopGpuRecoveryGuard<'a> {
    /// 使用当前单调时钟进入 GPU 恢复阶段守卫。
    pub fn enter(heartbeat: &'a MainLoopHeartbeat) -> Self {
        Self::enter_at(heartbeat, monotonic_now_ms())
    }

    /// 使用显式单调毫秒时间戳进入 GPU 恢复阶段守卫（便于确定性单元测试）。
    pub fn enter_at(heartbeat: &'a MainLoopHeartbeat, now_ms: u64) -> Self {
        let previous_phase = heartbeat.push_gpu_recovery_at(now_ms);
        Self {
            heartbeat,
            previous_phase,
        }
    }
}

impl Drop for MainLoopGpuRecoveryGuard<'_> {
    fn drop(&mut self) {
        self.heartbeat
            .pop_gpu_recovery_at(self.previous_phase, monotonic_now_ms());
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MainLoopGpuRecoveryGuard, MainLoopHeartbeat, MainLoopHeartbeatSnapshot, MainLoopModalGuard,
        MainLoopPhase,
    };

    #[test]
    fn initial_state_is_idle_sleep_and_never_stalled() {
        let hb = MainLoopHeartbeat::new();
        assert_eq!(
            hb.snapshot(),
            MainLoopHeartbeatSnapshot {
                phase: MainLoopPhase::IdleSleep,
                entered_at_ms: 0,
                seq: 0,
            }
        );
        assert_eq!(hb.modal_depth(), 0);
        assert!(!hb.is_stalled_at(10_000_000, 1));
        assert!(!hb.is_stalled(1));
    }

    #[test]
    fn phase_transitions_increment_seq_monotonically() {
        let hb = MainLoopHeartbeat::new();

        hb.set_phase_at(MainLoopPhase::EventDispatch, 100);
        let s1 = hb.snapshot();
        assert_eq!(s1.phase, MainLoopPhase::EventDispatch);
        assert_eq!(s1.entered_at_ms, 100);
        assert_eq!(s1.seq, 1);

        hb.set_phase_at(MainLoopPhase::Rendering, 105);
        let s2 = hb.snapshot();
        assert_eq!(s2.phase, MainLoopPhase::Rendering);
        assert_eq!(s2.entered_at_ms, 105);
        assert_eq!(s2.seq, 2);

        hb.set_phase_at(MainLoopPhase::ModalLoop, 120);
        let s3 = hb.snapshot();
        assert_eq!(s3.phase, MainLoopPhase::ModalLoop);
        assert_eq!(s3.entered_at_ms, 120);
        assert_eq!(s3.seq, 3);

        hb.set_phase_at(MainLoopPhase::IdleSleep, 500);
        let s4 = hb.snapshot();
        assert_eq!(s4.phase, MainLoopPhase::IdleSleep);
        assert_eq!(s4.entered_at_ms, 500);
        assert_eq!(s4.seq, 4);

        assert!(s1.seq < s2.seq && s2.seq < s3.seq && s3.seq < s4.seq);
    }

    #[test]
    fn idle_sleep_and_modal_loop_never_false_positive_stall() {
        let hb = MainLoopHeartbeat::new();

        hb.set_phase_at(MainLoopPhase::IdleSleep, 1_000);
        assert!(!hb.is_stalled_at(1_000 + 3_600_000, 500));
        assert!(!MainLoopPhase::IdleSleep.is_stall_monitored());

        hb.set_phase_at(MainLoopPhase::ModalLoop, 2_000);
        assert!(!hb.is_stalled_at(2_000 + 3_600_000, 500));
        assert!(!MainLoopPhase::ModalLoop.is_stall_monitored());
    }

    #[test]
    fn event_dispatch_and_rendering_detect_stall_at_threshold() {
        let hb = MainLoopHeartbeat::new();

        hb.set_phase_at(MainLoopPhase::EventDispatch, 1_000);
        assert!(MainLoopPhase::EventDispatch.is_stall_monitored());
        assert!(!hb.is_stalled_at(1_000, 5_000));
        assert!(!hb.is_stalled_at(5_999, 5_000));
        assert!(hb.is_stalled_at(6_000, 5_000));
        assert!(hb.is_stalled_at(9_500, 5_000));

        // 切回更早时间戳（防御性 saturating_sub）不误报。
        assert!(!hb.is_stalled_at(500, 5_000));

        hb.set_phase_at(MainLoopPhase::Rendering, 10_000);
        assert!(MainLoopPhase::Rendering.is_stall_monitored());
        assert!(!hb.is_stalled_at(12_999, 3_000));
        assert!(hb.is_stalled_at(13_000, 3_000));

        // 回到 IdleSleep 后立即解除卡死状态。
        hb.set_phase_at(MainLoopPhase::IdleSleep, 13_001);
        assert!(!hb.is_stalled_at(50_000, 3_000));
    }

    #[test]
    fn global_singleton_accepts_phase_updates() {
        let global = MainLoopHeartbeat::global();
        let before = global.snapshot().seq;
        global.set_phase(MainLoopPhase::IdleSleep);
        let after = global.snapshot();
        assert_eq!(after.phase, MainLoopPhase::IdleSleep);
        assert!(after.seq > before);
        assert!(!global.is_stalled(1));
    }

    #[test]
    fn modal_guard_enters_modal_loop_and_restores_event_dispatch_on_drop() {
        let hb = MainLoopHeartbeat::new();
        hb.set_phase_at(MainLoopPhase::EventDispatch, 100);

        {
            let _guard = MainLoopModalGuard::enter_at(&hb, 200);
            assert_eq!(hb.modal_depth(), 1);
            assert_eq!(hb.snapshot().phase, MainLoopPhase::ModalLoop);
            assert!(!hb.is_stalled_at(200 + 60_000, 5_000));
        }

        assert_eq!(hb.modal_depth(), 0);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::EventDispatch);
    }

    #[test]
    fn nested_modal_guards_keep_modal_loop_until_outermost_exits() {
        let hb = MainLoopHeartbeat::new();
        hb.set_phase_at(MainLoopPhase::EventDispatch, 50);

        let outer = MainLoopModalGuard::enter_at(&hb, 100);
        assert_eq!(hb.modal_depth(), 1);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::ModalLoop);

        {
            let _inner = MainLoopModalGuard::enter_at(&hb, 150);
            assert_eq!(hb.modal_depth(), 2);
            assert_eq!(hb.snapshot().phase, MainLoopPhase::ModalLoop);
        }

        // 内层退出后外层仍活跃，必须保持 ModalLoop 绝不提前切回 EventDispatch。
        assert_eq!(hb.modal_depth(), 1);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::ModalLoop);
        assert!(!hb.is_stalled_at(100_000, 5_000));

        drop(outer);
        assert_eq!(hb.modal_depth(), 0);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::EventDispatch);
    }

    #[test]
    fn modal_guard_restores_phase_on_panic_unwind() {
        let hb = MainLoopHeartbeat::new();
        hb.set_phase_at(MainLoopPhase::EventDispatch, 100);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = MainLoopModalGuard::enter_at(&hb, 200);
            assert_eq!(hb.modal_depth(), 1);
            assert_eq!(hb.snapshot().phase, MainLoopPhase::ModalLoop);
            panic!("simulated modal panic");
        }));

        assert!(result.is_err());
        assert_eq!(hb.modal_depth(), 0);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::EventDispatch);
    }

    #[test]
    fn unbalanced_pop_modal_loop_does_not_underflow() {
        let hb = MainLoopHeartbeat::new();
        hb.pop_modal_loop_at(100);
        assert_eq!(hb.modal_depth(), 0);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::EventDispatch);
    }

    #[test]
    fn set_phase_does_not_override_active_modal_loop() {
        let hb = MainLoopHeartbeat::new();
        let guard = MainLoopModalGuard::enter_at(&hb, 100);

        hb.set_phase_at(MainLoopPhase::Rendering, 200);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::ModalLoop);
        hb.set_phase_at(MainLoopPhase::IdleSleep, 300);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::ModalLoop);

        drop(guard);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::EventDispatch);
    }

    #[test]
    fn continuous_redraw_frame_advances_prevent_false_stall() {
        let hb = MainLoopHeartbeat::new();
        let mut last_seq = hb.snapshot().seq;

        // 模拟连续 10 秒（625 帧 @ 16ms）持续重绘/动画而不进入 IdleSleep。
        for frame in 0..625_u64 {
            let t = frame * 16;
            hb.set_phase_at(MainLoopPhase::EventDispatch, t);
            let s_dispatch = hb.snapshot();
            assert!(s_dispatch.seq > last_seq);
            last_seq = s_dispatch.seq;

            hb.set_phase_at(MainLoopPhase::Rendering, t + 4);
            let s_render = hb.snapshot();
            assert!(s_render.seq > last_seq);
            assert_eq!(s_render.entered_at_ms, t + 4);
            last_seq = s_render.seq;

            assert!(!hb.is_stalled_at(t + 16, 5_000));
        }

        // 若渲染阶段真正卡死超过阈值，仍能准确检出。
        let freeze_at = 625 * 16 + 4;
        assert!(hb.is_stalled_at(freeze_at + 5_000, 5_000));
    }

    #[test]
    fn gpu_recovery_phase_is_stall_monitored_with_bounded_threshold() {
        let hb = MainLoopHeartbeat::new();
        assert!(MainLoopPhase::GpuRecovery.is_stall_monitored());

        hb.set_phase_at(MainLoopPhase::GpuRecovery, 1_000);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::GpuRecovery);
        assert!(!hb.is_stalled_at(1_000 + 17_999, 18_000));
        assert!(hb.is_stalled_at(1_000 + 18_000, 18_000));
    }

    #[test]
    fn gpu_recovery_guard_restores_previous_phase_on_normal_and_error_exit() {
        let hb = MainLoopHeartbeat::new();
        hb.set_phase_at(MainLoopPhase::Rendering, 100);

        let result: Result<(), &str> = {
            let _guard = MainLoopGpuRecoveryGuard::enter_at(&hb, 200);
            assert_eq!(hb.gpu_recovery_depth(), 1);
            assert_eq!(hb.snapshot().phase, MainLoopPhase::GpuRecovery);
            // 恢复守卫活跃期间外部 set_phase 不得提前覆盖 GpuRecovery。
            hb.set_phase_at(MainLoopPhase::EventDispatch, 250);
            assert_eq!(hb.snapshot().phase, MainLoopPhase::GpuRecovery);
            Err("simulated circuit breaker abort")
        };

        assert!(result.is_err());
        assert_eq!(hb.gpu_recovery_depth(), 0);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::Rendering);
    }

    #[test]
    fn gpu_recovery_guard_restores_phase_on_panic_unwind() {
        let hb = MainLoopHeartbeat::new();
        hb.set_phase_at(MainLoopPhase::EventDispatch, 100);

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = hb.enter_gpu_recovery_guard();
            assert_eq!(hb.gpu_recovery_depth(), 1);
            assert_eq!(hb.snapshot().phase, MainLoopPhase::GpuRecovery);
            panic!("simulated gpu recovery panic");
        }));

        assert!(result.is_err());
        assert_eq!(hb.gpu_recovery_depth(), 0);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::EventDispatch);
    }

    #[test]
    fn nested_gpu_recovery_guards_keep_phase_until_outermost_exits() {
        let hb = MainLoopHeartbeat::new();
        hb.set_phase_at(MainLoopPhase::Rendering, 50);

        let outer = MainLoopGpuRecoveryGuard::enter_at(&hb, 100);
        assert_eq!(hb.gpu_recovery_depth(), 1);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::GpuRecovery);

        {
            let _inner = MainLoopGpuRecoveryGuard::enter_at(&hb, 150);
            assert_eq!(hb.gpu_recovery_depth(), 2);
            assert_eq!(hb.snapshot().phase, MainLoopPhase::GpuRecovery);
        }

        // 内层退出后外层仍活跃，必须保持 GpuRecovery 绝不提前切回原阶段。
        assert_eq!(hb.gpu_recovery_depth(), 1);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::GpuRecovery);

        drop(outer);
        assert_eq!(hb.gpu_recovery_depth(), 0);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::Rendering);
    }

    #[test]
    fn gpu_recovery_guard_never_leaves_stale_recovery_phase() {
        let hb = MainLoopHeartbeat::new();
        hb.set_phase_at(MainLoopPhase::GpuRecovery, 100);

        {
            let _guard = MainLoopGpuRecoveryGuard::enter_at(&hb, 200);
            assert_eq!(hb.snapshot().phase, MainLoopPhase::GpuRecovery);
        }

        assert_eq!(hb.gpu_recovery_depth(), 0);
        assert_eq!(hb.snapshot().phase, MainLoopPhase::EventDispatch);
    }
}
