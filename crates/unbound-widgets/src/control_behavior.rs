//! 零渲染纯函数控件交互核（`ControlBehavior`）。
//!
//! 本模块沉淀基础交互控件（按钮、开关、链接、滑块等）共享的纯语义行为：
//! - 指针命中 / 悬停 / 按压 / 点击释放 / 移出取消 / 禁用拦截状态机；
//! - 键盘 `Space` / `Enter` 激活键归一化与 `ActivationPolicy` 触发判定；
//! - 声明式 [`FocusVisualSpec`] 生成；
//! - AccessKit 语义角色与动作声明（基于 [`unbound_a11y`]）。
//!
//! 设计约束：
//! - 零 `Token` 依赖、零 `Draw2dCommand` 依赖；
//! - 零额外 Taffy 布局节点；
//! - 零闭包分配（全部为纯函数与 `Copy` 数据类型）。

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_input::ActivationPolicy;
use unbound_math::{Rect, Vec2};

use crate::{ControlState, FocusVisualMargin, FocusVisualSpec, PointerPhase};

/// 指针输入事件（已归一化至目标控件的命中判定结果）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ControlPointerInput {
    /// 指针移动；`inside` 表示当前坐标是否落在控件命中矩形内。
    Move { inside: bool },
    /// 主键按下；`inside` 表示按下位置是否落在控件命中矩形内。
    Down { inside: bool },
    /// 主键释放；`inside` 表示释放位置是否落在控件命中矩形内。
    Up { inside: bool },
    /// 指针离开控件区域。
    Leave,
    /// 指针捕获被系统或窗口取消。
    Cancel,
}

/// 激活语义相关的归一化按键类别。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActivationKey {
    /// 空格键（`Space` / `" "`）。
    Space,
    /// 回车键（`Enter`）。
    Enter,
    /// 其他非激活按键。
    Other,
}

impl ActivationKey {
    /// 将平台或逻辑键名归一化为 [`ActivationKey`]。
    #[must_use]
    pub fn from_key_name(name: &str) -> Self {
        match name {
            "Space" | " " => Self::Space,
            "Enter" => Self::Enter,
            _ => Self::Other,
        }
    }
}

/// 按键转换边沿。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeyTransition {
    /// 按键按下。
    Down,
    /// 按键释放。
    Up,
}

/// 单步纯函数状态转移结果。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ControlBehaviorOutcome {
    /// 转移后的 [`ControlState`]。
    pub state: ControlState,
    /// 本步是否触发一次语义激活（点击 / 切换）。
    pub activated: bool,
}

impl ControlBehaviorOutcome {
    /// 仅更新状态、未触发激活。
    #[must_use]
    pub const fn unchanged(state: ControlState) -> Self {
        Self {
            state,
            activated: false,
        }
    }

    /// 更新状态并触发一次激活。
    #[must_use]
    pub const fn triggered(state: ControlState) -> Self {
        Self {
            state,
            activated: true,
        }
    }
}

/// 零渲染控件行为描述符（纯值、`Copy`、无闭包）。
///
/// 复用仓库既有的 [`Role`]、[`ActivationPolicy`]、[`FocusVisualMargin`] 与 [`A11yActions`]，
/// 为不同控件家族提供一致的指针状态机、键盘激活、焦点框规格与无障碍声明。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ControlBehavior {
    /// AccessKit 语义角色。
    pub role: Role,
    /// 键盘 `Space` / `Enter` 激活策略。
    pub activation_policy: ActivationPolicy,
    /// Win11 焦点框外扩档位。
    pub focus_margin: FocusVisualMargin,
    /// 可用态下对外声明的无障碍动作集合。
    pub a11y_actions: A11yActions,
}

impl ControlBehavior {
    /// 显式构造自定义行为描述符。
    #[must_use]
    pub const fn new(
        role: Role,
        activation_policy: ActivationPolicy,
        focus_margin: FocusVisualMargin,
        a11y_actions: A11yActions,
    ) -> Self {
        Self {
            role,
            activation_policy,
            focus_margin,
            a11y_actions,
        }
    }

    /// 标准按钮行为（`Enter` KeyDown / `Space` 按压松手激活）。
    #[must_use]
    pub fn button() -> Self {
        let mut actions = A11yActions::NONE;
        actions.insert(A11yAction::Click);
        actions.insert(A11yAction::Focus);
        Self::new(
            Role::Button,
            ActivationPolicy::Button,
            FocusVisualMargin::Standard,
            actions,
        )
    }

