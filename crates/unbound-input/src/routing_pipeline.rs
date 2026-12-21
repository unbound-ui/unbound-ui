//! 统一输入路由单一全序仲裁管线（ADR-0163 深化版）。
//!
//! 本模块收拢跨 `unbound-input` 与 `unbound-app` 的单一仲裁契约，按严格全序阶段执行：
//! 1. [`InputRoutingStage::EngineTransient`]：引擎调试与瞬态拦截（DevTools、录制、拖拽取消）；
//! 2. [`InputRoutingStage::ModalTrap`]：模态焦点陷阱捕获 `Tab`/`Esc`；
//! 3. [`InputRoutingStage::ImeCapture`]：输入法预编辑组合态独占；
//! 4. [`InputRoutingStage::OverlaySession`]：非模态浮层会话（菜单/下拉/组合框）；
//! 5. [`InputRoutingStage::WidgetCommand`]：控件级命令派发；
//! 6. [`InputRoutingStage::FocusedControl`]：文本输入保护与聚焦控件消费；
//! 7. [`InputRoutingStage::ScopeCapture`]：作用域祖先链 `KeyCapturePolicy` 让渡；
//! 8. [`InputRoutingStage::NavOrRoving`]：框架导航与容器漫游（`Tab`/`F6`/方向键/翻页/激活）；
//! 9. [`InputRoutingStage::ShortcutScope`]：作用域快捷键栈匹配；
//! 10. [`InputRoutingStage::AppFallback`]：未消费后的应用兜底。
//!
//! 所有决策通过 [`InputRoutingPipeline::plan`] 产出强类型 [`RoutingPlan`]，
//! 旧接口 [`InputRoutingPipeline::arbitrate`] 直接委托给 [`InputRoutingPipeline::plan`]。

use smallvec::SmallVec;

/// 统一输入路由管线的十级全序仲裁阶段。
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputRoutingStage {
    /// 第 1 级：引擎调试与瞬态拦截（DevTools、快捷键录制、拖拽取消）。
    EngineTransient,
    /// 第 2 级：模态焦点陷阱捕获（自动拦截 `Tab` / `Esc`，防穿透至底层页面）。
    ModalTrap,
    /// 第 3 级：输入法预编辑（IME）组合态独占。
    ImeCapture,
    /// 第 4 级：非模态浮层键盘会话（弹出菜单、气泡、下拉等）。
    OverlaySession,
    /// 第 5 级：控件级命令派发（Widget Command）。
    WidgetCommand,
    /// 第 6 级：聚焦控件消费与文本输入保护。
    FocusedControl,
    /// 第 7 级：作用域祖先链 `KeyCapturePolicy` 捕获让渡。
    ScopeCapture,
    /// 第 8 级：框架导航与容器漫游（`Tab` / `F6` / 方向键 / 翻页 / 激活）。
    NavOrRoving,
    /// 第 9 级：作用域快捷键栈匹配。
    ShortcutScope,
    /// 第 10 级：应用兜底广播。
    AppFallback,
}

impl InputRoutingStage {
    /// 十级全序仲裁阶段的严格有序清单（优先级从高到低）。
    pub const ALL: [Self; 10] = [
        Self::EngineTransient,
        Self::ModalTrap,
        Self::ImeCapture,
        Self::OverlaySession,
        Self::WidgetCommand,
        Self::FocusedControl,
        Self::ScopeCapture,
        Self::NavOrRoving,
        Self::ShortcutScope,
        Self::AppFallback,
    ];

    /// 返回当前阶段在单一全序管线中的优先级序位（`0` 为最高）。
    #[must_use]
    pub const fn priority_rank(self) -> u8 {
        match self {
            Self::EngineTransient => 0,
            Self::ModalTrap => 1,
            Self::ImeCapture => 2,
            Self::OverlaySession => 3,
            Self::WidgetCommand => 4,
            Self::FocusedControl => 5,
            Self::ScopeCapture => 6,
            Self::NavOrRoving => 7,
            Self::ShortcutScope => 8,
            Self::AppFallback => 9,
        }
    }
}

