//! 运行时级输入框光标闪烁控制器。
//!
//! 特点：
//! - 完全由虚拟单调毫秒时钟 `now_ms: u64` 驱动，不直接调用 `Instant::now()`，
//!   在无头测试与桌面宿主中行为完全一致；
//! - 仅在存在聚焦、可编辑、无选区、无 IME 预编辑且窗口聚焦的输入目标时启用定时唤醒，
//!   在失焦、全选、只读、禁用或 `period_ms == 0` 时返回 `None` 实现零空转；
//! - 当活动目标、光标位置、文本长度、选区状态、预编辑状态或即时用户输入发生变化时，
//!   自动将闪烁相位归零至常亮半周期，保证键入与移动光标期间光标持续清晰可见。

use std::time::Duration;
use unbound_widgets::{DEFAULT_CARET_BLINK_MS, caret_blink_visible};

/// 单帧中上报给闪烁控制器的活跃输入目标快照。
#[derive(Clone, Copy, Debug)]
pub(crate) struct CaretBlinkSnapshot {
    /// 活跃输入目标的节点键（同控件内多输入框可通过异或盐值区分）。
    pub(crate) target: u64,
    /// 当前光标字节偏移或位置键。
    pub(crate) cursor: usize,
    /// 当前是否存在非空选区。
    pub(crate) selection_is_some: bool,
    /// 当前文本缓冲区字节长度。
    pub(crate) text_len: usize,
    /// 当前是否处于 IME 组合预编辑态。
    pub(crate) preedit_is_some: bool,
    /// 当前输入目标是否可编辑（非禁用且非只读）。
    pub(crate) editable: bool,
}

/// 将当前活动输入框的编辑快照混合为确定性 64 位签名，用于检测光标/文本/选区变化。
#[must_use]
const fn compute_signature(snapshot: CaretBlinkSnapshot) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let prime = 0x0000_0100_0000_01b3_u64;

    hash ^= snapshot.cursor as u64;
    hash = hash.wrapping_mul(prime);
    hash ^= snapshot.text_len as u64;
    hash = hash.wrapping_mul(prime);
    let flags = (snapshot.selection_is_some as u64)
        | ((snapshot.preedit_is_some as u64) << 1)
        | ((snapshot.editable as u64) << 2);
    hash ^= flags;
    hash.wrapping_mul(prime)
}

/// 运行时级单焦点光标闪烁状态机。
#[derive(Clone, Debug)]
pub(crate) struct CaretBlinkController {
    /// 当前活跃输入目标的节点键。
    active_target: Option<u64>,
    /// 上一帧记录的活动目标编辑签名（光标、选区、文本长度、预编辑与可编辑态）。
    last_signature: u64,
    /// 当前闪烁相位基准时刻（毫秒），每次焦点/内容变化或交互重置为 `now_ms`。
    epoch_ms: u64,
    /// 最近一次对外渲染或轮询观测到的光标可见相位。
    last_visible: bool,
    /// 闪烁半周期（毫秒）；`0` 表示常亮不闪烁。
    period_ms: u64,
    /// 当前是否需要按半周期定时唤醒。
    should_blink: bool,
    /// 本帧图元发射阶段是否上报了活跃输入目标。
    frame_reported: bool,
}

impl Default for CaretBlinkController {
    fn default() -> Self {
        Self::new()
    }
}