    /// 切换类控件行为（复选框 / 开关：仅 `Space` 按压松手激活，放行 `Enter`）。
    #[must_use]
    pub fn toggle() -> Self {
        let mut actions = A11yActions::NONE;
        actions.insert(A11yAction::Click);
        actions.insert(A11yAction::Focus);
        Self::new(
            Role::CheckBox,
            ActivationPolicy::Toggle,
            FocusVisualMargin::Composite,
            actions,
        )
    }

    /// 超链接行为（仅 `Enter` KeyDown 激活，放行 `Space`）。
    #[must_use]
    pub fn link() -> Self {
        let mut actions = A11yActions::NONE;
        actions.insert(A11yAction::Click);
        actions.insert(A11yAction::Focus);
        Self::new(
            Role::Link,
            ActivationPolicy::Link,
            FocusVisualMargin::Standard,
            actions,
        )
    }

    /// 滑块行为（不支持 `Space`/`Enter` 合成点击，支持增减与焦点动作）。
    #[must_use]
    pub fn slider() -> Self {
        let mut actions = A11yActions::NONE;
        actions.insert(A11yAction::Focus);
        actions.insert(A11yAction::Increment);
        actions.insert(A11yAction::Decrement);
        actions.insert(A11yAction::SetValue);
        Self::new(
            Role::Slider,
            ActivationPolicy::Custom,
            FocusVisualMargin::Slider,
            actions,
        )
    }

    /// 纯函数命中测试；禁用态或退化矩形恒返回 `false`。
    #[must_use]
    pub fn hit_test(rect: Rect, point: Vec2, disabled: bool) -> bool {
        if disabled || rect.size.x <= 0.0 || rect.size.y <= 0.0 {
            return false;
        }
        point.x >= rect.origin.x
            && point.x <= rect.origin.x + rect.size.x
            && point.y >= rect.origin.y
            && point.y <= rect.origin.y + rect.size.y
    }

    /// 执行一步指针状态机转移。
    ///
    /// - 禁用态：拦截所有指针事件并归零为 [`PointerPhase::Idle`]，绝不触发激活。
    /// - 移出取消：在 `Pressed` 状态下收到 `Move { inside: false }`、`Leave` 或 `Cancel`
    ///   均取消激活态并退回 `Idle`（无外部捕获时）。
    /// - 点击释放：仅当此前处于 `Pressed` 且在 `inside == true` 时收到 `Up` 才触发 `activated = true`。
    #[must_use]
    pub fn step_pointer(
        self,
        mut state: ControlState,
        input: ControlPointerInput,
    ) -> ControlBehaviorOutcome {
        if state.disabled {
            state.phase = PointerPhase::Idle;
            return ControlBehaviorOutcome::unchanged(state);
        }

        match input {
            ControlPointerInput::Move { inside } => {
                state.phase = if inside {
                    if state.phase == PointerPhase::Pressed {
                        PointerPhase::Pressed
                    } else {
                        PointerPhase::Hovered
                    }
                } else {
                    PointerPhase::Idle
                };
                ControlBehaviorOutcome::unchanged(state)
            }
            ControlPointerInput::Down { inside } => {
                state.phase = if inside {
                    PointerPhase::Pressed
                } else {
                    PointerPhase::Idle
                };
                ControlBehaviorOutcome::unchanged(state)
            }
            ControlPointerInput::Up { inside } => {
                let was_pressed = state.phase == PointerPhase::Pressed;
                state.phase = if inside {
                    PointerPhase::Hovered
                } else {
                    PointerPhase::Idle
                };
                ControlBehaviorOutcome {
                    state,
                    activated: was_pressed && inside,
                }
            }
            ControlPointerInput::Leave | ControlPointerInput::Cancel => {
                state.phase = PointerPhase::Idle;
                ControlBehaviorOutcome::unchanged(state)
            }
        }
    }

    /// 与既有 `button::keyboard_activation` 对齐的轻量按压态映射。
    #[must_use]
    pub fn keyboard_activation(state: ControlState, space_or_enter_down: bool) -> ControlState {
        if space_or_enter_down && state.focused && !state.disabled {
            ControlState {
                phase: PointerPhase::Pressed,
                ..state
            }
        } else {
            state
        }
    }