/// 参与全序仲裁管线的纯值按键语义分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoutedKeyKind {
    /// 无 `Ctrl`/`Alt`/`Meta` 修饰的 `Tab` / `Shift+Tab`。
    Tab,
    /// 无命令修饰键的 `Escape`。
    Escape,
    /// 方向键（`Left`/`Right`/`Up`/`Down`）。
    Arrow,
    /// 首尾跳转键（`Home`/`End`）。
    HomeEnd,
    /// 翻页导航键（`PageUp`/`PageDown`）。
    PageKey,
    /// 语义激活键（`Enter`/`Space`）。
    Activation,
    /// 区域地标切换键（`F6`/`Shift+F6`）。
    F6,
    /// 上下文菜单键（`ContextMenu` / `Shift+F10`）。
    ContextMenu,
    /// 文本编辑保护字符键（可打印字符、退格/删除等）。
    TextCharacter,
    /// 带 `Ctrl`/`Alt`/`Meta` 修饰的快捷键组合或功能键。
    ShortcutChord,
    /// 其余非上述分类按键。
    Other,
}

/// 判定给定纯值键类在当前修饰键下是否属于受保护的文本编辑按键。
///
/// 供 `unbound-app::input_arbiter` 等薄 adapter 复用，避免重复维护判断表。
#[must_use]
pub const fn is_text_edit_protected_key_kind(
    kind: RoutedKeyKind,
    has_ctrl_or_meta: bool,
    has_alt: bool,
) -> bool {
    if has_ctrl_or_meta || has_alt {
        return false;
    }
    matches!(
        kind,
        RoutedKeyKind::TextCharacter
            | RoutedKeyKind::Activation
            | RoutedKeyKind::Arrow
            | RoutedKeyKind::HomeEnd
            | RoutedKeyKind::PageKey
    )
}

/// 统一输入路由仲裁在当前帧采样的状态快照。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct InputRoutingSnapshot {
    /// 是否处于引擎调试或瞬态拦截态（如 DevTools、快捷键录制、拖拽取消）。
    pub engine_transient_active: bool,
    /// 是否存在活跃模态焦点陷阱。
    pub modal_trap_active: bool,
    /// 活跃模态是否吸收 `Escape`（默认关闭或内置轻退模态设为 `true`）。
    pub modal_absorbs_escape: bool,
    /// 输入法是否处于组合预编辑态。
    pub ime_preedit_active: bool,
    /// 是否存在活跃的非模态浮层（弹出菜单、气泡、下拉等）。
    pub overlay_layer_active: bool,
    /// 栈顶浮层是否允许 `Escape` 轻退。
    pub overlay_escape_dismissible: bool,
    /// 当前是否存在可命中的控件级命令（Widget Command）。
    pub widget_command_active: bool,
    /// 当前焦点是否处于文本输入激活态。
    pub text_input_focused: bool,
    /// 当前聚焦控件是否声明参与并消费该按键。
    pub focused_control_active: bool,
    /// 作用域祖先链是否声明捕获当前按键（`KeyCapturePolicy`）。
    pub scope_capture_active: bool,
    /// 当前焦点是否处于导航/漫游作用域或存在可处理导航目标。
    pub nav_or_roving_active: bool,
    /// 作用域快捷键栈是否注册了至少一条绑定。
    pub shortcut_scope_active: bool,
    /// 当前命中的快捷键是否显式豁免于文本输入态阻断。
    pub shortcut_exempt_in_text_input: bool,
}

/// 单一全序仲裁管线产出的强类型路由计划。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RoutingPlan {
    /// 首选执行阶段。
    pub primary: InputRoutingStage,
    /// 当首选阶段未实际消费事件时允许依次回落的后续阶段。
    pub fallback_chain: SmallVec<[InputRoutingStage; 4]>,
    /// 是否阻断未消费事件落入应用兜底（[`InputRoutingStage::AppFallback`]）。
    pub blocks_app_fallback: bool,
    /// 是否阻断随后的文本事件进入应用兜底。
    pub blocks_text_fallback: bool,
}

