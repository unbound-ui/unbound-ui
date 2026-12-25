//! 确定性 IME 组合输入（Composition）状态机。
//!
//! 统一收敛平台输入法事件（开始、预编辑更新、提交、取消）与焦点/窗口失活生命周期，
//! 重点防御以下薄弱边界：
//! * **空预编辑（empty preedit）**：空预编辑在空闲态下幂等忽略，在组合态下立即清态退回空闲，绝不滞留空组合态；
//! * **未开始即收到更新/提交/取消**：空闲态收到 `Cancel` 或空更新/空提交保持幂等无副作用，
//!   窗口失活或禁用 IME（如密码框）时拒绝进入组合态；
//! * **组合中途焦点切换、窗口失焦或 IME 禁用**：按 [`ImeCompositionInterruptPolicy`] 对旧目标执行
//!   确定性的强制提交（`CommitPreedit`）或强制取消（`Cancel`），并彻底清空预编辑缓存，防止残留脏组合态；
//! * **UTF-8 光标边界清洗**：所有预编辑字节偏移均裁剪并向下对齐到合法 UTF-8 字符边界，杜绝切片越界 panic。

#![forbid(unsafe_op_in_unsafe_fn)]

use serde::{Deserialize, Serialize};

/// 组合中途遭遇焦点切换、窗口失焦或 IME 禁用时的中断清理策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImeCompositionInterruptPolicy {
    /// 强制取消当前组合态并丢弃未提交预编辑文本（默认策略）。
    #[default]
    Cancel,
    /// 将当前非空预编辑文本强制提交给原目标后再清空组合态；若预编辑为空则按取消收口。
    CommitPreedit,
}

/// 经过 UTF-8 边界清洗的预编辑快照。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ImePreedit {
    /// 当前预编辑文本。
    pub text: String,
    /// 预编辑内光标或选区字节范围 `(start, end)`，保证 `start <= end <= text.len()`
    /// 且两端均落在合法 UTF-8 字符边界上。
    pub cursor: Option<(usize, usize)>,
}

impl ImePreedit {
    /// 构造并清洗预编辑快照，确保字节偏移始终合法且有序。
    #[must_use]
    pub fn new(text: impl Into<String>, cursor: Option<(usize, usize)>) -> Self {
        let text = text.into();
        let cursor = cursor.map(|(a, b)| sanitize_cursor_range(&text, a, b));
        Self { text, cursor }
    }

    /// 预编辑文本是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

/// IME 组合状态机的当前阶段。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImeCompositionPhase {
    /// 空闲态：无活跃预编辑组合。
    #[default]
    Idle,
    /// 组合态：处于活跃 IME 组合会话中。
    Composing,
}

/// 送入 [`ImeCompositionState`] 的规范化输入事件。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImeInputEvent {
    /// 平台显式通知开始组合。
    Start,
    /// 平台更新预编辑文本与可选光标/选区字节偏移。
    Preedit {
        text: String,
        cursor: Option<(usize, usize)>,
    },
    /// 平台提交最终组合文本。
    Commit(String),
    /// 平台或宿主显式取消当前组合。
    Cancel,
    /// 逻辑焦点目标或当前目标的 IME 许可状态发生变化。
    FocusChanged {
        new_target: Option<u64>,
        ime_allowed: bool,
    },
    /// 宿主窗口激活态发生变化（`false` 表示窗口失焦）。
    WindowFocusChanged { active: bool },
    /// 平台 IME 被禁用。
    Disabled,
}

/// 状态机处理单条 [`ImeInputEvent`] 后产出的确定性动作。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ImeCompositionAction {
    /// 无状态变更的幂等空操作。
    Noop,
    /// 显式进入组合会话（尚无非空预编辑文本）。
    Started { target: Option<u64> },
    /// 活跃非空预编辑文本已更新。
    Updated {
        target: Option<u64>,
        preedit: ImePreedit,
    },
    /// 文本已提交且状态机已恢复空闲。
    Committed {
        target: Option<u64>,
        text: String,
        /// `true` 表示因焦点切换、窗口失焦或 IME 禁用触发的强制提交。
        forced: bool,
    },
    /// 组合已取消且状态机已恢复空闲。
    Cancelled {
        target: Option<u64>,
        discarded_text: String,
        /// `true` 表示因焦点切换、窗口失焦或 IME 禁用触发的强制取消。
        forced: bool,
    },
}

/// 确定性 IME 组合输入状态机。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImeCompositionState {
    phase: ImeCompositionPhase,
    active_target: Option<u64>,
    window_active: bool,
    ime_allowed: bool,
    preedit: Option<ImePreedit>,
    interrupt_policy: ImeCompositionInterruptPolicy,
}

