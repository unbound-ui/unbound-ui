//! 统一输入路由四级单向有序仲裁管线（ADR-0163）。
//!
//! 本模块收拢跨 `unbound-input` 与 `unbound-app` 的单一仲裁契约，按严格优先级顺序执行：
//! 1. [`InputRoutingStage::ModalTrap`]：模态层自动捕获 `Tab`/`Shift+Tab` 与 `Esc`，
//!    阻断裸键冒泡至底层页面；
//! 2. [`InputRoutingStage::OverlayLayer`]：浮层活跃时优先处理浮层按键与轻退（`Esc`）；
//! 3. [`InputRoutingStage::TextInputCapture`]：输入法预编辑（IME）或文本输入聚焦态自动阻断
//!    文本编辑键与非豁免快捷键；
//! 4. [`InputRoutingStage::ShortcutScope`]：交由作用域快捷键栈匹配。
//!
//! 文本事件 [`AppEvent::Text`] 应仅在未被焦点控件消费时进入应用兜底（见
//! [`InputRoutingPipeline::should_deliver_text_to_app_fallback`]）。

/// 统一输入路由管线的四级有序仲裁阶段。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputRoutingStage {
    /// 第 1 级：模态焦点陷阱捕获（自动拦截 `Tab` / `Esc`，防穿透至底层页面）。
    ModalTrap,
    /// 第 2 级：浮层按键与轻退层。
    OverlayLayer,
    /// 第 3 级：输入法预编辑与文本输入聚焦态捕获层（阻断非豁免快捷键）。
    TextInputCapture,
    /// 第 4 级：作用域快捷键栈匹配层。
    ShortcutScope,
}

impl InputRoutingStage {
    /// 四级仲裁阶段的严格有序清单（优先级从高到低）。
    pub const ALL: [Self; 4] = [
        Self::ModalTrap,
        Self::OverlayLayer,
        Self::TextInputCapture,
        Self::ShortcutScope,
    ];

    /// 返回当前阶段在单向管线中的优先级序位（`0` 为最高）。
    #[must_use]
    pub const fn priority_rank(self) -> u8 {
        match self {
            Self::ModalTrap => 0,
            Self::OverlayLayer => 1,
            Self::TextInputCapture => 2,
            Self::ShortcutScope => 3,
        }
    }
}

/// 参与四级仲裁管线的按键语义分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoutedKeyKind {
    /// 无 `Ctrl`/`Alt`/`Meta` 修饰的 `Tab` / `Shift+Tab`。
    Tab,
    /// 无命令修饰键的 `Escape`。
    Escape,
    /// 文本编辑保护键（无 `Ctrl`/`Alt`/`Meta` 的字符、空格、退格/删除、方向键等）。
    TextCharacter,
    /// 带 `Ctrl`/`Alt`/`Meta` 修饰的快捷键组合或功能键。
    ShortcutChord,
    /// 其余非上述分类按键。
    Other,
}

/// 四级统一输入路由仲裁在当前帧采样的状态快照。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct InputRoutingSnapshot {
    /// 是否存在活跃模态焦点陷阱。
    pub modal_trap_active: bool,
    /// 活跃模态是否吸收 `Escape`（默认关闭或内置轻退模态设为 `true`）。
    pub modal_absorbs_escape: bool,
    /// 是否存在活跃的非模态浮层（弹出菜单、气泡、下拉等）。
    pub overlay_layer_active: bool,
    /// 栈顶浮层是否允许 `Escape` 轻退。
    pub overlay_escape_dismissible: bool,
    /// 输入法是否处于组合预编辑态。
    pub ime_preedit_active: bool,
    /// 当前焦点是否处于文本输入激活态。
    pub text_input_focused: bool,
    /// 作用域快捷键栈是否注册了至少一条绑定。
    pub shortcut_scope_active: bool,
    /// 当前命中的快捷键是否显式豁免于文本输入态阻断。
    pub shortcut_exempt_in_text_input: bool,
}