/// 兼容旧调用方的简化仲裁结果枚举（由 [`InputRoutingPipeline::arbitrate`] 从 [`RoutingPlan`] 投影）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputRoutingDecision {
    /// 命中模态或瞬态捕获，阻止穿透至底层页面。
    ModalTrap,
    /// 命中浮层会话，交由栈顶浮层处理按键或轻退。
    OverlayLayer,
    /// 命中输入法预编辑或文本输入保护，阻断文本编辑键与非豁免快捷键。
    TextInputCapture,
    /// 命中作用域快捷键栈。
    ShortcutScope,
    /// 未被旧 4 级语义直接拦截，放行至后续处理或应用兜底。
    Fallthrough,
}

impl InputRoutingDecision {
    /// 返回对应的 [`InputRoutingStage`]（`Fallthrough` 返回 `None`）。
    #[must_use]
    pub const fn stage(self) -> Option<InputRoutingStage> {
        match self {
            Self::ModalTrap => Some(InputRoutingStage::ModalTrap),
            Self::OverlayLayer => Some(InputRoutingStage::OverlaySession),
            Self::TextInputCapture => Some(InputRoutingStage::FocusedControl),
            Self::ShortcutScope => Some(InputRoutingStage::ShortcutScope),
            Self::Fallthrough => None,
        }
    }

    /// 返回仲裁结果的优先级序位（`0` 为最高，`9` 表示放行至应用兜底）。
    #[must_use]
    pub const fn priority_rank(self) -> u8 {
        match self.stage() {
            Some(stage) => stage.priority_rank(),
            None => InputRoutingStage::AppFallback.priority_rank(),
        }
    }

    /// 是否硬阻断低优先级应用兜底处理（与 [`RoutingPlan::blocks_app_fallback`] 保持严格一致）。
    #[must_use]
    pub const fn blocks_app_fallback(self) -> bool {
        matches!(
            self,
            Self::ModalTrap | Self::OverlayLayer | Self::TextInputCapture
        )
    }

    /// 判定按键类别是否属于框架导航/漫游阶段（第 8 级）候选集合。
    #[must_use]
    const fn is_nav_or_roving_key(key: RoutedKeyKind) -> bool {
        matches!(
            key,
            RoutedKeyKind::Tab
                | RoutedKeyKind::Arrow
                | RoutedKeyKind::HomeEnd
                | RoutedKeyKind::PageKey
                | RoutedKeyKind::Activation
                | RoutedKeyKind::F6
                | RoutedKeyKind::ContextMenu
        )
    }

    /// 判定按键类别在当前快照下是否允许进入作用域快捷键阶段（第 9 级）。
    #[must_use]
    const fn is_shortcut_scope_key(snapshot: &InputRoutingSnapshot, key: RoutedKeyKind) -> bool {
        if matches!(
            key,
            RoutedKeyKind::ShortcutChord | RoutedKeyKind::ContextMenu | RoutedKeyKind::F6
        ) {
            return true;
        }
        (!snapshot.text_input_focused || snapshot.shortcut_exempt_in_text_input)
            && matches!(
                key,
                RoutedKeyKind::TextCharacter
                    | RoutedKeyKind::Activation
                    | RoutedKeyKind::Arrow
                    | RoutedKeyKind::HomeEnd
                    | RoutedKeyKind::PageKey
                    | RoutedKeyKind::Other
            )
    }
}

/// 无状态的统一输入路由单一全序仲裁管线。
#[derive(Clone, Copy, Debug, Default)]
pub struct InputRoutingPipeline;