impl Default for ImeCompositionState {
    fn default() -> Self {
        Self::new()
    }
}

impl ImeCompositionState {
    /// 创建默认配置（窗口激活、允许 IME、中断策略为 `Cancel`）的空闲组合状态机。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: ImeCompositionPhase::Idle,
            active_target: None,
            window_active: true,
            ime_allowed: true,
            preedit: None,
            interrupt_policy: ImeCompositionInterruptPolicy::Cancel,
        }
    }

    /// 指定中断清理策略。
    #[must_use]
    pub const fn with_interrupt_policy(mut self, policy: ImeCompositionInterruptPolicy) -> Self {
        self.interrupt_policy = policy;
        self
    }

    /// 运行时更新中断清理策略。
    pub fn set_interrupt_policy(&mut self, policy: ImeCompositionInterruptPolicy) {
        self.interrupt_policy = policy;
    }

    /// 返回当前生效的中断清理策略。
    #[must_use]
    pub const fn interrupt_policy(&self) -> ImeCompositionInterruptPolicy {
        self.interrupt_policy
    }

    /// 返回当前组合阶段。
    #[must_use]
    pub const fn phase(&self) -> ImeCompositionPhase {
        self.phase
    }

    /// 当前是否处于组合会话中。
    #[must_use]
    pub const fn is_composing(&self) -> bool {
        matches!(self.phase, ImeCompositionPhase::Composing)
    }

    /// 当前是否存在非空活跃预编辑（可直接接入 `InputRoutingSnapshot::ime_preedit_active`）。
    #[must_use]
    pub fn is_preedit_active(&self) -> bool {
        self.preedit.as_ref().is_some_and(|p| !p.text.is_empty())
    }

    /// 返回当前活跃预编辑快照（空闲态下始终为 `None`）。
    #[must_use]
    pub fn preedit(&self) -> Option<&ImePreedit> {
        self.preedit.as_ref()
    }

    /// 返回当前绑定的焦点目标节点 ID。
    #[must_use]
    pub const fn active_target(&self) -> Option<u64> {
        self.active_target
    }

    /// 返回当前记录的窗口激活状态。
    #[must_use]
    pub const fn window_active(&self) -> bool {
        self.window_active
    }

    /// 返回当前焦点目标是否允许 IME。
    #[must_use]
    pub const fn ime_allowed(&self) -> bool {
        self.ime_allowed
    }

    /// 无条件强制重置为空闲态并清空预编辑缓存（保留窗口与目标元数据）。
    pub fn reset(&mut self) {
        self.phase = ImeCompositionPhase::Idle;
        self.preedit = None;
    }

    /// 推进单条 IME 或生命周期事件，返回确定性动作。
    pub fn apply(&mut self, event: ImeInputEvent) -> ImeCompositionAction {
        match event {
            ImeInputEvent::Start => self.handle_start(),
            ImeInputEvent::Preedit { text, cursor } => self.handle_preedit(text, cursor),
            ImeInputEvent::Commit(text) => self.handle_commit(text),
            ImeInputEvent::Cancel => self.handle_cancel(false),
            ImeInputEvent::FocusChanged {
                new_target,
                ime_allowed,
            } => self.handle_focus_changed(new_target, ime_allowed),
            ImeInputEvent::WindowFocusChanged { active } => {
                self.handle_window_focus_changed(active)
            }
            ImeInputEvent::Disabled => self.handle_disabled(),
        }
    }

    const fn can_accept_ime(&self) -> bool {
        self.window_active && self.ime_allowed
    }

    fn handle_start(&mut self) -> ImeCompositionAction {
        if !self.can_accept_ime() || self.is_composing() {
            return ImeCompositionAction::Noop;
        }
        self.phase = ImeCompositionPhase::Composing;
        self.preedit = None;
        ImeCompositionAction::Started {
            target: self.active_target,
        }
    }

    fn handle_preedit(
        &mut self,
        text: String,
        cursor: Option<(usize, usize)>,
    ) -> ImeCompositionAction {
        if text.is_empty() {
            // 空预编辑：空闲态下幂等忽略；组合态下立即退出并清理，防止残留空组合态。
            if !self.is_composing() {
                self.preedit = None;
                return ImeCompositionAction::Noop;
            }
            return self.handle_cancel(false);
        }

        if !self.can_accept_ime() {
            // 窗口失活或目标禁用 IME（如密码框）时拒绝进入脏组合态。
            self.phase = ImeCompositionPhase::Idle;
            self.preedit = None;
            return ImeCompositionAction::Noop;
        }

        let sanitized = ImePreedit::new(text, cursor);
        self.phase = ImeCompositionPhase::Composing;
        self.preedit = Some(sanitized.clone());
        ImeCompositionAction::Updated {
            target: self.active_target,
            preedit: sanitized,
        }
    }

    fn handle_commit(&mut self, text: String) -> ImeCompositionAction {
        let was_composing = self.is_composing();
        let discarded = self.preedit.take().map(|p| p.text).unwrap_or_default();
        self.phase = ImeCompositionPhase::Idle;

        if text.is_empty() {
            if was_composing {
                return ImeCompositionAction::Cancelled {
                    target: self.active_target,
                    discarded_text: discarded,
                    forced: false,
                };
            }
            return ImeCompositionAction::Noop;
        }

        if !self.can_accept_ime() && !was_composing {
            return ImeCompositionAction::Noop;
        }

        ImeCompositionAction::Committed {
            target: self.active_target,
            text,
            forced: false,
        }
    }

    fn handle_cancel(&mut self, forced: bool) -> ImeCompositionAction {
        if !self.is_composing() && self.preedit.is_none() {
            return ImeCompositionAction::Noop;
        }
        let discarded_text = self.preedit.take().map(|p| p.text).unwrap_or_default();
        self.phase = ImeCompositionPhase::Idle;
        ImeCompositionAction::Cancelled {
            target: self.active_target,
            discarded_text,
            forced,
        }
    }

    fn handle_focus_changed(
        &mut self,
        new_target: Option<u64>,
        ime_allowed: bool,
    ) -> ImeCompositionAction {
        let target_changed = new_target != self.active_target;
        let permission_revoked = !ime_allowed;

        let action = if (target_changed || permission_revoked) && self.is_composing() {
            self.interrupt_active_composition()
        } else {
            ImeCompositionAction::Noop
        };

        self.active_target = new_target;
        self.ime_allowed = ime_allowed;
        action
    }

    fn handle_window_focus_changed(&mut self, active: bool) -> ImeCompositionAction {
        self.window_active = active;
        if !active && self.is_composing() {
            return self.interrupt_active_composition();
        }
        ImeCompositionAction::Noop
    }

    fn handle_disabled(&mut self) -> ImeCompositionAction {
        self.ime_allowed = false;
        if self.is_composing() {
            return self.interrupt_active_composition();
        }
        self.preedit = None;
        ImeCompositionAction::Noop
    }

    fn interrupt_active_composition(&mut self) -> ImeCompositionAction {
        let old_target = self.active_target;
        let existing_text = self.preedit.take().map(|p| p.text).unwrap_or_default();
        self.phase = ImeCompositionPhase::Idle;

        match self.interrupt_policy {
            ImeCompositionInterruptPolicy::Cancel => ImeCompositionAction::Cancelled {
                target: old_target,
                discarded_text: existing_text,
                forced: true,
            },
            ImeCompositionInterruptPolicy::CommitPreedit => {
                if existing_text.is_empty() {
                    ImeCompositionAction::Cancelled {
                        target: old_target,
                        discarded_text: String::new(),
                        forced: true,
                    }
                } else {
                    ImeCompositionAction::Committed {
                        target: old_target,
                        text: existing_text,
                        forced: true,
                    }
                }
            }
        }
    }
}

