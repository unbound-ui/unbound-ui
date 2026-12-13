//! 声明式 `ActivationPolicy` 决策与逐窗 `PressedKeySession` 按压激活会话（ADR-0108）。
//!
//! 本模块所有核心决策均为纯函数，独立于 `AppRuntime` 可直接无头单测：
//! - `Button`：`Enter` 非重复 `KeyDown` 立即合成单次 `Click`；`Space` 非重复 `KeyDown`
//!   开启按压会话（驱动 `ControlPhase::Pressed`）→ 同节点 `KeyUp` 合成唯一 `Click`；
//! - `Toggle`：仅 `Space` 按压松手合成唯一 `Click`，`Enter` 放行给表单/弹窗默认动作；
//! - `Link`：仅 `Enter` 非重复 `KeyDown` 合成唯一 `Click`，`Space` 放行给滚动或覆盖层；
//! - `Custom` / `None`：框架永不合成 `Click`。

use unbound_input::ActivationPolicy;

use crate::{AppKey, Modifiers};

/// 触发标准激活会话的逻辑按键类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActivationKey {
    /// 回车键（`Enter`）。
    Enter,
    /// 空格键（`Space`）。
    Space,
}

/// 逐窗隔离的键盘按压激活会话（存放在 `AppRuntime<A>` 实例内，严禁全局静态状态）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PressedKeySession {
    /// 按下激活键时持有焦点的目标节点键。
    pub node: u64,
    /// 启动本次按压会话的激活按键（目前为 [`ActivationKey::Space`]）。
    pub key: ActivationKey,
    /// 启动会话时该节点的声明式激活策略。
    pub policy: ActivationPolicy,
}

impl PressedKeySession {
    /// 判断当前按压会话是否应抑制紧随到达的空格文本输入（杜绝幽灵空格泄漏）。
    #[must_use]
    pub const fn suppresses_space_text(self) -> bool {
        matches!(self.key, ActivationKey::Space)
    }
}

/// `ActivationPolicy` 纯逻辑仲裁结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActivationDecision {
    /// 非激活键、被策略放行或携带修饰键，交由后续管线处理。
    Ignore,
    /// 消费事件但不合成 `Click`（例如按住 `Enter`/`Space` 连发期间吞掉重复 `KeyDown`）。
    ConsumeOnly,
    /// 开启 `Space` 按压会话并向绘制层暴露按压节点（同时抑制幽灵空格）。
    StartPressedSession(PressedKeySession),
    /// 合成唯一一次 `AppEvent::Click`。
    TriggerClick {
        /// 合成点击的目标节点键。
        node: u64,
        /// 是否同时原子清零当前按压会话。
        clear_session: bool,
    },
    /// 仅原子清零既有按压会话（例如焦点漂移后收到 `Space` KeyUp）。
    CancelSession,
}

/// 纯函数：根据节点 `ActivationPolicy`、当前焦点、按键状态、修饰键、连发标志与既有按压会话，
/// 裁决框架层是否应开启按压态、合成唯一 `AppEvent::Click` 或放行。
///
/// 调用前提：Step 3（`UiWidget::reduce` + 应用冒泡）未消费该按键且未停止传播。
#[must_use]
pub const fn evaluate_activation_key(
    policy: ActivationPolicy,
    focused_node: Option<u64>,
    key: AppKey,
    pressed: bool,
    modifiers: Modifiers,
    is_repeat: bool,
    session: Option<PressedKeySession>,
) -> ActivationDecision {
    if !pressed {
        // KeyUp 路径：仅处理活跃 `Space` 按压会话的松手提交或漂移取消。
        if matches!(key, AppKey::Space) {
            if let Some(active) = session {
                if matches!(active.key, ActivationKey::Space) {
                    if let Some(cur) = focused_node {
                        if cur == active.node {
                            return ActivationDecision::TriggerClick {
                                node: active.node,
                                clear_session: true,
                            };
                        }
                    }
                    return ActivationDecision::CancelSession;
                }
            }
        }
        return ActivationDecision::Ignore;
    }

    // KeyDown 路径：统一过滤 Ctrl/Alt/Meta/Shift 修饰键，绝不截胡组合快捷键。
    if modifiers.ctrl || modifiers.alt || modifiers.meta || modifiers.shift {
        return ActivationDecision::Ignore;
    }

    let Some(node) = focused_node else {
        return ActivationDecision::Ignore;
    };

    match key {
        AppKey::Enter => match policy {
            ActivationPolicy::Button | ActivationPolicy::Link => {
                if is_repeat {
                    ActivationDecision::ConsumeOnly
                } else {
                    ActivationDecision::TriggerClick {
                        node,
                        clear_session: session.is_some(),
                    }
                }
            }
            ActivationPolicy::Toggle | ActivationPolicy::Custom | ActivationPolicy::None => {
                ActivationDecision::Ignore
            }
        },
        AppKey::Space => match policy {
            ActivationPolicy::Button | ActivationPolicy::Toggle => {
                if is_repeat {
                    ActivationDecision::ConsumeOnly
                } else {
                    ActivationDecision::StartPressedSession(PressedKeySession {
                        node,
                        key: ActivationKey::Space,
                        policy,
                    })
                }
            }
            ActivationPolicy::Link | ActivationPolicy::Custom | ActivationPolicy::None => {
                ActivationDecision::Ignore
            }
        },
        _ => ActivationDecision::Ignore,
    }
}