    /// 按 [`ActivationPolicy`] 执行一步键盘 `Space` / `Enter` 激活判定。
    ///
    /// - 非聚焦、禁用或重复按键（`repeat == true`）一律忽略；
    /// - `Button`：`Enter` 在 `Down` 立即激活；`Space` 在 `Down` 进入 `Pressed`，在 `Up` 且仍处于 `Pressed` 时激活；
    /// - `Toggle`：仅 `Space` 按压松手激活，放行 `Enter`；
    /// - `Link`：仅 `Enter` 在 `Down` 激活，放行 `Space`；
    /// - `None` / `Custom`：永不合成激活。
    #[must_use]
    pub fn step_key(
        self,
        mut state: ControlState,
        key: ActivationKey,
        transition: KeyTransition,
        repeat: bool,
    ) -> ControlBehaviorOutcome {
        if state.disabled {
            state.phase = PointerPhase::Idle;
            return ControlBehaviorOutcome::unchanged(state);
        }
        if !state.focused || repeat {
            return ControlBehaviorOutcome::unchanged(state);
        }

        match (self.activation_policy, key, transition) {
            // Enter KeyDown activation for Button and Link
            (
                ActivationPolicy::Button | ActivationPolicy::Link,
                ActivationKey::Enter,
                KeyTransition::Down,
            ) => ControlBehaviorOutcome::triggered(state),
            // Space press-release activation for Button and Toggle
            (
                ActivationPolicy::Button | ActivationPolicy::Toggle,
                ActivationKey::Space,
                KeyTransition::Down,
            ) => {
                state.phase = PointerPhase::Pressed;
                ControlBehaviorOutcome::unchanged(state)
            }
            (
                ActivationPolicy::Button | ActivationPolicy::Toggle,
                ActivationKey::Space,
                KeyTransition::Up,
            ) => {
                let was_pressed = state.phase == PointerPhase::Pressed;
                state.phase = PointerPhase::Idle;
                ControlBehaviorOutcome {
                    state,
                    activated: was_pressed,
                }
            }
            _ => ControlBehaviorOutcome::unchanged(state),
        }
    }

    /// 基于当前焦点视觉状态、语义矩形与基准圆角生成 [`FocusVisualSpec`]。
    ///
    /// 仅在 `!state.disabled && state.focus_visible` 时返回 `Some(FocusVisualSpec)`。
    #[must_use]
    pub const fn focus_visual(
        self,
        state: ControlState,
        rect: Rect,
        base_radius: f32,
    ) -> Option<FocusVisualSpec> {
        if state.disabled || !state.focus_visible {
            return None;
        }
        Some(FocusVisualSpec::new(rect, base_radius).with_margin(self.focus_margin))
    }

    /// 返回当前可用态下应暴露的 AccessKit 动作集合。
    ///
    /// 禁用态清空所有交互动作（返回 [`A11yActions::NONE`]）。
    #[must_use]
    pub const fn accesskit_actions(self, disabled: bool) -> A11yActions {
        if disabled {
            A11yActions::NONE
        } else {
            self.a11y_actions
        }
    }

