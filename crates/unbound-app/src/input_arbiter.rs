//! 8 级严格全序键盘与模态优先级仲裁器。
//!
//! 将窗口内所有竞争键盘事件的交互层按严格全序收口至单一纯逻辑仲裁入口：
//! 1. [`KeyArbitrationDecision::DockDrag`]（停靠/标签拖拽会话）
//! 2. [`KeyArbitrationDecision::Marquee`]（画布/列表框选会话）
//! 3. [`KeyArbitrationDecision::Modal`]（模态对话框/弹窗）
//! 4. [`KeyArbitrationDecision::HotkeyRecording`]（快捷键录制器）
//! 5. [`KeyArbitrationDecision::ImePreedit`]（输入法组合预编辑态）
//! 6. [`KeyArbitrationDecision::WindowOverlay`]（窗口级全幅覆盖层）
//! 7. [`KeyArbitrationDecision::TextInputProtected`]（文本输入聚焦保护态，仅拦截可打印/编辑键以防快捷键误触）
//! 8. [`KeyArbitrationDecision::ShortcutStack`]（上下文快捷键栈）
//! 9. [`KeyArbitrationDecision::PageDefault`]（兜底交由当前页面处理）

/// 键盘仲裁器在当前帧采样的 8 级交互状态快照。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct InputArbiterSnapshot {
    /// 第 1 级：是否存在进行中的停靠/标签拖拽会话。
    pub dock_drag_active: bool,
    /// 第 2 级：是否存在进行中的框选拖拽会话。
    pub marquee_active: bool,
    /// 第 3 级：是否存在活跃模态对话框。
    pub modal_active: bool,
    /// 第 4 级：是否存在处于按键捕获态的快捷键录制控件。
    pub hotkey_recording: bool,
    /// 第 5 级：输入法（IME）是否处于组合预编辑态。
    pub ime_preedit_active: bool,
    /// 第 7 级：当前焦点是否位于可编辑文本输入控件。
    pub text_input_focused: bool,
    /// 第 6 级：是否存在活跃的窗口级内容覆盖层（如命令面板、抽屉或预览浮层）。
    pub window_overlay_active: bool,
    /// 第 8 级：是否存在激活的上下文快捷键栈。
    pub shortcut_stack_active: bool,
}

/// 键盘事件经 8 级优先级仲裁后的目标路由层。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyArbitrationDecision {
    /// 交由停靠/标签拖拽会话处理（如 `Esc` 原子回滚拖拽）。
    DockDrag,
    /// 交由框选会话处理（如 `Esc` 取消框选）。
    Marquee,
    /// 交由最顶层模态对话框处理。
    Modal,
    /// 交由快捷键录制器直接捕获。
    HotkeyRecording,
    /// 交由 IME 组合会话处理（含 `Esc` 取消候选词）。
    ImePreedit,
    /// 交由窗口级覆盖层处理（如 `Esc` 关闭覆盖层）。
    WindowOverlay,
    /// 命中文本输入保护态：交由文本输入框消费，禁止落入单键快捷键栈。
    TextInputProtected,
    /// 交由上下文快捷键栈匹配执行。
    ShortcutStack,
    /// 无更高优先级拦截者，交由当前页面默认逻辑处理。
    PageDefault,
}

impl KeyArbitrationDecision {
    /// 返回决策结果在严格全序中的优先级序位（`0` 为最高优先级，`8` 为兜底）。
    #[must_use]
    pub const fn priority_rank(self) -> u8 {
        match self {
            Self::DockDrag => 0,
            Self::Marquee => 1,
            Self::Modal => 2,
            Self::HotkeyRecording => 3,
            Self::ImePreedit => 4,
            Self::WindowOverlay => 5,
            Self::TextInputProtected => 6,
            Self::ShortcutStack => 7,
            Self::PageDefault => 8,
        }
    }
}

/// 8 级严格全序键盘与模态优先级仲裁器。
#[derive(Clone, Copy, Debug, Default)]
pub struct InputArbiter;

impl InputArbiter {
    /// 依据 8 级严格全序规则解析当前键盘事件的路由归属。
    ///
    /// - 第 1~6 级（`DockDrag` > `Marquee` > `Modal` > `HotkeyRecording` > `ImePreedit` > `WindowOverlay`）
    ///   按严格全序直接接管所有按键（含 `Esc` 取消链）；
    /// - 第 7 级（`TextInputProtected`）：当 `text_input_focused` 为真且本次按键为可打印或文本编辑键
    ///   （`is_printable_or_edit_key == true` 且非 `Esc`）时，优先保护文本输入，阻止单键快捷键误触；
    ///   若为 `Esc` 或非编辑快捷键（如 `Ctrl+S`），则继续向下传递至第 8 级；
    /// - 第 8 级（`ShortcutStack`）：若快捷键栈激活则交由快捷键匹配，否则回落至 `PageDefault`。
    #[must_use]
    pub const fn resolve_key(
        snapshot: &InputArbiterSnapshot,
        is_escape: bool,
        is_printable_or_edit_key: bool,
    ) -> KeyArbitrationDecision {
        if snapshot.dock_drag_active {
            return KeyArbitrationDecision::DockDrag;
        }
        if snapshot.marquee_active {
            return KeyArbitrationDecision::Marquee;
        }
        if snapshot.modal_active {
            return KeyArbitrationDecision::Modal;
        }
        if snapshot.hotkey_recording {
            return KeyArbitrationDecision::HotkeyRecording;
        }
        if snapshot.ime_preedit_active {
            return KeyArbitrationDecision::ImePreedit;
        }
        if snapshot.window_overlay_active {
            return KeyArbitrationDecision::WindowOverlay;
        }
        if snapshot.text_input_focused && is_printable_or_edit_key && !is_escape {
            return KeyArbitrationDecision::TextInputProtected;
        }
        if snapshot.shortcut_stack_active {
            return KeyArbitrationDecision::ShortcutStack;
        }
        KeyArbitrationDecision::PageDefault
    }