/// 统一输入路由管线的确定性仲裁结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputRoutingDecision {
    /// 命中 [`InputRoutingStage::ModalTrap`]，阻止 `Tab`/`Esc` 穿透至底层页面。
    ModalTrap,
    /// 命中 [`InputRoutingStage::OverlayLayer`]，交由栈顶浮层处理按键或轻退。
    OverlayLayer,
    /// 命中 [`InputRoutingStage::TextInputCapture`]，阻断文本编辑键与非豁免快捷键。
    TextInputCapture,
    /// 命中 [`InputRoutingStage::ShortcutScope`]，交由作用域快捷键栈匹配。
    ShortcutScope,
    /// 四级仲裁管线未拦截，放行至应用兜底。
    Fallthrough,
}

impl InputRoutingDecision {
    /// 返回对应的 [`InputRoutingStage`]（`Fallthrough` 返回 `None`）。
    #[must_use]
    pub const fn stage(self) -> Option<InputRoutingStage> {
        match self {
            Self::ModalTrap => Some(InputRoutingStage::ModalTrap),
            Self::OverlayLayer => Some(InputRoutingStage::OverlayLayer),
            Self::TextInputCapture => Some(InputRoutingStage::TextInputCapture),
            Self::ShortcutScope => Some(InputRoutingStage::ShortcutScope),
            Self::Fallthrough => None,
        }
    }

    /// 返回仲裁结果的优先级序位（`0` 为最高，`4` 表示放行至应用兜底）。
    #[must_use]
    pub const fn priority_rank(self) -> u8 {
        match self.stage() {
            Some(stage) => stage.priority_rank(),
            None => 4,
        }
    }

    /// 是否阻断低优先级应用兜底处理。
    #[must_use]
    pub const fn blocks_app_fallback(self) -> bool {
        !matches!(self, Self::Fallthrough)
    }
}

/// 无状态的统一输入路由四级单向仲裁管线。
#[derive(Clone, Copy, Debug, Default)]
pub struct InputRoutingPipeline;

impl InputRoutingPipeline {
    /// 按 `ModalTrap → OverlayLayer → TextInputCapture → ShortcutScope` 严格顺序仲裁输入按键。
    #[must_use]
    pub const fn arbitrate(
        snapshot: &InputRoutingSnapshot,
        key: RoutedKeyKind,
    ) -> InputRoutingDecision {
        // 第 1 级：模态层自动捕获 Tab / Esc，杜绝裸键冒泡至底层页面。
        if snapshot.modal_trap_active
            && (matches!(key, RoutedKeyKind::Tab)
                || (matches!(key, RoutedKeyKind::Escape) && snapshot.modal_absorbs_escape))
        {
            return InputRoutingDecision::ModalTrap;
        }

        // 第 2 级：浮层活跃时优先拦截浮层 Tab 焦点导航与 Esc 轻退。
        if snapshot.overlay_layer_active
            && (matches!(key, RoutedKeyKind::Tab)
                || (matches!(key, RoutedKeyKind::Escape) && snapshot.overlay_escape_dismissible))
        {
            return InputRoutingDecision::OverlayLayer;
        }

        // 第 3 级：IME 预编辑或文本输入聚焦态自动阻断文本编辑键与非豁免快捷键。
        if snapshot.ime_preedit_active {
            match key {
                RoutedKeyKind::Tab | RoutedKeyKind::Escape | RoutedKeyKind::TextCharacter => {
                    return InputRoutingDecision::TextInputCapture;
                }
                RoutedKeyKind::ShortcutChord if !snapshot.shortcut_exempt_in_text_input => {
                    return InputRoutingDecision::TextInputCapture;
                }
                RoutedKeyKind::ShortcutChord | RoutedKeyKind::Other => {}
            }
        } else if snapshot.text_input_focused {
            match key {
                RoutedKeyKind::TextCharacter => {
                    return InputRoutingDecision::TextInputCapture;
                }
                RoutedKeyKind::ShortcutChord if !snapshot.shortcut_exempt_in_text_input => {
                    return InputRoutingDecision::TextInputCapture;
                }
                RoutedKeyKind::Tab
                | RoutedKeyKind::Escape
                | RoutedKeyKind::ShortcutChord
                | RoutedKeyKind::Other => {}
            }
        }

        // 第 4 级：作用域快捷键栈匹配。
        if snapshot.shortcut_scope_active && matches!(key, RoutedKeyKind::ShortcutChord) {
            return InputRoutingDecision::ShortcutScope;
        }

        InputRoutingDecision::Fallthrough
    }