impl InputRoutingPipeline {
    /// 按十级全序规则计算强类型 [`RoutingPlan`]。
    #[must_use]
    pub fn plan(snapshot: &InputRoutingSnapshot, key: RoutedKeyKind) -> RoutingPlan {
        // 第 1 级：引擎调试与瞬态拦截。
        if snapshot.engine_transient_active {
            return RoutingPlan {
                primary: InputRoutingStage::EngineTransient,
                fallback_chain: SmallVec::new(),
                blocks_app_fallback: true,
                blocks_text_fallback: true,
            };
        }

        // 第 2 级：模态焦点陷阱自动捕获 Tab / Esc，防穿透至底层页面。
        if snapshot.modal_trap_active
            && (matches!(key, RoutedKeyKind::Tab)
                || (matches!(key, RoutedKeyKind::Escape) && snapshot.modal_absorbs_escape))
        {
            return RoutingPlan {
                primary: InputRoutingStage::ModalTrap,
                fallback_chain: SmallVec::new(),
                blocks_app_fallback: true,
                blocks_text_fallback: true,
            };
        }

        // 第 3 级：IME 组合预编辑态独占。
        if snapshot.ime_preedit_active {
            let captured = matches!(
                key,
                RoutedKeyKind::Tab
                    | RoutedKeyKind::Escape
                    | RoutedKeyKind::Arrow
                    | RoutedKeyKind::HomeEnd
                    | RoutedKeyKind::PageKey
                    | RoutedKeyKind::Activation
                    | RoutedKeyKind::TextCharacter
            ) || (matches!(key, RoutedKeyKind::ShortcutChord)
                && !snapshot.shortcut_exempt_in_text_input);

            if captured {
                return RoutingPlan {
                    primary: InputRoutingStage::ImeCapture,
                    fallback_chain: SmallVec::new(),
                    blocks_app_fallback: true,
                    blocks_text_fallback: true,
                };
            }
        }

        // 第 4 级：非模态浮层会话优先处理浮层导航与轻退。
        if snapshot.overlay_layer_active
            && (matches!(
                key,
                RoutedKeyKind::Tab
                    | RoutedKeyKind::Arrow
                    | RoutedKeyKind::HomeEnd
                    | RoutedKeyKind::PageKey
                    | RoutedKeyKind::Activation
            ) || (matches!(key, RoutedKeyKind::Escape) && snapshot.overlay_escape_dismissible))
        {
            return RoutingPlan {
                primary: InputRoutingStage::OverlaySession,
                fallback_chain: SmallVec::new(),
                blocks_app_fallback: true,
                blocks_text_fallback: matches!(key, RoutedKeyKind::Escape | RoutedKeyKind::Tab),
            };
        }

        // 判断文本输入聚焦态是否阻断非豁免快捷键。
        let text_blocks_shortcut = snapshot.text_input_focused
            && matches!(key, RoutedKeyKind::ShortcutChord)
            && !snapshot.shortcut_exempt_in_text_input;

        let nav_key = InputRoutingDecision::is_nav_or_roving_key(key);
        let shortcut_key = InputRoutingDecision::is_shortcut_scope_key(snapshot, key);

        // 第 5 级：控件级命令派发。
        if snapshot.widget_command_active
            && !text_blocks_shortcut
            && matches!(
                key,
                RoutedKeyKind::ShortcutChord
                    | RoutedKeyKind::ContextMenu
                    | RoutedKeyKind::Activation
            )
        {
            let mut fallback = SmallVec::new();
            if snapshot.focused_control_active || snapshot.text_input_focused {
                fallback.push(InputRoutingStage::FocusedControl);
            }
            if snapshot.scope_capture_active {
                fallback.push(InputRoutingStage::ScopeCapture);
            }
            if snapshot.nav_or_roving_active && nav_key {
                fallback.push(InputRoutingStage::NavOrRoving);
            }
            if snapshot.shortcut_scope_active && shortcut_key {
                fallback.push(InputRoutingStage::ShortcutScope);
            }
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::WidgetCommand,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: false,
            };
        }