    /// 判断当前是否处于文本输入保护态（IME 预编辑激活或文本输入控件聚焦）。
    #[must_use]
    pub const fn is_text_input_protected(snapshot: &InputArbiterSnapshot) -> bool {
        snapshot.ime_preedit_active || snapshot.text_input_focused
    }
}

#[cfg(test)]
mod tests {
    use crate::input_arbiter::{InputArbiter, InputArbiterSnapshot, KeyArbitrationDecision};

    #[test]
    fn enforces_strict_total_order_across_all_eight_levels() {
        let mut snap = InputArbiterSnapshot {
            dock_drag_active: true,
            marquee_active: true,
            modal_active: true,
            hotkey_recording: true,
            ime_preedit_active: true,
            window_overlay_active: true,
            text_input_focused: true,
            shortcut_stack_active: true,
        };

        assert_eq!(
            InputArbiter::resolve_key(&snap, false, true),
            KeyArbitrationDecision::DockDrag
        );

        snap.dock_drag_active = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, false, true),
            KeyArbitrationDecision::Marquee
        );

        snap.marquee_active = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, false, true),
            KeyArbitrationDecision::Modal
        );

        snap.modal_active = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, false, true),
            KeyArbitrationDecision::HotkeyRecording
        );

        snap.hotkey_recording = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, false, true),
            KeyArbitrationDecision::ImePreedit
        );

        snap.ime_preedit_active = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, false, true),
            KeyArbitrationDecision::WindowOverlay
        );

        snap.window_overlay_active = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, false, true),
            KeyArbitrationDecision::TextInputProtected
        );

        snap.text_input_focused = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, false, true),
            KeyArbitrationDecision::ShortcutStack
        );

        snap.shortcut_stack_active = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, false, true),
            KeyArbitrationDecision::PageDefault
        );
    }

    #[test]
    fn escape_cancel_chain_unwinds_top_to_bottom() {
        let mut snap = InputArbiterSnapshot {
            dock_drag_active: true,
            marquee_active: true,
            modal_active: true,
            hotkey_recording: true,
            ime_preedit_active: true,
            window_overlay_active: true,
            text_input_focused: true,
            shortcut_stack_active: true,
        };

        let expected = [
            KeyArbitrationDecision::DockDrag,
            KeyArbitrationDecision::Marquee,
            KeyArbitrationDecision::Modal,
            KeyArbitrationDecision::HotkeyRecording,
            KeyArbitrationDecision::ImePreedit,
            KeyArbitrationDecision::WindowOverlay,
            KeyArbitrationDecision::ShortcutStack,
            KeyArbitrationDecision::PageDefault,
        ];

        let mut actual = Vec::with_capacity(expected.len());
        actual.push(InputArbiter::resolve_key(&snap, true, false));
        snap.dock_drag_active = false;
        actual.push(InputArbiter::resolve_key(&snap, true, false));
        snap.marquee_active = false;
        actual.push(InputArbiter::resolve_key(&snap, true, false));
        snap.modal_active = false;
        actual.push(InputArbiter::resolve_key(&snap, true, false));
        snap.hotkey_recording = false;
        actual.push(InputArbiter::resolve_key(&snap, true, false));
        snap.ime_preedit_active = false;
        actual.push(InputArbiter::resolve_key(&snap, true, false));
        snap.window_overlay_active = false;
        // Esc 不会被文本输入保护态吞掉，而是继续流向快捷键栈 / 页面默认处理。
        actual.push(InputArbiter::resolve_key(&snap, true, false));
        snap.shortcut_stack_active = false;
        actual.push(InputArbiter::resolve_key(&snap, true, false));

        assert_eq!(actual, expected);
        for pair in expected.windows(2) {
            assert!(pair[0].priority_rank() < pair[1].priority_rank());
        }
    }

    #[test]
    fn text_input_protection_blocks_printable_shortcuts_but_allows_non_edit_chords() {
        let snap = InputArbiterSnapshot {
            text_input_focused: true,
            shortcut_stack_active: true,
            ..InputArbiterSnapshot::default()
        };

        assert!(InputArbiter::is_text_input_protected(&snap));
        // 可打印/编辑键被保护在输入框内，避免误触单键快捷键。
        assert_eq!(
            InputArbiter::resolve_key(&snap, false, true),
            KeyArbitrationDecision::TextInputProtected
        );
        // 组合快捷键（非可打印/编辑键）允许流向快捷键栈。
        assert_eq!(
            InputArbiter::resolve_key(&snap, false, false),
            KeyArbitrationDecision::ShortcutStack
        );
        // 即使同时标记 is_escape 与 is_printable_or_edit_key，Esc 也不被保护态吞掉。
        assert_eq!(
            InputArbiter::resolve_key(&snap, true, true),
            KeyArbitrationDecision::ShortcutStack
        );

        let ime_only = InputArbiterSnapshot {
            ime_preedit_active: true,
            ..InputArbiterSnapshot::default()
        };
        assert!(InputArbiter::is_text_input_protected(&ime_only));
        assert!(!InputArbiter::is_text_input_protected(
            &InputArbiterSnapshot::default()
        ));
    }
}