/// 纯函数：判断当前 `AppEvent::Text` 是否属于 `Space` 按压会话期间需要抑制的幽灵空格。
#[must_use]
pub fn should_suppress_space_text(session: Option<PressedKeySession>, text: &str) -> bool {
    matches!(session, Some(active) if active.suppresses_space_text()) && text == " "
}

#[cfg(test)]
mod tests {
    use unbound_input::ActivationPolicy;

    use crate::keyboard_dispatch::activation::{
        ActivationDecision, ActivationKey, PressedKeySession, evaluate_activation_key,
        should_suppress_space_text,
    };
    use crate::{AppKey, Modifiers};

    #[test]
    fn button_supports_enter_keydown_and_space_press_release_with_repeat_and_mod_guards() {
        let bare = Modifiers::default();
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };

        // Enter 非重复 KeyDown 立即合成单次 Click。
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Enter,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::TriggerClick {
                node: 10,
                clear_session: false,
            }
        );

        // Enter 连发与修饰键过滤。
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Enter,
                true,
                bare,
                true,
                None,
            ),
            ActivationDecision::ConsumeOnly
        );
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Enter,
                true,
                ctrl,
                false,
                None,
            ),
            ActivationDecision::Ignore
        );
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Enter,
                true,
                shift,
                false,
                None,
            ),
            ActivationDecision::Ignore
        );

        // Space KeyDown 开启按压会话，连发期间仅消费，同节点 KeyUp 合成唯一 Click。
        let expected_session = PressedKeySession {
            node: 10,
            key: ActivationKey::Space,
            policy: ActivationPolicy::Button,
        };
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Space,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::StartPressedSession(expected_session)
        );
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Space,
                true,
                bare,
                true,
                Some(expected_session),
            ),
            ActivationDecision::ConsumeOnly
        );
        assert!(should_suppress_space_text(Some(expected_session), " "));
        assert!(!should_suppress_space_text(Some(expected_session), "a"));
        assert!(!should_suppress_space_text(None, " "));

        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(10),
                AppKey::Space,
                false,
                bare,
                false,
                Some(expected_session),
            ),
            ActivationDecision::TriggerClick {
                node: 10,
                clear_session: true,
            }
        );

        // 焦点漂移后收到 Space KeyUp 仅取消会话，不合成 Click。
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Button,
                Some(20),
                AppKey::Space,
                false,
                bare,
                false,
                Some(expected_session),
            ),
            ActivationDecision::CancelSession
        );
    }

    #[test]
    fn toggle_only_activates_on_space_release_and_passes_enter_through() {
        let bare = Modifiers::default();
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Toggle,
                Some(42),
                AppKey::Enter,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::Ignore
        );

        let session = PressedKeySession {
            node: 42,
            key: ActivationKey::Space,
            policy: ActivationPolicy::Toggle,
        };
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Toggle,
                Some(42),
                AppKey::Space,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::StartPressedSession(session)
        );
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Toggle,
                Some(42),
                AppKey::Space,
                false,
                bare,
                false,
                Some(session),
            ),
            ActivationDecision::TriggerClick {
                node: 42,
                clear_session: true,
            }
        );
    }

    #[test]
    fn link_only_activates_on_enter_and_custom_or_none_never_synthesize_click() {
        let bare = Modifiers::default();
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Link,
                Some(7),
                AppKey::Enter,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::TriggerClick {
                node: 7,
                clear_session: false,
            }
        );
        assert_eq!(
            evaluate_activation_key(
                ActivationPolicy::Link,
                Some(7),
                AppKey::Space,
                true,
                bare,
                false,
                None,
            ),
            ActivationDecision::Ignore
        );

        for policy in [ActivationPolicy::Custom, ActivationPolicy::None] {
            for key in [AppKey::Enter, AppKey::Space] {
                assert_eq!(
                    evaluate_activation_key(policy, Some(9), key, true, bare, false, None),
                    ActivationDecision::Ignore
                );
            }
        }
    }
}
