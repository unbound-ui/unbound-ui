//! 通用窗口内容护盾状态机与多缓冲清零门控（`Cloak-Before-Reveal` / `SwapchainFlushOnShield`）。
//!
//! 本模块保持严格业务中立，仅定义通用窗口护盾状态流转、非最小化多缓冲强制清零门控与极端渲染失败的
//! 纯主题色清屏兜底决策，供单窗运行器（`window_runner`）与多窗协调器（`multi_window`）共享复用。
//! 未启用内容护盾的普通窗口默认全 `false`，不触发任何 `DWMWA_CLOAK` 调用，零额外帧延迟。

use std::time::{Duration, Instant};

pub use unbound_platform::{
    IconicPlaceholderEmblem, IconicPlaceholderSpec, WindowContentShieldPolicy,
};

/// 护盾激活态 `CloakBeforeReveal` 极端渲染失败/零尺寸兜底超时上限（毫秒）。
///
/// 护盾激活时严禁通过普通 `fallback_reveal` 放行未重绘脏帧；仅在超过此时限或遇到不可恢复渲染错误时，
/// 才授权宿主先向交换链提交一帧纯主题色 `ClearColor` 清屏帧覆写历史缓冲，随后再解除 Cloak 显现。
pub const DEFAULT_SHIELD_REVEAL_TIMEOUT_MS: u64 = 160;

/// 净帧最小化（`MinimizeAfterCleanPresent`）默认兜底超时上限（毫秒），与 `HideAfterCleanPresent` 对称。
pub const DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS: u64 = 80;

/// 护盾恢复时的交换链多缓冲清零门控模式（`SwapchainFlushOnShield`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SwapchainFlushMode {
    /// 未启用护盾清零门控（普通窗口默认零开销路径）。
    #[default]
    None,
    /// 隐藏或最小化恢复路径：在解除 Cloak 前至少完成 1 帧干净画面 `present`。
    SingleCleanPresent,
    /// 非最小化护盾恢复路径（锁屏、休眠、后台/遮挡切回）：
    /// 必须完成一次交换链重建（`swapchain_dirty = true`）并在新交换链上提交至少 1 帧干净画面，
    /// 或连续完成 `required_clean_presents`（`>= Surface::image_count()`）帧干净 `present` 后，
    /// 才允许解除 Cloak，物理保证二缓冲/三缓冲历史像素永不回显。
    RecreateOrFlushAllBuffers {
        /// 未发生交换链重建时所需的连续干净 `present` 帧数（至少为 `Surface::image_count().max(2)`）。
        required_clean_presents: u32,
        /// 本次护盾恢复周期内已完成的连续干净 `present` 帧数。
        completed_clean_presents: u32,
    },
}

/// 护盾显现路径遇到帧跳过、零尺寸、呈现失败或超时时的兜底裁决。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShieldRevealFallbackOutcome {
    /// 普通未启用护盾窗口：走原有 `DeferredRevealState::fallback_reveal` 立即显窗路径。
    ImmediateReveal,
    /// 护盾激活且尚未超时：严禁放行未重绘脏帧，继续保持 Cloak 隐身并高优先级重绘。
    WaitForCleanPresent,
    /// 护盾激活但已达极端兜底超时或不可恢复渲染失败：先提交 1 帧纯主题色 `ClearColor` 清屏帧，再解除 Cloak。
    SubmitClearColorThenUncloak,
}

/// 每窗通用内容护盾与 `CloakBeforeReveal` 状态机。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowContentShieldState {
    policy: WindowContentShieldPolicy,
    active: bool,
    iconic_spec: IconicPlaceholderSpec,
    cloaked: bool,
    needs_clean_present_before_uncloak: bool,
    pending_swapchain_flush: SwapchainFlushMode,
    swapchain_recreated_since_arm: bool,
    reveal_deadline: Option<Instant>,
}