/// 将任意字节范围 `(a, b)` 裁剪到 `text.len()`、规范化为 `start <= end`，
/// 并向下对齐到合法 UTF-8 字符边界。
fn sanitize_cursor_range(text: &str, a: usize, b: usize) -> (usize, usize) {
    let (raw_start, raw_end) = if a <= b { (a, b) } else { (b, a) };
    let start = floor_char_boundary_safe(text, raw_start.min(text.len()));
    let end = floor_char_boundary_safe(text, raw_end.min(text.len()));
    if start <= end {
        (start, end)
    } else {
        (end, start)
    }
}

fn floor_char_boundary_safe(text: &str, mut index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_update_commit_cancel_are_idempotent_and_safe() {
        let mut ime = ImeCompositionState::new();
        assert_eq!(ime.phase(), ImeCompositionPhase::Idle);
        assert!(!ime.is_composing());
        assert!(!ime.is_preedit_active());

        // 未开始即收到 Cancel / 空 Preedit / 空 Commit：全部幂等 Noop。
        assert_eq!(ime.apply(ImeInputEvent::Cancel), ImeCompositionAction::Noop);
        assert_eq!(
            ime.apply(ImeInputEvent::Preedit {
                text: String::new(),
                cursor: Some((0, 0)),
            }),
            ImeCompositionAction::Noop
        );
        assert_eq!(
            ime.apply(ImeInputEvent::Commit(String::new())),
            ImeCompositionAction::Noop
        );
        assert!(!ime.is_composing());
        assert!(ime.preedit().is_none());

        // 未显式 Start 但收到非空直接 Commit（如系统表情/单次提交）：正常提交并保持空闲态。
        assert_eq!(
            ime.apply(ImeInputEvent::Commit("\u{4F60}\u{597D}".to_owned())),
            ImeCompositionAction::Committed {
                target: None,
                text: "\u{4F60}\u{597D}".to_owned(),
                forced: false,
            }
        );
        assert!(!ime.is_composing());
        assert!(ime.preedit().is_none());
    }

    #[test]
    fn empty_preedit_clears_active_composition_without_dirty_state() {
        let mut ime = ImeCompositionState::new();
        ime.apply(ImeInputEvent::FocusChanged {
            new_target: Some(42),
            ime_allowed: true,
        });

        let updated = ime.apply(ImeInputEvent::Preedit {
            text: "zhong".to_owned(),
            cursor: Some((5, 5)),
        });
        assert!(matches!(updated, ImeCompositionAction::Updated { .. }));
        assert!(ime.is_composing());
        assert!(ime.is_preedit_active());

        // 空预编辑退出组合态并清理全部状态。
        let cleared = ime.apply(ImeInputEvent::Preedit {
            text: String::new(),
            cursor: None,
        });
        assert_eq!(
            cleared,
            ImeCompositionAction::Cancelled {
                target: Some(42),
                discarded_text: "zhong".to_owned(),
                forced: false,
            }
        );
        assert!(!ime.is_composing());
        assert!(!ime.is_preedit_active());
        assert!(ime.preedit().is_none());

        // 连续空预编辑幂等无副作用。
        assert_eq!(
            ime.apply(ImeInputEvent::Preedit {
                text: String::new(),
                cursor: None,
            }),
            ImeCompositionAction::Noop
        );
    }

    #[test]
    fn focus_switch_and_window_blur_flush_composition_per_policy() {
        // 1. 默认 Cancel 策略：焦点切换强制取消旧目标组合并切换到新目标。
        let mut cancel_ime = ImeCompositionState::new();
        cancel_ime.apply(ImeInputEvent::FocusChanged {
            new_target: Some(10),
            ime_allowed: true,
        });
        cancel_ime.apply(ImeInputEvent::Preedit {
            text: "nihao".to_owned(),
            cursor: Some((0, 5)),
        });
        let on_switch = cancel_ime.apply(ImeInputEvent::FocusChanged {
            new_target: Some(20),
            ime_allowed: true,
        });
        assert_eq!(
            on_switch,
            ImeCompositionAction::Cancelled {
                target: Some(10),
                discarded_text: "nihao".to_owned(),
                forced: true,
            }
        );
        assert!(!cancel_ime.is_composing());
        assert!(!cancel_ime.is_preedit_active());
        assert_eq!(cancel_ime.active_target(), Some(20));

        // 2. CommitPreedit 策略：窗口失焦强制提交原预编辑文本并清理状态。
        let mut commit_ime = ImeCompositionState::new()
            .with_interrupt_policy(ImeCompositionInterruptPolicy::CommitPreedit);
        commit_ime.apply(ImeInputEvent::FocusChanged {
            new_target: Some(77),
            ime_allowed: true,
        });
        commit_ime.apply(ImeInputEvent::Preedit {
            text: "\u{6D4B}\u{8BD5}".to_owned(),
            cursor: Some((99, 1)), // 刻意传入乱序且越界且非 UTF-8 边界的偏移
        });
        assert_eq!(
            commit_ime.preedit().and_then(|p| p.cursor),
            Some((0, "\u{6D4B}\u{8BD5}".len()))
        );
        let on_blur = commit_ime.apply(ImeInputEvent::WindowFocusChanged { active: false });
        assert_eq!(
            on_blur,
            ImeCompositionAction::Committed {
                target: Some(77),
                text: "\u{6D4B}\u{8BD5}".to_owned(),
                forced: true,
            }
        );
        assert!(!commit_ime.is_composing());
        assert!(commit_ime.preedit().is_none());

        // 窗口失焦期间拒绝启动新组合。
        assert_eq!(
            commit_ime.apply(ImeInputEvent::Preedit {
                text: "blocked".to_owned(),
                cursor: None,
            }),
            ImeCompositionAction::Noop
        );
        assert!(!commit_ime.is_composing());
    }
}
