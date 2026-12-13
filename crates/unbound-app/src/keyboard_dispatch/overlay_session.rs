//! Step 2.5 顶层浮层键盘会话与弹窗安全默认动作纯逻辑仲裁（ADR-0108）。
//!
//! 本模块封装无状态纯函数，供 `keyboard_dispatch/mod.rs` 在主循环中调用并支持无头单测：
//! - `map_app_key_to_context_key`：将主运行时按键映射为 `ContextKey`（含 `Home`/`End`/`Space`/首字母定位）；
//! - `should_select_session_intercept` / `should_combobox_session_intercept`：输入附着型浮层的导航拦截与字符透传边界；
//! - `evaluate_modal_default_action`：弹窗 `DefaultActionPolicy` 冒泡末位兜底与首帧惯性抑制裁决。

use unbound_input::{ActivationPolicy, DefaultActionPolicy};
use unbound_widgets::ContextKey;

use crate::{AppKey, Modifiers};

/// 将运行时 [`AppKey`] 与修饰键映射为上下文菜单键盘会话的 [`ContextKey`]。
///
/// - 导航/确认/关闭键要求无修饰键（`!ctrl && !alt && !meta && !shift`）；
/// - Typeahead 首字母定位允许裸字符与 `Shift+字符`，但严禁截获 `Ctrl`/`Alt`/`Meta` 组合快捷键及控制字符。
#[must_use]
pub const fn map_app_key_to_context_key(key: AppKey, modifiers: Modifiers) -> Option<ContextKey> {
    if modifiers.ctrl || modifiers.alt || modifiers.meta {
        return None;
    }
    match key {
        AppKey::Up if !modifiers.shift => Some(ContextKey::Up),
        AppKey::Down if !modifiers.shift => Some(ContextKey::Down),
        AppKey::Left if !modifiers.shift => Some(ContextKey::Left),
        AppKey::Right if !modifiers.shift => Some(ContextKey::Right),
        AppKey::Home if !modifiers.shift => Some(ContextKey::Home),
        AppKey::End if !modifiers.shift => Some(ContextKey::End),
        AppKey::Enter if !modifiers.shift => Some(ContextKey::Enter),
        AppKey::Space if !modifiers.shift => Some(ContextKey::Space),
        AppKey::Escape if !modifiers.shift => Some(ContextKey::Escape),
        AppKey::Character(ch) if !matches!(ch, '\u{0000}'..='\u{001f}' | '\u{007f}'..='\u{009f}' | ' ') => {
            Some(ContextKey::Char(ch))
        }
        _ => None,
    }
}

/// 判断展开态 `Select` 下拉弹层在 Step 2.5 是否应截获本次按键。
#[must_use]
pub const fn should_select_session_intercept(key: AppKey, modifiers: Modifiers) -> bool {
    if modifiers.ctrl || modifiers.alt || modifiers.meta || modifiers.shift {
        return false;
    }
    matches!(
        key,
        AppKey::Up
            | AppKey::Down
            | AppKey::Home
            | AppKey::End
            | AppKey::Enter
            | AppKey::Space
            | AppKey::Escape
    )
}

/// 判断展开态 `Combobox` 组合框弹层在 Step 2.5 是否应截获本次按键。
///
/// 仅拦截导航/确认/关闭键（`Up`/`Down`/`Home`/`End`/`Enter`/`Escape`），
/// 其余字符键、空格、退格、删除与左右光标键原样放行给聚焦文本框。
#[must_use]
pub const fn should_combobox_session_intercept(key: AppKey, modifiers: Modifiers) -> bool {
    if modifiers.ctrl || modifiers.alt || modifiers.meta || modifiers.shift {
        return false;
    }
    matches!(
        key,
        AppKey::Up | AppKey::Down | AppKey::Home | AppKey::End | AppKey::Enter | AppKey::Escape
    )
}

/// 弹窗 `DefaultActionPolicy` 冒泡末位兜底仲裁结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DefaultActionDecision {
    /// 不触发默认动作（非 `Enter`、策略为 `None`、IME 激活或焦点为 `Button`/`Link`/多行 `TextArea`）。
    Ignore,
    /// 命中首帧惯性抑制、按键连发（`repeat`）或呼出弹窗前残留 `Enter` 按压会话：吞没本次按键但不触发目标。
    ConsumeSuppressed,
    /// 安全触发默认动作目标按钮（合成 `AppEvent::Click`）。
    Trigger(u64),
}

/// 弹窗安全默认动作纯逻辑裁决输入。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DefaultActionEvalInput {
    /// 栈顶模态声明的默认动作策略。
    pub policy: DefaultActionPolicy,
    /// 模态首次入栈的帧号。
    pub opened_frame_id: u64,
    /// 当前运行时帧号。
    pub current_frame_id: u64,
    /// 本次按键。
    pub key: AppKey,
    /// 是否按下。
    pub pressed: bool,
    /// 修饰键状态。
    pub modifiers: Modifiers,
    /// 是否为系统自动连发事件。
    pub is_repeat: bool,
    /// 是否处于呼出弹窗前尚未抬起的残留 `Enter` 按压抑制期。
    pub enter_suppressed_until_release: bool,
    /// 输入法预编辑是否处于激活态。
    pub ime_preedit_active: bool,
    /// 当前聚焦节点的声明式 `ActivationPolicy`。
    pub focused_activation_policy: ActivationPolicy,
    /// 当前聚焦节点是否为多行文本编辑器（`TextArea` / `CodeEditor`）。
    pub focused_is_multiline_text: bool,
}