impl Default for WindowContentShieldState {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowContentShieldState {
    /// 创建默认关闭态的内容护盾状态机（普通窗口零 Cloak、零额外开销）。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            policy: WindowContentShieldPolicy::disabled(),
            active: false,
            iconic_spec: IconicPlaceholderSpec::new(
                [28, 28, 32, 255],
                [184, 188, 196, 255],
                IconicPlaceholderEmblem::ShieldOutline,
            ),
            cloaked: false,
            needs_clean_present_before_uncloak: false,
            pending_swapchain_flush: SwapchainFlushMode::None,
            swapchain_recreated_since_arm: false,
            reveal_deadline: None,
        }
    }

    /// 返回当前生效的自动内容护盾触发策略。
    #[must_use]
    pub const fn policy(&self) -> WindowContentShieldPolicy {
        self.policy
    }

    /// 更新自动内容护盾触发策略。
    pub fn set_policy(&mut self, policy: WindowContentShieldPolicy) {
        self.policy = policy;
    }

    /// 返回内容护盾当前是否处于激活态。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// 切换内容护盾激活态，返回激活态是否发生变化。
    pub fn set_active(&mut self, active: bool) -> bool {
        let changed = self.active != active;
        self.active = active;
        changed
    }

    /// 返回当前配置的 Iconic 占位缩略图外观规格。
    #[must_use]
    pub const fn iconic_spec(&self) -> IconicPlaceholderSpec {
        self.iconic_spec
    }

    /// 更新 Iconic 占位缩略图外观规格。
    pub fn set_iconic_spec(&mut self, spec: IconicPlaceholderSpec) {
        self.iconic_spec = spec;
    }

    /// 返回状态机当前是否认为原生窗口处于 `DWMWA_CLOAK = TRUE` 隐身态。
    #[must_use]
    pub const fn is_cloaked(&self) -> bool {
        self.cloaked
    }

    /// 同步原生窗口的 Cloak 状态记录。
    pub fn set_cloaked(&mut self, cloaked: bool) {
        self.cloaked = cloaked;
    }

    /// 返回解除 Cloak 前是否必须先完成干净帧呈像。
    #[must_use]
    pub const fn needs_clean_present_before_uncloak(&self) -> bool {
        self.needs_clean_present_before_uncloak
    }

    /// 显式置位或清除「解除 Cloak 前必须先完成干净帧呈像」标记。
    pub fn set_needs_clean_present_before_uncloak(&mut self, needs: bool) {
        self.needs_clean_present_before_uncloak = needs;
        if needs && self.pending_swapchain_flush == SwapchainFlushMode::None {
            self.pending_swapchain_flush = SwapchainFlushMode::SingleCleanPresent;
        }
    }

    /// 返回当前是否启用了任一护盾能力（激活、策略开启、待净帧或处于 Cloak 态）。
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.active
            || self.policy.is_any_enabled()
            || self.needs_clean_present_before_uncloak
            || self.cloaked
    }

    /// 返回本次显窗/恢复是否必须走 `CloakBeforeReveal` 门控。
    ///
    /// 未启用护盾且未曾被同步 Cloak 的普通窗口恒返回 `false`，保证零 Cloak 与零额外帧延迟。
    #[must_use]
    pub const fn requires_cloak_before_reveal(&self) -> bool {
        self.active || self.needs_clean_present_before_uncloak || self.cloaked
    }

    /// 返回当前是否处于护盾显现净帧等待或交换链多缓冲冲刷周期，需要高优先级重绘通道绕过 `pacer.is_suspended()`。
    ///
    /// 仅在真正进入 `CloakBeforeReveal` 显现流程（`reveal_deadline.is_some()`）时返回 `true`，
    /// 确保最小化、隐藏、锁屏或后台遮挡静默态维持 0-FPS 休眠，不触发事件循环空转。
    #[must_use]
    pub const fn requires_high_priority_redraw(&self) -> bool {
        self.reveal_deadline.is_some()
    }

    /// 返回当前的交换链多缓冲清零门控模式。
    #[must_use]
    pub const fn pending_flush_mode(&self) -> SwapchainFlushMode {
        self.pending_swapchain_flush
    }

    /// 返回是否需要在恢复首帧强制标记 `swapchain_dirty = true` 重建交换链。
    #[must_use]
    pub const fn needs_swapchain_recreate(&self) -> bool {
        matches!(
            self.pending_swapchain_flush,
            SwapchainFlushMode::RecreateOrFlushAllBuffers { .. }
        ) && !self.swapchain_recreated_since_arm
    }

    /// 返回当前护盾显现极端兜底超时截止时间（未挂起时为 `None`）。
    #[must_use]
    pub const fn reveal_deadline(&self) -> Option<Instant> {
        self.reveal_deadline
    }

    /// 挂起单帧干净呈像门控（不会降级已挂起的非最小化多缓冲冲刷门控）。
    pub fn arm_single_clean_present(&mut self) {
        self.needs_clean_present_before_uncloak = true;
        if self.pending_swapchain_flush == SwapchainFlushMode::None {
            self.pending_swapchain_flush = SwapchainFlushMode::SingleCleanPresent;
        }
    }

    /// 挂起非最小化多缓冲强制清零门控（`SwapchainFlushOnShield`）。
    ///
    /// 适用于锁屏、电源休眠、后台/遮挡切换期间激活护盾等未经历 `0x0` 最小化的场景，
    /// 强制要求先重建交换链或在现有交换链上连续完成满 `swapchain_image_count.max(2)` 帧干净 `present`。
    pub fn arm_non_minimized_flush(&mut self, swapchain_image_count: u32) {
        let required = swapchain_image_count.max(2);
        self.needs_clean_present_before_uncloak = true;
        self.swapchain_recreated_since_arm = false;
        self.pending_swapchain_flush = match self.pending_swapchain_flush {
            SwapchainFlushMode::RecreateOrFlushAllBuffers {
                required_clean_presents,
                ..
            } => SwapchainFlushMode::RecreateOrFlushAllBuffers {
                required_clean_presents: required_clean_presents.max(required),
                completed_clean_presents: 0,
            },
            SwapchainFlushMode::None | SwapchainFlushMode::SingleCleanPresent => {
                SwapchainFlushMode::RecreateOrFlushAllBuffers {
                    required_clean_presents: required,
                    completed_clean_presents: 0,
                }
            }
        };
    }

    /// 同步瞬隐路径（`HideAfterImmediateCloak`）：立即置位 Cloak 与净帧门控，不等待 80ms 渲染。
    pub fn on_immediate_cloak_hide(&mut self) {
        self.cloaked = true;
        self.needs_clean_present_before_uncloak = true;
        self.reveal_deadline = None;
        self.arm_single_clean_present();
    }

    /// 挂起 `CloakBeforeReveal` 隐身显现周期（使用默认兜底超时）。
    pub fn arm_cloak_before_reveal(
        &mut self,
        now: Instant,
        swapchain_image_count: u32,
        non_minimized_recovery: bool,
    ) {
        self.arm_cloak_before_reveal_with_timeout(
            now,
            Duration::from_millis(DEFAULT_SHIELD_REVEAL_TIMEOUT_MS),
            swapchain_image_count,
            non_minimized_recovery,
        );
    }

    /// 以显式超时上限挂起 `CloakBeforeReveal` 隐身显现周期；重复挂起不会向后推迟既有截止时间。
    pub fn arm_cloak_before_reveal_with_timeout(
        &mut self,
        now: Instant,
        timeout: Duration,
        swapchain_image_count: u32,
        non_minimized_recovery: bool,
    ) {
        self.cloaked = true;
        self.needs_clean_present_before_uncloak = true;
        if non_minimized_recovery {
            self.arm_non_minimized_flush(swapchain_image_count);
        } else {
            self.arm_single_clean_present();
        }
        let next_deadline = now + timeout;
        self.reveal_deadline = Some(match self.reveal_deadline {
            Some(existing) => existing.min(next_deadline),
            None => next_deadline,
        });
    }

    /// 记录本周期内交换链已完成一次重建。
    pub fn note_swapchain_recreated(&mut self) {
        self.swapchain_recreated_since_arm = true;
    }

    /// 当一帧干净画面成功 `present` 后推进清零门控；返回 `true` 表示所有历史缓冲已清零，允许解除 Cloak。
    #[must_use]
    pub fn on_clean_frame_presented(&mut self, swapchain_recreated_this_frame: bool) -> bool {
        if swapchain_recreated_this_frame {
            self.swapchain_recreated_since_arm = true;
        }
        let satisfied = match &mut self.pending_swapchain_flush {
            SwapchainFlushMode::None => true,
            SwapchainFlushMode::SingleCleanPresent => true,
            SwapchainFlushMode::RecreateOrFlushAllBuffers {
                required_clean_presents,
                completed_clean_presents,
            } => {
                *completed_clean_presents = completed_clean_presents.saturating_add(1);
                self.swapchain_recreated_since_arm
                    || *completed_clean_presents >= *required_clean_presents
            }
        };
        if satisfied {
            self.pending_swapchain_flush = SwapchainFlushMode::None;
            self.swapchain_recreated_since_arm = false;
            self.needs_clean_present_before_uncloak = false;
            self.reveal_deadline = None;
            self.cloaked = false;
        }
        satisfied
    }

    /// 在帧跳过、零尺寸、交换链失配或渲染/呈现失败时评估护盾兜底策略。
    ///
    /// 护盾激活态下绝不返回 [`ShieldRevealFallbackOutcome::ImmediateReveal`]：
    /// 未超时前返回 `WaitForCleanPresent` 拒绝放行脏帧；达到超时或不可恢复渲染错误时返回
    /// `SubmitClearColorThenUncloak`，要求宿主先提交纯主题色清屏帧再解除 Cloak。
    #[must_use]
    pub fn evaluate_fallback(
        &self,
        now: Instant,
        unrecoverable_error: bool,
    ) -> ShieldRevealFallbackOutcome {
        if !self.requires_cloak_before_reveal() {
            return ShieldRevealFallbackOutcome::ImmediateReveal;
        }
        if unrecoverable_error || self.reveal_deadline.is_some_and(|deadline| now >= deadline) {
            ShieldRevealFallbackOutcome::SubmitClearColorThenUncloak
        } else {
            ShieldRevealFallbackOutcome::WaitForCleanPresent
        }
    }

    /// 极端兜底提交纯主题色 `ClearColor` 清屏帧后，复位护盾显现等待态并解除 Cloak 标记。
    pub fn on_clear_color_fallback_presented(&mut self) {
        self.pending_swapchain_flush = SwapchainFlushMode::None;
        self.swapchain_recreated_since_arm = false;
        self.needs_clean_present_before_uncloak = false;
        self.reveal_deadline = None;
        self.cloaked = false;
    }

    /// 取消当前挂起的 `CloakBeforeReveal` 超时等待（例如等待期间窗口再次被隐藏）。
    pub fn cancel_pending_reveal(&mut self) {
        self.reveal_deadline = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_window_has_zero_cloak_and_immediate_fallback() {
        let state = WindowContentShieldState::new();
        assert!(!state.is_active());
        assert!(!state.is_enabled());
        assert!(!state.requires_cloak_before_reveal());
        assert!(!state.requires_high_priority_redraw());
        assert!(!state.needs_swapchain_recreate());
        assert_eq!(
            state.evaluate_fallback(Instant::now(), false),
            ShieldRevealFallbackOutcome::ImmediateReveal
        );
    }

    #[test]
    fn shielded_reveal_blocks_dirty_fallback_until_timeout_then_requires_clear_color() {
        let mut state = WindowContentShieldState::new();
        let t0 = Instant::now();
        assert!(state.set_active(true));
        state.arm_cloak_before_reveal_with_timeout(t0, Duration::from_millis(100), 2, false);

        assert!(state.is_cloaked());
        assert!(state.requires_cloak_before_reveal());
        assert!(state.requires_high_priority_redraw());
        assert_eq!(
            state.pending_flush_mode(),
            SwapchainFlushMode::SingleCleanPresent
        );

        // 超时前严禁放行未重绘脏帧。
        assert_eq!(
            state.evaluate_fallback(t0 + Duration::from_millis(50), false),
            ShieldRevealFallbackOutcome::WaitForCleanPresent
        );
        // 超时后仅授权先提交纯色 ClearColor 清屏帧再 uncloak。
        assert_eq!(
            state.evaluate_fallback(t0 + Duration::from_millis(100), false),
            ShieldRevealFallbackOutcome::SubmitClearColorThenUncloak
        );
        // 不可恢复渲染错误同样走纯色清屏帧兜底。
        assert_eq!(
            state.evaluate_fallback(t0 + Duration::from_millis(10), true),
            ShieldRevealFallbackOutcome::SubmitClearColorThenUncloak
        );

        state.on_clear_color_fallback_presented();
        assert!(!state.is_cloaked());
        assert!(!state.needs_clean_present_before_uncloak());
        assert_eq!(state.pending_flush_mode(), SwapchainFlushMode::None);
        assert!(state.reveal_deadline().is_none());
    }

    #[test]
    fn non_minimized_flush_requires_recreate_or_full_swapchain_image_count_presents() {
        let mut state = WindowContentShieldState::new();
        let t0 = Instant::now();
        state.set_active(true);

        // 路径 A：未重建交换链时，三缓冲（MAILBOX image_count = 3）必须连续完成 3 帧干净 present 才可 uncloak。
        state.arm_cloak_before_reveal(t0, 3, true);
        assert!(state.needs_swapchain_recreate());
        assert!(!state.on_clean_frame_presented(false));
        assert!(state.is_cloaked());
        assert!(!state.on_clean_frame_presented(false));
        assert!(state.is_cloaked());
        assert!(state.on_clean_frame_presented(false));
        assert!(!state.is_cloaked());
        assert!(!state.needs_clean_present_before_uncloak());
        assert_eq!(state.pending_flush_mode(), SwapchainFlushMode::None);

        // 路径 B：本帧已完成交换链重建时，提交 1 帧干净画面即可满足多缓冲清零并 uncloak。
        state.arm_cloak_before_reveal(t0, 3, true);
        assert!(state.needs_swapchain_recreate());
        assert!(state.on_clean_frame_presented(true));
        assert!(!state.is_cloaked());
        assert!(!state.needs_swapchain_recreate());
    }

    #[test]
    fn immediate_cloak_hide_preserves_non_minimized_flush_requirement() {
        let mut state = WindowContentShieldState::new();
        state.arm_non_minimized_flush(3);
        state.on_immediate_cloak_hide();
        assert!(state.is_cloaked());
        assert!(state.needs_clean_present_before_uncloak());
        assert_eq!(
            state.pending_flush_mode(),
            SwapchainFlushMode::RecreateOrFlushAllBuffers {
                required_clean_presents: 3,
                completed_clean_presents: 0,
            }
        );
    }
    #[test]
    fn dormant_cloaked_states_do_not_require_high_priority_redraw() {
        let mut state = WindowContentShieldState::new();
        state.set_active(true);

        state.on_immediate_cloak_hide();
        assert!(state.is_cloaked());
        assert!(state.needs_clean_present_before_uncloak());
        assert!(
            !state.requires_high_priority_redraw(),
            "hidden cloaked window must remain 0-FPS idle until reveal is armed"
        );

        state.set_cloaked(true);
        state.arm_non_minimized_flush(3);
        assert!(
            !state.requires_high_priority_redraw(),
            "locked/minimized cloaked window must remain 0-FPS idle until reveal is armed"
        );

        state.set_cloaked(true);
        state.arm_single_clean_present();
        assert!(
            !state.requires_high_priority_redraw(),
            "obscured shielded window must remain 0-FPS idle until unoccluded/revealed"
        );

        state.arm_cloak_before_reveal(Instant::now(), 3, true);
        assert!(state.requires_high_priority_redraw());
    }
}