    /// 判定 `AppEvent::Text` 是否允许进入应用兜底：仅在未被焦点控件消费时放行。
    #[must_use]
    pub const fn should_deliver_text_to_app_fallback(widget_consumed: bool) -> bool {
        !widget_consumed
    }
}

#[cfg(test)]
mod tests {
    use super::{
        InputRoutingDecision, InputRoutingPipeline, InputRoutingSnapshot, InputRoutingStage,
        RoutedKeyKind,
    };

    #[test]
    fn stages_are_strictly_ordered() {
        assert_eq!(
            InputRoutingStage::ALL,
            [
                InputRoutingStage::ModalTrap,
                InputRoutingStage::OverlayLayer,
                InputRoutingStage::TextInputCapture,
                InputRoutingStage::ShortcutScope,
            ]
        );
        for (idx, stage) in InputRoutingStage::ALL.iter().enumerate() {
            assert_eq!(usize::from(stage.priority_rank()), idx);
        }
        assert_eq!(InputRoutingDecision::Fallthrough.priority_rank(), 4);
        assert!(!InputRoutingDecision::Fallthrough.blocks_app_fallback());
    }

    #[test]
    fn modal_trap_captures_tab_and_escape_before_overlay_and_shortcuts() {
        let snap = InputRoutingSnapshot {
            modal_trap_active: true,
            modal_absorbs_escape: true,
            overlay_layer_active: true,
            overlay_escape_dismissible: true,
            ime_preedit_active: true,
            text_input_focused: true,
            shortcut_scope_active: true,
            shortcut_exempt_in_text_input: true,
        };
        assert_eq!(
            InputRoutingPipeline::arbitrate(&snap, RoutedKeyKind::Tab),
            InputRoutingDecision::ModalTrap
        );
        assert_eq!(
            InputRoutingPipeline::arbitrate(&snap, RoutedKeyKind::Escape),
            InputRoutingDecision::ModalTrap
        );
    }

    #[test]
    fn overlay_layer_captures_before_text_input_when_no_modal() {
        let snap = InputRoutingSnapshot {
            overlay_layer_active: true,
            overlay_escape_dismissible: true,
            ime_preedit_active: true,
            text_input_focused: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::arbitrate(&snap, RoutedKeyKind::Escape),
            InputRoutingDecision::OverlayLayer
        );
        assert_eq!(
            InputRoutingPipeline::arbitrate(&snap, RoutedKeyKind::Tab),
            InputRoutingDecision::OverlayLayer
        );
        assert_eq!(
            InputRoutingPipeline::arbitrate(&snap, RoutedKeyKind::TextCharacter),
            InputRoutingDecision::TextInputCapture
        );
    }

    #[test]
    fn text_input_and_ime_block_non_exempt_shortcuts_only() {
        let focused = InputRoutingSnapshot {
            text_input_focused: true,
            shortcut_scope_active: true,
            shortcut_exempt_in_text_input: false,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::arbitrate(&focused, RoutedKeyKind::TextCharacter),
            InputRoutingDecision::TextInputCapture
        );
        assert_eq!(
            InputRoutingPipeline::arbitrate(&focused, RoutedKeyKind::ShortcutChord),
            InputRoutingDecision::TextInputCapture
        );

        let exempt = InputRoutingSnapshot {
            shortcut_exempt_in_text_input: true,
            ..focused
        };
        assert_eq!(
            InputRoutingPipeline::arbitrate(&exempt, RoutedKeyKind::ShortcutChord),
            InputRoutingDecision::ShortcutScope
        );

        let ime = InputRoutingSnapshot {
            ime_preedit_active: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::arbitrate(&ime, RoutedKeyKind::Escape),
            InputRoutingDecision::TextInputCapture
        );
        assert_eq!(
            InputRoutingPipeline::arbitrate(&ime, RoutedKeyKind::ShortcutChord),
            InputRoutingDecision::TextInputCapture
        );
    }

    #[test]
    fn app_fallback_text_only_delivered_when_widget_did_not_consume() {
        assert!(InputRoutingPipeline::should_deliver_text_to_app_fallback(
            false
        ));
        assert!(!InputRoutingPipeline::should_deliver_text_to_app_fallback(
            true
        ));
    }
}