        // 第 6 级：文本输入保护与聚焦控件消费。
        let text_protected_hit = snapshot.text_input_focused
            && (is_text_edit_protected_key_kind(key, false, false) || text_blocks_shortcut);
        if text_protected_hit {
            let mut fallback = SmallVec::new();
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::FocusedControl,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: true,
            };
        }
        if snapshot.focused_control_active {
            let mut fallback = SmallVec::new();
            if snapshot.scope_capture_active {
                fallback.push(InputRoutingStage::ScopeCapture);
            }
            if snapshot.nav_or_roving_active && nav_key {
                fallback.push(InputRoutingStage::NavOrRoving);
            }
            if snapshot.shortcut_scope_active && shortcut_key {
                fallback.push(InputRoutingStage::ShortcutScope);
            }
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::FocusedControl,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: false,
            };
        }

        // 第 7 级：作用域祖先链 KeyCapturePolicy 捕获让渡。
        if snapshot.scope_capture_active {
            let mut fallback = SmallVec::new();
            if snapshot.nav_or_roving_active && nav_key {
                fallback.push(InputRoutingStage::NavOrRoving);
            }
            if snapshot.shortcut_scope_active && shortcut_key {
                fallback.push(InputRoutingStage::ShortcutScope);
            }
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::ScopeCapture,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: false,
            };
        }

        // 第 8 级：框架导航与容器漫游。
        if snapshot.nav_or_roving_active && nav_key {
            let mut fallback = SmallVec::new();
            if snapshot.shortcut_scope_active && shortcut_key {
                fallback.push(InputRoutingStage::ShortcutScope);
            }
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::NavOrRoving,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: false,
            };
        }

        // 第 9 级：作用域快捷键栈匹配（无文本输入保护时允许单键、激活键与翻页全局快捷键）。
        if snapshot.shortcut_scope_active && shortcut_key {
            let mut fallback = SmallVec::new();
            fallback.push(InputRoutingStage::AppFallback);
            return RoutingPlan {
                primary: InputRoutingStage::ShortcutScope,
                fallback_chain: fallback,
                blocks_app_fallback: false,
                blocks_text_fallback: false,
            };
        }

        // 第 10 级：应用兜底广播。
        RoutingPlan {
            primary: InputRoutingStage::AppFallback,
            fallback_chain: SmallVec::new(),
            blocks_app_fallback: false,
            blocks_text_fallback: false,
        }
    }

    /// 委托给 [`Self::plan`] 计算简化仲裁枚举（保持与既有调用方的过渡一致）。
    #[must_use]
    pub fn arbitrate(snapshot: &InputRoutingSnapshot, key: RoutedKeyKind) -> InputRoutingDecision {
        let plan = Self::plan(snapshot, key);
        match plan.primary {
            InputRoutingStage::EngineTransient | InputRoutingStage::ModalTrap => {
                InputRoutingDecision::ModalTrap
            }
            InputRoutingStage::ImeCapture => InputRoutingDecision::TextInputCapture,
            InputRoutingStage::OverlaySession => InputRoutingDecision::OverlayLayer,
            InputRoutingStage::FocusedControl if snapshot.text_input_focused => {
                InputRoutingDecision::TextInputCapture
            }
            InputRoutingStage::ShortcutScope => InputRoutingDecision::ShortcutScope,
            InputRoutingStage::WidgetCommand
            | InputRoutingStage::FocusedControl
            | InputRoutingStage::ScopeCapture
            | InputRoutingStage::NavOrRoving
            | InputRoutingStage::AppFallback => InputRoutingDecision::Fallthrough,
        }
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
        RoutedKeyKind, is_text_edit_protected_key_kind,
    };

    #[test]
    fn stages_are_strictly_ordered() {
        assert_eq!(
            InputRoutingStage::ALL,
            [
                InputRoutingStage::EngineTransient,
                InputRoutingStage::ModalTrap,
                InputRoutingStage::ImeCapture,
                InputRoutingStage::OverlaySession,
                InputRoutingStage::WidgetCommand,
                InputRoutingStage::FocusedControl,
                InputRoutingStage::ScopeCapture,
                InputRoutingStage::NavOrRoving,
                InputRoutingStage::ShortcutScope,
                InputRoutingStage::AppFallback,
            ]
        );
        for (idx, stage) in InputRoutingStage::ALL.iter().enumerate() {
            assert_eq!(usize::from(stage.priority_rank()), idx);
        }
        assert_eq!(InputRoutingDecision::Fallthrough.priority_rank(), 9);
        assert!(!InputRoutingDecision::Fallthrough.blocks_app_fallback());
    }

    #[test]
    fn engine_transient_preempts_all_other_stages() {
        let snap = InputRoutingSnapshot {
            engine_transient_active: true,
            modal_trap_active: true,
            modal_absorbs_escape: true,
            ime_preedit_active: true,
            overlay_layer_active: true,
            overlay_escape_dismissible: true,
            widget_command_active: true,
            text_input_focused: true,
            focused_control_active: true,
            scope_capture_active: true,
            nav_or_roving_active: true,
            shortcut_scope_active: true,
            shortcut_exempt_in_text_input: true,
        };
        let plan = InputRoutingPipeline::plan(&snap, RoutedKeyKind::Escape);
        assert_eq!(plan.primary, InputRoutingStage::EngineTransient);
        assert!(plan.blocks_app_fallback);
        assert!(plan.blocks_text_fallback);
        assert!(plan.fallback_chain.is_empty());
    }

    #[test]
    fn modal_trap_captures_tab_and_escape_before_ime_and_overlay() {
        let snap = InputRoutingSnapshot {
            modal_trap_active: true,
            modal_absorbs_escape: true,
            ime_preedit_active: true,
            overlay_layer_active: true,
            overlay_escape_dismissible: true,
            text_input_focused: true,
            shortcut_scope_active: true,
            shortcut_exempt_in_text_input: true,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::Tab).primary,
            InputRoutingStage::ModalTrap
        );
        assert_eq!(
            InputRoutingPipeline::arbitrate(&snap, RoutedKeyKind::Tab),
            InputRoutingDecision::ModalTrap
        );
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::Escape).primary,
            InputRoutingStage::ModalTrap
        );
    }

    #[test]
    fn ime_preedit_preempts_overlay_session_and_blocks_non_exempt_chords() {
        let snap = InputRoutingSnapshot {
            ime_preedit_active: true,
            overlay_layer_active: true,
            overlay_escape_dismissible: true,
            text_input_focused: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::Escape).primary,
            InputRoutingStage::ImeCapture
        );
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::Tab).primary,
            InputRoutingStage::ImeCapture
        );
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::Arrow).primary,
            InputRoutingStage::ImeCapture
        );
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::ShortcutChord).primary,
            InputRoutingStage::ImeCapture
        );
    }

    #[test]
    fn overlay_session_captures_before_focused_text_input_when_ime_inactive() {
        let snap = InputRoutingSnapshot {
            overlay_layer_active: true,
            overlay_escape_dismissible: true,
            text_input_focused: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::Escape).primary,
            InputRoutingStage::OverlaySession
        );
        assert_eq!(
            InputRoutingPipeline::arbitrate(&snap, RoutedKeyKind::Escape),
            InputRoutingDecision::OverlayLayer
        );
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::Arrow).primary,
            InputRoutingStage::OverlaySession
        );
        assert_eq!(
            InputRoutingPipeline::plan(&snap, RoutedKeyKind::TextCharacter).primary,
            InputRoutingStage::FocusedControl
        );
    }

    #[test]
    fn widget_command_scope_capture_nav_shortcut_and_fallback_order() {
        let cmd_snap = InputRoutingSnapshot {
            widget_command_active: true,
            focused_control_active: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        let cmd_plan = InputRoutingPipeline::plan(&cmd_snap, RoutedKeyKind::ShortcutChord);
        assert_eq!(cmd_plan.primary, InputRoutingStage::WidgetCommand);
        assert_eq!(
            cmd_plan.fallback_chain.as_slice(),
            &[
                InputRoutingStage::FocusedControl,
                InputRoutingStage::ShortcutScope,
                InputRoutingStage::AppFallback,
            ]
        );

        let scope_snap = InputRoutingSnapshot {
            scope_capture_active: true,
            nav_or_roving_active: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        let scope_plan = InputRoutingPipeline::plan(&scope_snap, RoutedKeyKind::Arrow);
        assert_eq!(scope_plan.primary, InputRoutingStage::ScopeCapture);
        assert_eq!(
            scope_plan.fallback_chain.as_slice(),
            &[
                InputRoutingStage::NavOrRoving,
                InputRoutingStage::ShortcutScope,
                InputRoutingStage::AppFallback,
            ]
        );

        let nav_snap = InputRoutingSnapshot {
            nav_or_roving_active: true,
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::plan(&nav_snap, RoutedKeyKind::PageKey).primary,
            InputRoutingStage::NavOrRoving
        );
        let f6_plan = InputRoutingPipeline::plan(&nav_snap, RoutedKeyKind::F6);
        assert_eq!(f6_plan.primary, InputRoutingStage::NavOrRoving);
        assert_eq!(
            f6_plan.fallback_chain.as_slice(),
            &[
                InputRoutingStage::ShortcutScope,
                InputRoutingStage::AppFallback,
            ]
        );

        let shortcut_snap = InputRoutingSnapshot {
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::plan(&shortcut_snap, RoutedKeyKind::ContextMenu).primary,
            InputRoutingStage::ShortcutScope
        );

        let empty = InputRoutingSnapshot::default();
        let fallback_plan = InputRoutingPipeline::plan(&empty, RoutedKeyKind::Other);
        assert_eq!(fallback_plan.primary, InputRoutingStage::AppFallback);
        assert!(!fallback_plan.blocks_app_fallback);
        assert!(!fallback_plan.blocks_text_fallback);
    }

    #[test]
    fn text_input_blocks_non_exempt_shortcuts_only() {
        let focused = InputRoutingSnapshot {
            text_input_focused: true,
            widget_command_active: true,
            shortcut_scope_active: true,
            shortcut_exempt_in_text_input: false,
            ..InputRoutingSnapshot::default()
        };
        assert_eq!(
            InputRoutingPipeline::plan(&focused, RoutedKeyKind::TextCharacter).primary,
            InputRoutingStage::FocusedControl
        );
        assert_eq!(
            InputRoutingPipeline::arbitrate(&focused, RoutedKeyKind::ShortcutChord),
            InputRoutingDecision::TextInputCapture
        );

        let exempt = InputRoutingSnapshot {
            widget_command_active: false,
            shortcut_exempt_in_text_input: true,
            ..focused
        };
        assert_eq!(
            InputRoutingPipeline::arbitrate(&exempt, RoutedKeyKind::ShortcutChord),
            InputRoutingDecision::ShortcutScope
        );
    }

    #[test]
    fn text_edit_protected_key_kind_respects_modifiers() {
        assert!(is_text_edit_protected_key_kind(
            RoutedKeyKind::TextCharacter,
            false,
            false
        ));
        assert!(is_text_edit_protected_key_kind(
            RoutedKeyKind::Arrow,
            false,
            false
        ));
        assert!(is_text_edit_protected_key_kind(
            RoutedKeyKind::HomeEnd,
            false,
            false
        ));
        assert!(is_text_edit_protected_key_kind(
            RoutedKeyKind::PageKey,
            false,
            false
        ));
        assert!(!is_text_edit_protected_key_kind(
            RoutedKeyKind::TextCharacter,
            true,
            false
        ));
        assert!(!is_text_edit_protected_key_kind(
            RoutedKeyKind::Arrow,
            false,
            true
        ));
        assert!(!is_text_edit_protected_key_kind(
            RoutedKeyKind::Tab,
            false,
            false
        ));
        assert!(!is_text_edit_protected_key_kind(
            RoutedKeyKind::Escape,
            false,
            false
        ));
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
    #[test]
    fn unfocused_single_key_and_page_global_shortcuts_route_to_shortcut_scope() {
        let snap = InputRoutingSnapshot {
            shortcut_scope_active: true,
            ..InputRoutingSnapshot::default()
        };
        for kind in [
            RoutedKeyKind::TextCharacter,
            RoutedKeyKind::Activation,
            RoutedKeyKind::PageKey,
            RoutedKeyKind::Arrow,
            RoutedKeyKind::HomeEnd,
        ] {
            let plan = InputRoutingPipeline::plan(&snap, kind);
            assert_eq!(
                plan.primary,
                InputRoutingStage::ShortcutScope,
                "kind={kind:?}"
            );
            assert_eq!(
                plan.fallback_chain.as_slice(),
                &[InputRoutingStage::AppFallback]
            );
            assert!(!plan.blocks_app_fallback);
        }
    }
}