/// 纯函数：在 Step 3 聚焦节点冒泡未消费 `Enter` 后，仲裁栈顶模态的 `DefaultActionPolicy`。
#[must_use]
pub const fn evaluate_modal_default_action(input: DefaultActionEvalInput) -> DefaultActionDecision {
    if !input.pressed
        || !matches!(input.key, AppKey::Enter)
        || input.modifiers.ctrl
        || input.modifiers.alt
        || input.modifiers.meta
        || input.modifiers.shift
    {
        return DefaultActionDecision::Ignore;
    }

    let Some(target) = input.policy.target() else {
        return DefaultActionDecision::Ignore;
    };

    if input.ime_preedit_active || input.focused_is_multiline_text {
        return DefaultActionDecision::Ignore;
    }

    // 绝不越权抢占 Button / Link 的自身 Enter 激活语义。
    if matches!(
        input.focused_activation_policy,
        ActivationPolicy::Button | ActivationPolicy::Link
    ) {
        return DefaultActionDecision::Ignore;
    }

    // 首帧惯性抑制、按键连发抑制与残留按压抑制：吞没按键避免穿透或误触。
    if input.current_frame_id <= input.opened_frame_id
        || input.is_repeat
        || input.enter_suppressed_until_release
    {
        return DefaultActionDecision::ConsumeSuppressed;
    }

    DefaultActionDecision::Trigger(target)
}

#[cfg(test)]
mod tests {
    use unbound_input::{ActivationPolicy, DefaultActionPolicy};
    use unbound_widgets::ContextKey;

    use crate::keyboard_dispatch::overlay_session::{
        DefaultActionDecision, DefaultActionEvalInput, evaluate_modal_default_action,
        map_app_key_to_context_key, should_combobox_session_intercept,
        should_select_session_intercept,
    };
    use crate::{AppKey, Modifiers};

    #[test]
    fn context_key_mapping_covers_navigation_submenu_typeahead_and_filters_shortcuts() {
        let bare = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };

        assert_eq!(
            map_app_key_to_context_key(AppKey::Up, bare),
            Some(ContextKey::Up)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Down, bare),
            Some(ContextKey::Down)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Left, bare),
            Some(ContextKey::Left)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Right, bare),
            Some(ContextKey::Right)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Home, bare),
            Some(ContextKey::Home)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::End, bare),
            Some(ContextKey::End)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Enter, bare),
            Some(ContextKey::Enter)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Space, bare),
            Some(ContextKey::Space)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Escape, bare),
            Some(ContextKey::Escape)
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Character('f'), bare),
            Some(ContextKey::Char('f'))
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Character('F'), shift),
            Some(ContextKey::Char('F'))
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Character('c'), ctrl),
            None
        );
        assert_eq!(
            map_app_key_to_context_key(AppKey::Character(' '), bare),
            None
        );
    }

    #[test]
    fn combobox_intercepts_navigation_only_and_passes_text_keys_through() {
        let bare = Modifiers::default();
        for nav in [
            AppKey::Up,
            AppKey::Down,
            AppKey::Home,
            AppKey::End,
            AppKey::Enter,
            AppKey::Escape,
        ] {
            assert!(should_combobox_session_intercept(nav, bare));
            assert!(should_select_session_intercept(nav, bare));
        }
        for text_key in [
            AppKey::Character('a'),
            AppKey::Space,
            AppKey::Backspace,
            AppKey::Delete,
            AppKey::Left,
            AppKey::Right,
        ] {
            assert!(!should_combobox_session_intercept(text_key, bare));
        }
        assert!(should_select_session_intercept(AppKey::Space, bare));
    }

    #[test]
    fn default_action_enforces_first_frame_inertia_repeat_and_control_guards() {
        let base = DefaultActionEvalInput {
            policy: DefaultActionPolicy::Confirm(900),
            opened_frame_id: 10,
            current_frame_id: 11,
            key: AppKey::Enter,
            pressed: true,
            modifiers: Modifiers::default(),
            is_repeat: false,
            enter_suppressed_until_release: false,
            ime_preedit_active: false,
            focused_activation_policy: ActivationPolicy::Toggle,
            focused_is_multiline_text: false,
        };

        // 正常下一帧在 Toggle（Checkbox/Switch）上按裸 Enter 落入默认动作。
        assert_eq!(
            evaluate_modal_default_action(base),
            DefaultActionDecision::Trigger(900)
        );

        // 入栈当帧首帧惯性抑制。
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                current_frame_id: 10,
                ..base
            }),
            DefaultActionDecision::ConsumeSuppressed
        );

        // 连发 repeat 与残留 Enter 按压抑制。
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                is_repeat: true,
                ..base
            }),
            DefaultActionDecision::ConsumeSuppressed
        );
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                enter_suppressed_until_release: true,
                ..base
            }),
            DefaultActionDecision::ConsumeSuppressed
        );

        // 绝不越权抢占 Button / Link / 多行 TextArea / IME。
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                focused_activation_policy: ActivationPolicy::Button,
                ..base
            }),
            DefaultActionDecision::Ignore
        );
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                focused_activation_policy: ActivationPolicy::Link,
                ..base
            }),
            DefaultActionDecision::Ignore
        );
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                focused_is_multiline_text: true,
                ..base
            }),
            DefaultActionDecision::Ignore
        );
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                ime_preedit_active: true,
                ..base
            }),
            DefaultActionDecision::Ignore
        );

        // CancelSafe 策略安全触发取消按钮。
        assert_eq!(
            evaluate_modal_default_action(DefaultActionEvalInput {
                policy: DefaultActionPolicy::CancelSafe(901),
                ..base
            }),
            DefaultActionDecision::Trigger(901)
        );
    }
}