impl CaretBlinkController {
    /// 创建默认 530ms 半周期的光标闪烁控制器。
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            active_target: None,
            last_signature: 0,
            epoch_ms: 0,
            last_visible: true,
            period_ms: DEFAULT_CARET_BLINK_MS,
            should_blink: false,
            frame_reported: false,
        }
    }

    /// 帧构建/图元发射开始前重置本帧上报标记。
    pub(crate) fn begin_frame(&mut self) {
        self.frame_reported = false;
    }

    /// 上报本帧中处于聚焦/编辑态的文本输入控件，并返回该控件本帧应使用的光标闪烁可见性。
    pub(crate) fn report_active(
        &mut self,
        snapshot: CaretBlinkSnapshot,
        window_focused: bool,
        now_ms: u64,
    ) -> bool {
        let signature = compute_signature(snapshot);
        self.frame_reported = true;
        if self.active_target != Some(snapshot.target) || self.last_signature != signature {
            self.active_target = Some(snapshot.target);
            self.last_signature = signature;
            self.epoch_ms = now_ms;
            self.last_visible = true;
        }
        self.should_blink = snapshot.editable
            && !snapshot.selection_is_some
            && !snapshot.preedit_is_some
            && window_focused;
        if !window_focused {
            self.last_visible = false;
            return false;
        }
        let visible = self.is_visible(now_ms);
        self.last_visible = visible;
        visible
    }

    /// 帧图元发射结束后收尾：若本帧无活跃输入目标或窗口失焦，则关闭定时唤醒。
    pub(crate) fn end_frame(&mut self, window_focused: bool) {
        if !self.frame_reported || !window_focused {
            self.should_blink = false;
            if !self.frame_reported {
                self.active_target = None;
                self.last_signature = 0;
                self.last_visible = true;
            }
        }
    }

    /// 收到即时用户输入（按键按下、文本输入、IME 或指针按下）时将闪烁相位归零常亮。
    ///
    /// 若重置前光标正处于熄灭半周期则返回 `true`，提示调用方立即触发重绘。
    pub(crate) fn reset(&mut self, now_ms: u64) -> bool {
        if !self.should_blink {
            return false;
        }
        self.epoch_ms = now_ms;
        let was_hidden = !self.last_visible;
        self.last_visible = true;
        was_hidden
    }

    /// 同步窗口激活态变化：失焦立即停表，重新聚焦时重置相位基准。
    pub(crate) fn on_window_focus_changed(&mut self, focused: bool, now_ms: u64) {
        if !focused {
            self.should_blink = false;
            self.last_visible = false;
        } else {
            self.epoch_ms = now_ms;
            self.last_visible = true;
        }
    }

    /// 设置光标闪烁半周期（毫秒；`0` 表示常亮不闪烁）。
    ///
    /// 若半周期发生变更且需要刷新画面则返回 `true`。
    pub(crate) fn set_period_ms(&mut self, period_ms: u64, now_ms: u64) -> bool {
        if self.period_ms == period_ms {
            return false;
        }
        self.period_ms = period_ms;
        self.epoch_ms = now_ms;
        let was_hidden = !self.last_visible;
        self.last_visible = true;
        was_hidden || self.should_blink
    }

    /// 返回当前配置的闪烁半周期（毫秒）。
    #[must_use]
    pub(crate) const fn period_ms(&self) -> u64 {
        self.period_ms
    }

    /// 计算给定时刻 `now_ms` 的光标闪烁可见性。
    #[must_use]
    pub(crate) const fn is_visible(&self, now_ms: u64) -> bool {
        if !self.should_blink {
            return true;
        }
        caret_blink_visible(now_ms, self.epoch_ms, self.period_ms)
    }

    /// 轮询闪烁相位翻转：仅当处于闪烁态且相位跨过半周期边界时返回 `true`。
    pub(crate) fn poll(&mut self, now_ms: u64) -> bool {
        if !self.should_blink || self.period_ms == 0 {
            return false;
        }
        let visible = self.is_visible(now_ms);
        if visible != self.last_visible {
            self.last_visible = visible;
            true
        } else {
            false
        }
    }

    /// 计算距离下一次光标相位翻转的剩余时长；无需闪烁时返回 `None`。
    #[must_use]
    pub(crate) fn next_wake_in(&self, now_ms: u64) -> Option<Duration> {
        if !self.should_blink || self.period_ms == 0 {
            return None;
        }
        let elapsed = now_ms.saturating_sub(self.epoch_ms);
        let remaining = self.period_ms - (elapsed % self.period_ms);
        Some(Duration::from_millis(remaining))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(target: u64, cursor: usize, selection: bool, editable: bool) -> CaretBlinkSnapshot {
        CaretBlinkSnapshot {
            target,
            cursor,
            selection_is_some: selection,
            text_len: cursor,
            preedit_is_some: false,
            editable,
        }
    }

    #[test]
    fn blink_phase_toggles_and_schedules_exact_half_period() {
        let mut ctrl = CaretBlinkController::new();
        assert_eq!(ctrl.period_ms(), DEFAULT_CARET_BLINK_MS);
        assert_eq!(ctrl.next_wake_in(0), None);

        ctrl.begin_frame();
        assert!(ctrl.report_active(snap(42, 0, false, true), true, 0));
        ctrl.end_frame(true);
        assert_eq!(
            ctrl.next_wake_in(0),
            Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
        );
        assert!(!ctrl.poll(529));
        assert_eq!(ctrl.next_wake_in(529), Some(Duration::from_millis(1)));

        assert!(ctrl.poll(530));
        assert!(!ctrl.is_visible(530));
        assert_eq!(
            ctrl.next_wake_in(530),
            Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
        );

        assert!(ctrl.poll(1060));
        assert!(ctrl.is_visible(1060));
    }

    #[test]
    fn interaction_reset_restores_solid_phase_and_reschedules() {
        let mut ctrl = CaretBlinkController::new();
        ctrl.begin_frame();
        assert!(ctrl.report_active(snap(1, 3, false, true), true, 0));
        ctrl.end_frame(true);

        assert!(ctrl.poll(530));
        assert!(!ctrl.is_visible(530));

        assert!(ctrl.reset(600));
        assert!(ctrl.is_visible(600));
        assert_eq!(
            ctrl.next_wake_in(600),
            Some(Duration::from_millis(DEFAULT_CARET_BLINK_MS))
        );
    }

    #[test]
    fn selection_unfocused_and_zero_period_disable_wakeups() {
        let mut ctrl = CaretBlinkController::new();
        ctrl.begin_frame();
        assert!(ctrl.report_active(snap(1, 3, true, true), true, 0));
        ctrl.end_frame(true);
        assert_eq!(ctrl.next_wake_in(0), None);

        ctrl.begin_frame();
        assert!(!ctrl.report_active(snap(1, 3, false, true), false, 0));
        ctrl.end_frame(false);
        assert_eq!(ctrl.next_wake_in(0), None);

        ctrl.begin_frame();
        assert!(ctrl.report_active(snap(1, 3, false, true), true, 0));
        ctrl.end_frame(true);
        assert!(ctrl.set_period_ms(0, 100));
        assert!(ctrl.is_visible(10_000));
        assert_eq!(ctrl.next_wake_in(10_000), None);
    }
}
