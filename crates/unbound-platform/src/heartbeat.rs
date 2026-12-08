//! 无锁主线程心跳探针（`MainLoopHeartbeat`）。
//!
//! 供平台主事件循环（Win32 / X11 / Wayland）在休眠等待、事件派发、渲染与系统模态拖拽
//! 之间原子上报当前执行阶段与进入时间戳；外部看门狗线程可在完全无锁的前提下读取快照，
//! 精准区分「合法零功耗休眠 / 系统模态拖拽」与「主线程真正卡死」。

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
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
    /// 处于操作系统托管的模态循环中（如 Win32 `WM_ENTERSIZEMOVE`..`WM_EXITSIZEMOVE`，绝不判定为卡死）。
    ModalLoop = 3,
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
            _ => Self::EventDispatch,
        }
    }

    /// 返回当前阶段是否纳入卡死超时监控（`IdleSleep` 与 `ModalLoop` 恒返回 `false`）。
    #[must_use]
    pub const fn is_stall_monitored(self) -> bool {
        matches!(self, Self::EventDispatch | Self::Rendering)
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
fn monotonic_now_ms() -> u64 {
    let epoch = PROCESS_EPOCH.get_or_init(Instant::now);
    let elapsed = Instant::now().saturating_duration_since(*epoch).as_millis();
    u64::try_from(elapsed).unwrap_or(u64::MAX)
}

/// 无锁主线程心跳探针。
///
/// 内部仅使用 `AtomicU8` 与 `AtomicU64`，主线程写入路径零锁、零分配；
/// 看门狗线程可通过 [`Self::snapshot`]、[`Self::is_stalled_at`] 或 [`Self::is_stalled`]
/// 安全采样当前主循环状态。
#[derive(Debug)]
pub struct MainLoopHeartbeat {
    phase: AtomicU8,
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

    /// 创建一个新的主线程心跳探针（初始阶段为 [`MainLoopPhase::IdleSleep`]，时间戳与序号均为 `0`）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: AtomicU8::new(MainLoopPhase::IdleSleep.as_u8()),
            entered_at_ms: AtomicU64::new(0),
            seq: AtomicU64::new(0),
        }
    }

    /// 使用当前单调时钟记录主循环进入指定阶段，并原子递增单调序号。
    pub fn set_phase(&self, phase: MainLoopPhase) {
        self.set_phase_at(phase, monotonic_now_ms());
    }

    /// 使用调用方显式提供的单调毫秒时间戳记录主循环阶段切换（便于纯逻辑确定性测试）。
    pub fn set_phase_at(&self, phase: MainLoopPhase, now_ms: u64) {
        self.entered_at_ms.store(now_ms, Ordering::Relaxed);
        self.phase.store(phase.as_u8(), Ordering::Release);
        self.seq.fetch_add(1, Ordering::AcqRel);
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
    /// 防止零功耗空闲休眠或操作系统模态拖拽缩放触发误报。
    #[must_use]
    pub fn is_stalled_at(&self, now_ms: u64, threshold_ms: u64) -> bool {
        let snap = self.snapshot();
        match snap.phase {
            MainLoopPhase::IdleSleep | MainLoopPhase::ModalLoop => false,
            MainLoopPhase::EventDispatch | MainLoopPhase::Rendering => {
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

#[cfg(test)]
mod tests {
    use super::{MainLoopHeartbeat, MainLoopHeartbeatSnapshot, MainLoopPhase};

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
}