    /// 构建与当前 [`ControlBehavior`] 和 [`ControlState`] 一致的 [`A11yNode`]。
    #[must_use]
    pub fn build_a11y_node(
        self,
        label: impl Into<String>,
        bounds: Rect,
        state: ControlState,
    ) -> A11yNode {
        let mut node = A11yNode::new(self.role, label, bounds);
        node.disabled = state.disabled;
        node.selected = state.selected;
        node.focusable = !state.disabled;
        node.actions = self.accesskit_actions(state.disabled);
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle() -> ControlState {
        ControlState::default()
    }

    #[test]
    fn hit_test_handles_inside_outside_disabled_and_degenerate_rect() {
        let rect = Rect::new(10.0, 20.0, 100.0, 40.0);
        assert!(ControlBehavior::hit_test(
            rect,
            Vec2::new(10.0, 20.0),
            false
        ));
        assert!(ControlBehavior::hit_test(
            rect,
            Vec2::new(110.0, 60.0),
            false
        ));
        assert!(ControlBehavior::hit_test(
            rect,
            Vec2::new(50.0, 40.0),
            false
        ));
        assert!(!ControlBehavior::hit_test(
            rect,
            Vec2::new(9.9, 40.0),
            false
        ));
        assert!(!ControlBehavior::hit_test(
            rect,
            Vec2::new(50.0, 60.1),
            false
        ));
        assert!(!ControlBehavior::hit_test(
            rect,
            Vec2::new(50.0, 40.0),
            true
        ));
        assert!(!ControlBehavior::hit_test(
            Rect::new(0.0, 0.0, 0.0, 40.0),
            Vec2::new(0.0, 10.0),
            false
        ));
    }

    #[test]
    fn pointer_state_machine_covers_hover_press_click_cancel_and_disabled() {
        let behavior = ControlBehavior::button();

        // Hover
        let hovered = behavior.step_pointer(idle(), ControlPointerInput::Move { inside: true });
        assert_eq!(hovered.state.phase, PointerPhase::Hovered);
        assert!(!hovered.activated);

        // Press inside
        let pressed =
            behavior.step_pointer(hovered.state, ControlPointerInput::Down { inside: true });
        assert_eq!(pressed.state.phase, PointerPhase::Pressed);
        assert!(!pressed.activated);

        // Release inside -> activates and stays hovered
        let clicked =
            behavior.step_pointer(pressed.state, ControlPointerInput::Up { inside: true });
        assert_eq!(clicked.state.phase, PointerPhase::Hovered);
        assert!(clicked.activated);

        // Release outside cancels activation
        let released_out =
            behavior.step_pointer(pressed.state, ControlPointerInput::Up { inside: false });
        assert_eq!(released_out.state.phase, PointerPhase::Idle);
        assert!(!released_out.activated);

        // Leave cancels pressed state
        let left = behavior.step_pointer(pressed.state, ControlPointerInput::Leave);
        assert_eq!(left.state.phase, PointerPhase::Idle);
        assert!(!left.activated);

        // Move outside cancels pressed state
        let moved_out =
            behavior.step_pointer(pressed.state, ControlPointerInput::Move { inside: false });
        assert_eq!(moved_out.state.phase, PointerPhase::Idle);
        assert!(!moved_out.activated);

        // Cancel resets pressed state
        let cancelled = behavior.step_pointer(pressed.state, ControlPointerInput::Cancel);
        assert_eq!(cancelled.state.phase, PointerPhase::Idle);
        assert!(!cancelled.activated);

        // Up without prior press never activates
        let stray_up =
            behavior.step_pointer(hovered.state, ControlPointerInput::Up { inside: true });
        assert_eq!(stray_up.state.phase, PointerPhase::Hovered);
        assert!(!stray_up.activated);

        // Disabled intercepts all inputs
        let disabled = ControlState {
            phase: PointerPhase::Pressed,
            disabled: true,
            ..idle()
        };
        let blocked = behavior.step_pointer(disabled, ControlPointerInput::Up { inside: true });
        assert_eq!(blocked.state.phase, PointerPhase::Idle);
        assert!(!blocked.activated);
    }

    #[test]
    fn keyboard_activation_normalizes_space_and_enter_per_policy() {
        assert_eq!(ActivationKey::from_key_name("Space"), ActivationKey::Space);
        assert_eq!(ActivationKey::from_key_name(" "), ActivationKey::Space);
        assert_eq!(ActivationKey::from_key_name("Enter"), ActivationKey::Enter);
        assert_eq!(ActivationKey::from_key_name("Escape"), ActivationKey::Other);

        let focused = ControlState {
            focused: true,
            ..idle()
        };

        // Button: Enter KeyDown activates immediately; repeat ignored
        let button = ControlBehavior::button();
        let enter_down = button.step_key(focused, ActivationKey::Enter, KeyTransition::Down, false);
        assert!(enter_down.activated);
        let enter_repeat =
            button.step_key(focused, ActivationKey::Enter, KeyTransition::Down, true);
        assert!(!enter_repeat.activated);

        // Button: Space press-release activates on Up
        let space_down = button.step_key(focused, ActivationKey::Space, KeyTransition::Down, false);
        assert_eq!(space_down.state.phase, PointerPhase::Pressed);
        assert!(!space_down.activated);
        let space_up = button.step_key(
            space_down.state,
            ActivationKey::Space,
            KeyTransition::Up,
            false,
        );
        assert_eq!(space_up.state.phase, PointerPhase::Idle);
        assert!(space_up.activated);

        // Toggle: ignores Enter, activates on Space press-release
        let toggle = ControlBehavior::toggle();
        assert!(
            !toggle
                .step_key(focused, ActivationKey::Enter, KeyTransition::Down, false)
                .activated
        );
        let t_down = toggle.step_key(focused, ActivationKey::Space, KeyTransition::Down, false);
        assert_eq!(t_down.state.phase, PointerPhase::Pressed);
        let t_up = toggle.step_key(t_down.state, ActivationKey::Space, KeyTransition::Up, false);
        assert!(t_up.activated);

        // Link: activates on Enter KeyDown, ignores Space
        let link = ControlBehavior::link();
        assert!(
            link.step_key(focused, ActivationKey::Enter, KeyTransition::Down, false)
                .activated
        );
        let l_space = link.step_key(focused, ActivationKey::Space, KeyTransition::Down, false);
        assert_eq!(l_space.state.phase, PointerPhase::Idle);
        assert!(!l_space.activated);

        // Slider (Custom): never synthesizes click
        let slider = ControlBehavior::slider();
        assert!(
            !slider
                .step_key(focused, ActivationKey::Enter, KeyTransition::Down, false)
                .activated
        );
        assert!(
            !slider
                .step_key(focused, ActivationKey::Space, KeyTransition::Down, false)
                .activated
        );

        // Unfocused and disabled reject activation
        assert!(
            !button
                .step_key(idle(), ActivationKey::Enter, KeyTransition::Down, false)
                .activated
        );
        let disabled_focused = ControlState {
            focused: true,
            disabled: true,
            ..idle()
        };
        let d_out = button.step_key(
            disabled_focused,
            ActivationKey::Space,
            KeyTransition::Down,
            false,
        );
        assert_eq!(d_out.state.phase, PointerPhase::Idle);
        assert!(!d_out.activated);

        // Lightweight keyboard_activation helper matches button semantics
        assert_eq!(
            ControlBehavior::keyboard_activation(focused, true).phase,
            PointerPhase::Pressed
        );
        assert_eq!(
            ControlBehavior::keyboard_activation(disabled_focused, true).phase,
            PointerPhase::Idle
        );
    }

    #[test]
    fn focus_visual_respects_visibility_disabled_and_margin_tiers() {
        let rect = Rect::new(12.0, 24.0, 120.0, 32.0);
        let button = ControlBehavior::button();
        let toggle = ControlBehavior::toggle();
        let slider = ControlBehavior::slider();

        assert!(button.focus_visual(idle(), rect, 4.0).is_none());

        let logical_only = ControlState {
            focused: true,
            focus_visible: false,
            ..idle()
        };
        assert!(button.focus_visual(logical_only, rect, 4.0).is_none());

        let visible = ControlState {
            focused: true,
            focus_visible: true,
            ..idle()
        };
        let btn_spec = button.focus_visual(visible, rect, 4.0).unwrap();
        assert_eq!(btn_spec.rect, rect);
        assert_eq!(btn_spec.base_radius, 4.0);
        assert_eq!(btn_spec.margin, FocusVisualMargin::Standard);
        assert!(btn_spec.double_layer);

        assert_eq!(
            toggle.focus_visual(visible, rect, 4.0).unwrap().margin,
            FocusVisualMargin::Composite
        );
        assert_eq!(
            slider.focus_visual(visible, rect, 4.0).unwrap().margin,
            FocusVisualMargin::Slider
        );

        let disabled_visible = ControlState {
            disabled: true,
            ..visible
        };
        assert!(button.focus_visual(disabled_visible, rect, 4.0).is_none());
    }

    #[test]
    fn accesskit_role_actions_and_node_declaration() {
        let bounds = Rect::new(0.0, 0.0, 80.0, 32.0);
        let button = ControlBehavior::button();
        let enabled_node = button.build_a11y_node(
            "Save",
            bounds,
            ControlState {
                selected: true,
                ..idle()
            },
        );
        assert_eq!(enabled_node.role, Role::Button);
        assert_eq!(enabled_node.label, "Save");
        assert_eq!(enabled_node.bounds, bounds);
        assert!(!enabled_node.disabled);
        assert!(enabled_node.selected);
        assert!(enabled_node.focusable);
        assert!(enabled_node.actions.contains(A11yAction::Click));
        assert!(enabled_node.actions.contains(A11yAction::Focus));

        let disabled_node = button.build_a11y_node(
            "Save",
            bounds,
            ControlState {
                disabled: true,
                ..idle()
            },
        );
        assert!(disabled_node.disabled);
        assert!(!disabled_node.focusable);
        assert!(disabled_node.actions.is_empty());

        let slider_actions = ControlBehavior::slider().accesskit_actions(false);
        assert!(slider_actions.contains(A11yAction::Increment));
        assert!(slider_actions.contains(A11yAction::Decrement));
        assert!(slider_actions.contains(A11yAction::SetValue));
        assert!(!slider_actions.contains(A11yAction::Click));
    }
}
