//! 统一十级全序键盘输入仲裁薄适配器（`InputArbiter`）。
//!
//! 统一接管 `AppRuntime::key_inner_with_consumed` 键盘管线，将窗口内 [`AppKey`] / [`Modifiers`] /
//! 宿主状态翻译为 [`InputRoutingSnapshot`] 与 [`RoutedKeyKind`]，并直接委托给
//! `unbound_input::InputRoutingPipeline::plan` 产出单一强类型 [`RoutingPlan`]：
//! 1. [`InputRoutingStage::EngineTransient`]（引擎调试热键、拖拽/框选/AutoScroll `Esc` 取消、快捷键录制态）
//! 2. [`InputRoutingStage::ModalTrap`]（模态焦点陷阱自动捕获 `Tab` / `Esc`）
//! 3. [`InputRoutingStage::ImeCapture`]（IME 组合预编辑态，独占 `Esc`/`Enter`/方向键/字符键）
//! 4. [`InputRoutingStage::OverlaySession`]（非模态浮层键盘会话与轻退）
//! 5. [`InputRoutingStage::WidgetCommand`]（受 L0 文本/IME/安全逃生护栏保护的 Widget Command 优先分派，ADR-0119）
//! 6. [`InputRoutingStage::FocusedControl`]（文本编辑保护态与聚焦节点 → 祖先 `FocusScope` 冒泡）
//! 7. [`InputRoutingStage::ScopeCapture`]（祖先 `FocusScope` `KeyCapturePolicy` 作用域按键让渡）
//! 8. [`InputRoutingStage::NavOrRoving`]（L1 框架托管导航：`Tab`/`F6`/`Roving`/`ContextMenu` 与翻页/激活）
//! 9. [`InputRoutingStage::ShortcutScope`]（沿 `FocusScope` 祖先链由内向外匹配局部快捷键 → 全局快捷键）
//! 10. [`InputRoutingStage::AppFallback`]（无焦点兜底广播，受 `blocks_app_fallback` 约束）

use crate::Modifiers;
use unbound_input::{
    FocusKey, InputRoutingPipeline, InputRoutingSnapshot, PointerButton, RoutedKeyKind,
    RoutingPlan, RovingKey, is_text_edit_protected_key_kind,
};

use crate::AppKey;

/// 构造统一十级全序键盘仲裁的单一真相源快照（[`InputRoutingSnapshot`]）。
///
/// 由 `InputArbiter` 与 `keyboard_dispatch` 共享，彻底消除重复快照构造逻辑。
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "maps flat key-routing state flags directly into InputRoutingSnapshot"
)]
pub const fn build_key_routing_snapshot(
    engine_transient_active: bool,
    modal_trap_active: bool,
    modal_absorbs_escape: bool,
    ime_preedit_active: bool,
    overlay_layer_active: bool,
    overlay_escape_dismissible: bool,
    text_input_focused: bool,
    focused_control_active: bool,
    scope_capture_active: bool,
    shortcut_scope_active: bool,
    key: AppKey,
    modifiers: Modifiers,
) -> InputRoutingSnapshot {
    let shortcut_exempt_in_text_input = !InputArbiter::should_block_shortcut_in_text_input(
        text_input_focused,
        key,
        modifiers,
        false,
    );
    let widget_command_active = focused_control_active
        && shortcut_scope_active
        && !InputArbiter::is_l0_widget_command_blocked(
            text_input_focused,
            ime_preedit_active,
            key,
            modifiers,
        );
    let nav_or_roving_active = InputArbiter::framework_tab_key(key, modifiers).is_some()
        || InputArbiter::framework_f6_backwards(key, modifiers).is_some()
        || InputArbiter::framework_roving_key(key, modifiers).is_some()
        || InputArbiter::is_context_menu_key(key, modifiers)
        || matches!(
            InputArbiter::classify_routed_key(key, modifiers),
            RoutedKeyKind::PageKey | RoutedKeyKind::HomeEnd | RoutedKeyKind::Activation
        );
    InputRoutingSnapshot {
        engine_transient_active,
        modal_trap_active,
        modal_absorbs_escape,
        ime_preedit_active,
        overlay_layer_active,
        overlay_escape_dismissible,
        widget_command_active,
        text_input_focused,
        focused_control_active,
        scope_capture_active,
        nav_or_roving_active,
        shortcut_scope_active,
        shortcut_exempt_in_text_input,
    }
}

/// 统一十级全序键盘输入仲裁薄适配器（委托 [`InputRoutingPipeline::plan`]）。
#[derive(Clone, Copy, Debug, Default)]
pub struct InputArbiter;

impl InputArbiter {
    /// 判断按键在 IME 组合预编辑态（第 2 级）下是否应由 IME 独占消费。
    #[must_use]
    pub const fn is_ime_exclusive_key(key: AppKey, modifiers: Modifiers) -> bool {
        if modifiers.ctrl || modifiers.alt || modifiers.meta {
            return false;
        }
        matches!(
            key,
            AppKey::Escape
                | AppKey::Enter
                | AppKey::Tab
                | AppKey::Backspace
                | AppKey::Delete
                | AppKey::Left
                | AppKey::Right
                | AppKey::Up
                | AppKey::Down
                | AppKey::Home
                | AppKey::End
                | AppKey::PageUp
                | AppKey::PageDown
                | AppKey::Space
                | AppKey::Character(_)
        )
    }

    /// 判断按键是否属于文本编辑保护键（裸字符、`Shift+字符`、空格及基础编辑/导航键）。
    ///
    /// 在 `TextInputMode::Active` 下此类按键应优先留给聚焦文本控件，防止被单键快捷键截胡；
    /// `Escape` 与带 `Ctrl`/`Alt`/`Meta` 的非裸编辑命令不被视为裸保护键。
    #[must_use]
    pub const fn is_text_edit_protected_key(key: AppKey, modifiers: Modifiers) -> bool {
        is_text_edit_protected_key_kind(
            Self::classify_routed_key(key, modifiers),
            modifiers.ctrl || modifiers.meta,
            modifiers.alt,
        )
    }

    /// 判断在 `TextInputMode::Active` 文本编辑态下，快捷键阶段（第 5 级）是否应拦截该按键。
    ///
    /// - 裸字符、`Shift+字符`、空格及裸编辑导航键一律拦截（除非显式声明 `allow_in_text_input`）；
    /// - 携带 `Ctrl`/`Alt`/`Meta` 的组合命令允许进入快捷键匹配。
    #[must_use]
    pub const fn should_block_shortcut_in_text_input(
        text_input_active: bool,
        key: AppKey,
        modifiers: Modifiers,
        allow_in_text_input: bool,
    ) -> bool {
        if !text_input_active || allow_in_text_input {
            return false;
        }
        Self::is_text_edit_protected_key(key, modifiers)
    }

    /// 判断 L0 文本/IME/安全逃生护栏是否应阻断 Step 3 之前的 Widget Command 优先分派（ADR-0119）。
    ///
    /// - IME 组合预编辑态（`ime_preedit_active == true`）：无条件阻断全部命令，避免破坏输入法候选；
    /// - 无 `Ctrl`/`Alt`/`Meta` 修饰的 `Tab` / `Shift+Tab`：永远属于 L0 焦点遍历或编辑缩进通道，
    ///   绝不允许被无修饰单键快捷键劫持；
    /// - 文本编辑激活态（`text_input_active == true`）：阻断全部文本编辑保护键（裸字符、`Shift+字符`、
    ///   空格、退格/删除、方向键、`Home`/`End`、`Enter`）以及裸 `Escape` 安全逃生键。
    #[must_use]
    pub const fn is_l0_widget_command_blocked(
        text_input_active: bool,
        ime_preedit_active: bool,
        key: AppKey,
        modifiers: Modifiers,
    ) -> bool {
        if ime_preedit_active {
            return true;
        }
        let has_command_mod = modifiers.ctrl || modifiers.alt || modifiers.meta;
        if !has_command_mod && matches!(key, AppKey::Tab) {
            return true;
        }
        if text_input_active
            && !has_command_mod
            && (Self::is_text_edit_protected_key(key, modifiers) || matches!(key, AppKey::Escape))
        {
            return true;
        }
        false
    }

    /// 解析 L1 框架托管的 `Tab` / `Shift+Tab` 导航键。
    ///
    /// 严格要求 `!ctrl && !alt && !meta`，确保 `Ctrl+Tab` / `Alt+Tab` 不会被误劫持。
    #[must_use]
    pub const fn framework_tab_key(key: AppKey, modifiers: Modifiers) -> Option<FocusKey> {
        if modifiers.ctrl || modifiers.alt || modifiers.meta {
            return None;
        }
        match key {
            AppKey::Tab if modifiers.shift => Some(FocusKey::ShiftTab),
            AppKey::Tab => Some(FocusKey::Tab),
            _ => None,
        }
    }

    /// 解析 L1 框架托管的 `F6` / `Shift+F6` 地标导航键，返回 `Some(backwards)`。
    #[must_use]
    pub const fn framework_f6_backwards(key: AppKey, modifiers: Modifiers) -> Option<bool> {
        if modifiers.ctrl || modifiers.alt || modifiers.meta {
            return None;
        }
        match key {
            AppKey::F(6) => Some(modifiers.shift),
            _ => None,
        }
    }

    /// 判断是否为上下文菜单触发键（`AppKey::ContextMenu` 或 `Shift+F10`）。
    #[must_use]
    pub const fn is_context_menu_key(key: AppKey, modifiers: Modifiers) -> bool {
        if modifiers.ctrl || modifiers.alt || modifiers.meta {
            return false;
        }
        matches!(key, AppKey::ContextMenu) || (modifiers.shift && matches!(key, AppKey::F(10)))
    }

    /// 解析 L1 框架托管的 `RovingPolicy` 漫游方向键（严格无修饰键）。
    #[must_use]
    pub const fn framework_roving_key(key: AppKey, modifiers: Modifiers) -> Option<RovingKey> {
        if modifiers.ctrl || modifiers.alt || modifiers.meta || modifiers.shift {
            return None;
        }
        match key {
            AppKey::Left => Some(RovingKey::Left),
            AppKey::Right => Some(RovingKey::Right),
            AppKey::Up => Some(RovingKey::Up),
            AppKey::Down => Some(RovingKey::Down),
            AppKey::Home => Some(RovingKey::Home),
            AppKey::End => Some(RovingKey::End),
            _ => None,
        }
    }

    /// 判断按键是否满足 Step 3.5 `KeyCapturePolicy::CAPTURE_ARROWS`（不含 `Ctrl`/`Alt`/`Meta`）。
    #[must_use]
    pub const fn is_arrow_capture_key(key: AppKey, modifiers: Modifiers) -> bool {
        if modifiers.ctrl || modifiers.alt || modifiers.meta {
            return false;
        }
        matches!(
            key,
            AppKey::Left | AppKey::Right | AppKey::Up | AppKey::Down
        )
    }

    /// 判断按键是否满足 Step 3.5 `KeyCapturePolicy::CAPTURE_PAGE_KEYS`（`Home`/`End`/`PageUp`/`PageDown`）。
    ///
    /// - `PageUp` / `PageDown`：不含 `Ctrl`/`Alt`/`Meta`（允许裸按与 `Shift` 扩展选区）；
    /// - `Home` / `End`：不含 `Alt`/`Meta`（允许裸按、`Shift` 与 `Ctrl` 组合）。
    #[must_use]
    pub const fn is_page_capture_key(key: AppKey, modifiers: Modifiers) -> bool {
        if modifiers.alt || modifiers.meta {
            return false;
        }
        match key {
            AppKey::PageUp | AppKey::PageDown => !modifiers.ctrl,
            AppKey::Home | AppKey::End => true,
            _ => false,
        }
    }

    /// 判断按键是否满足 Step 3.5 `KeyCapturePolicy::TYPE_TO_FILTER` 严格门控：
    /// 仅在 `TextInputMode::None`、`!ime_preedit_active` 且无 `Ctrl`/`Alt`/`Meta` 时匹配可打印字符。
    #[must_use]
    pub const fn is_type_to_filter_key(
        key: AppKey,
        modifiers: Modifiers,
        text_input_active: bool,
        ime_preedit_active: bool,
    ) -> bool {
        if text_input_active
            || ime_preedit_active
            || modifiers.ctrl
            || modifiers.alt
            || modifiers.meta
        {
            return false;
        }
        matches!(key, AppKey::Character(ch) if !matches!(ch, '\u{0000}'..='\u{001f}' | '\u{007f}'..='\u{009f}'))
    }

    /// 校验外部无障碍动作是否被活动模态门禁允许（ADR-0109）：
    /// - 无活动模态时放行全部目标；
    /// - 存在活动模态时仅放行属于该模态子树内的目标节点，彻底拒绝背景子树击穿。
    #[must_use]
    pub const fn allows_a11y_target(top_modal_node: Option<u64>, target_in_modal: bool) -> bool {
        match top_modal_node {
            Some(_) => target_in_modal,
            None => true,
        }
    }

    /// 判断鼠标按键按下在快捷键录制态（Step 1）下是否应被直接捕获。
    ///
    /// - 非左键（中键、右键、侧键等）一律可直接录制；
    /// - 携带修饰键（`Ctrl`/`Alt`/`Shift`/`Meta`）的左键组合可录制；
    /// - 裸左键留给控件自身点击（切换录制态、点击清除按钮或点击外部失焦）。
    #[must_use]
    pub const fn allows_hotkey_pointer_record(button: PointerButton, modifiers: Modifiers) -> bool {
        !matches!(button, PointerButton::Left)
            || modifiers.ctrl
            || modifiers.alt
            || modifiers.shift
            || modifiers.meta
    }

    /// 依据确定性仲裁规则判定指针按下事件的优先阶段（Step 1 录制态 → Step 2 快捷键 → 常规派发）。
    #[must_use]
    pub const fn resolve_pointer_down(
        snapshot: &PointerArbiterSnapshot,
        button: PointerButton,
        modifiers: Modifiers,
    ) -> PointerArbitrationDecision {
        if snapshot.hotkey_recording && Self::allows_hotkey_pointer_record(button, modifiers) {
            return PointerArbitrationDecision::HotkeyRecording;
        }
        if snapshot.shortcuts_active && !snapshot.ime_preedit_active {
            return PointerArbitrationDecision::ShortcutMatch;
        }
        PointerArbitrationDecision::NormalDispatch
    }

    /// 依据确定性仲裁规则判定滚轮事件的优先阶段（Step 1 录制态 → Step 2 快捷键 → 常规滚动/派发）。
    #[must_use]
    pub const fn resolve_wheel(snapshot: &PointerArbiterSnapshot) -> PointerArbitrationDecision {
        if snapshot.hotkey_recording {
            return PointerArbitrationDecision::HotkeyRecording;
        }
        if snapshot.overlay_blocks_input {
            return PointerArbitrationDecision::NormalDispatch;
        }
        if snapshot.shortcuts_active && !snapshot.ime_preedit_active {
            return PointerArbitrationDecision::ShortcutMatch;
        }
        PointerArbitrationDecision::NormalDispatch
    }

    /// 将运行时 [`AppKey`] 与 [`Modifiers`] 分类为统一十级输入路由管线的 [`RoutedKeyKind`]。
    #[must_use]
    pub const fn classify_routed_key(key: AppKey, modifiers: Modifiers) -> RoutedKeyKind {
        let has_command_mod = modifiers.ctrl || modifiers.alt || modifiers.meta;
        if Self::framework_tab_key(key, modifiers).is_some() {
            return RoutedKeyKind::Tab;
        }
        if !has_command_mod && matches!(key, AppKey::Escape) {
            return RoutedKeyKind::Escape;
        }
        if has_command_mod {
            return RoutedKeyKind::ShortcutChord;
        }
        if Self::framework_f6_backwards(key, modifiers).is_some() {
            return RoutedKeyKind::F6;
        }
        if Self::is_context_menu_key(key, modifiers) {
            return RoutedKeyKind::ContextMenu;
        }
        match key {
            AppKey::Left | AppKey::Right | AppKey::Up | AppKey::Down => RoutedKeyKind::Arrow,
            AppKey::Home | AppKey::End => RoutedKeyKind::HomeEnd,
            AppKey::PageUp | AppKey::PageDown => RoutedKeyKind::PageKey,
            AppKey::Enter | AppKey::Space => RoutedKeyKind::Activation,
            AppKey::Character(_) | AppKey::Backspace | AppKey::Delete => {
                RoutedKeyKind::TextCharacter
            }
            AppKey::F(_) => RoutedKeyKind::ShortcutChord,
            _ => RoutedKeyKind::Other,
        }
    }

    /// 按统一十级全序仲裁管线计算当前键盘事件的强类型 [`RoutingPlan`]。
    #[must_use]
    pub fn plan_key(
        snapshot: &InputRoutingSnapshot,
        key: AppKey,
        modifiers: Modifiers,
    ) -> RoutingPlan {
        InputRoutingPipeline::plan(snapshot, Self::classify_routed_key(key, modifiers))
    }
}

/// 指针与滚轮输入仲裁器在当前帧采样的交互状态快照。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PointerArbiterSnapshot {
    /// 第 1 级：是否存在处于录制态的快捷键录制控件。
    pub hotkey_recording: bool,
    /// 输入法（IME）是否处于组合预编辑态。
    pub ime_preedit_active: bool,
    /// 快捷键引擎是否注册了至少一条绑定。
    pub shortcuts_active: bool,
    /// 当前位置是否被窗口内容覆盖层阻断背景滚轮输入。
    pub overlay_blocks_input: bool,
}

/// 指针与滚轮事件经确定性仲裁后的优先处理阶段。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerArbitrationDecision {
    /// 第 1 级：由快捷键录制控件直接捕获为鼠标/滚轮绑定。
    HotkeyRecording,
    /// 第 2 级：先馈送至统一快捷键引擎仲裁，命中即停止传播。
    ShortcutMatch,
    /// 第 3 级：常规路由、挂载控件与滚动区派发。
    NormalDispatch,
}

#[cfg(test)]
mod tests {
    use unbound_input::{FocusKey, InputRoutingStage, PointerButton, RovingKey};

    use crate::input_arbiter::{
        InputArbiter, PointerArbiterSnapshot, PointerArbitrationDecision,
        build_key_routing_snapshot,
    };
    use crate::{AppKey, Modifiers};

    #[test]
    fn enforces_ten_stage_routing_plan_order() {
        let mods = Modifiers::default();

        // 第 1 级：引擎调试与瞬态交互层。
        let s1 = build_key_routing_snapshot(
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            AppKey::Escape,
            mods,
        );
        let p1 = InputArbiter::plan_key(&s1, AppKey::Escape, mods);
        assert_eq!(p1.primary, InputRoutingStage::EngineTransient);
        assert!(p1.blocks_app_fallback);
        assert!(p1.blocks_text_fallback);

        // 第 2 级：模态焦点陷阱捕获 Tab / Esc。
        let s2 = build_key_routing_snapshot(
            false,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            AppKey::Escape,
            mods,
        );
        let p2 = InputArbiter::plan_key(&s2, AppKey::Escape, mods);
        assert_eq!(p2.primary, InputRoutingStage::ModalTrap);
        assert!(p2.blocks_app_fallback);

        // 第 3 级：无模态时 IME 组合态独占。
        let s3 = build_key_routing_snapshot(
            false,
            false,
            false,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            AppKey::Escape,
            mods,
        );
        let p3 = InputArbiter::plan_key(&s3, AppKey::Escape, mods);
        assert_eq!(p3.primary, InputRoutingStage::ImeCapture);
        assert!(p3.blocks_text_fallback);

        // 第 4 级：无 IME 时非模态浮层会话拦截可轻退 Esc。
        let s4 = build_key_routing_snapshot(
            false,
            false,
            false,
            false,
            true,
            true,
            true,
            true,
            true,
            true,
            AppKey::Escape,
            mods,
        );
        let p4 = InputArbiter::plan_key(&s4, AppKey::Escape, mods);
        assert_eq!(p4.primary, InputRoutingStage::OverlaySession);

        // 第 6 级：文本编辑保护与聚焦节点冒泡。
        let s6 = build_key_routing_snapshot(
            false,
            false,
            false,
            false,
            false,
            false,
            true,
            true,
            true,
            true,
            AppKey::Character('a'),
            mods,
        );
        let p6 = InputArbiter::plan_key(&s6, AppKey::Character('a'), mods);
        assert_eq!(p6.primary, InputRoutingStage::FocusedControl);
        assert!(p6.blocks_text_fallback);

        // 第 7 级：作用域按键让渡先于第 8 级框架导航。
        let s7 = build_key_routing_snapshot(
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            true,
            true,
            AppKey::Tab,
            mods,
        );
        let p7 = InputArbiter::plan_key(&s7, AppKey::Tab, mods);
        assert_eq!(p7.primary, InputRoutingStage::ScopeCapture);

        // 第 8 级：无聚焦节点且未命中让渡时，L1 框架导航接管 Tab / F6。
        let s8 = build_key_routing_snapshot(
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            true,
            AppKey::Tab,
            mods,
        );
        let p8 = InputArbiter::plan_key(&s8, AppKey::Tab, mods);
        assert_eq!(p8.primary, InputRoutingStage::NavOrRoving);

        // 第 9 级：作用域局部快捷键 → 全局快捷键。
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let s9 = build_key_routing_snapshot(
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            true,
            AppKey::Character('k'),
            ctrl,
        );
        let p9 = InputArbiter::plan_key(&s9, AppKey::Character('k'), ctrl);
        assert_eq!(p9.primary, InputRoutingStage::ShortcutScope);

        // 第 10 级：无焦点兜底广播。
        let s10 = build_key_routing_snapshot(
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            AppKey::Character('k'),
            mods,
        );
        let p10 = InputArbiter::plan_key(&s10, AppKey::Character('k'), mods);
        assert_eq!(p10.primary, InputRoutingStage::AppFallback);
        assert!(!p10.blocks_app_fallback);
    }

    #[test]
    fn tab_requires_no_ctrl_alt_meta_and_f6_and_context_menu_are_classified() {
        let bare = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };

        assert_eq!(
            InputArbiter::framework_tab_key(AppKey::Tab, bare),
            Some(FocusKey::Tab)
        );
        assert_eq!(
            InputArbiter::framework_tab_key(AppKey::Tab, shift),
            Some(FocusKey::ShiftTab)
        );
        assert_eq!(InputArbiter::framework_tab_key(AppKey::Tab, ctrl), None);
        assert_eq!(InputArbiter::framework_tab_key(AppKey::Tab, alt), None);

        assert_eq!(
            InputArbiter::framework_f6_backwards(AppKey::F(6), bare),
            Some(false)
        );
        assert_eq!(
            InputArbiter::framework_f6_backwards(AppKey::F(6), shift),
            Some(true)
        );
        assert_eq!(
            InputArbiter::framework_f6_backwards(AppKey::F(6), ctrl),
            None
        );

        assert!(InputArbiter::is_context_menu_key(AppKey::ContextMenu, bare));
        assert!(InputArbiter::is_context_menu_key(AppKey::F(10), shift));
        assert!(!InputArbiter::is_context_menu_key(AppKey::F(10), bare));

        assert_eq!(
            InputArbiter::framework_roving_key(AppKey::Right, bare),
            Some(RovingKey::Right)
        );
        assert_eq!(
            InputArbiter::framework_roving_key(AppKey::Right, shift),
            None
        );
    }

    #[test]
    fn text_input_protection_blocks_bare_chars_but_allows_ctrl_shortcuts() {
        let bare = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };

        assert!(InputArbiter::should_block_shortcut_in_text_input(
            true,
            AppKey::Character('k'),
            bare,
            false
        ));
        assert!(InputArbiter::should_block_shortcut_in_text_input(
            true,
            AppKey::Character('K'),
            shift,
            false
        ));
        assert!(!InputArbiter::should_block_shortcut_in_text_input(
            true,
            AppKey::Character('k'),
            bare,
            true
        ));
        assert!(!InputArbiter::should_block_shortcut_in_text_input(
            true,
            AppKey::Character('s'),
            ctrl,
            false
        ));
        assert!(!InputArbiter::should_block_shortcut_in_text_input(
            true,
            AppKey::Escape,
            bare,
            false
        ));
    }

    #[test]
    fn l0_guardrail_blocks_text_ime_tab_escape_and_allows_command_chords() {
        let bare = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };

        // 1. IME 组合态下阻断一切按键（含 Ctrl+C）。
        assert!(InputArbiter::is_l0_widget_command_blocked(
            true,
            true,
            AppKey::Character('c'),
            ctrl
        ));
        assert!(InputArbiter::is_l0_widget_command_blocked(
            false,
            true,
            AppKey::F(3),
            bare
        ));

        // 2. 文本编辑态下阻断裸字符、Shift+字符、基础光标/退格、Enter、Tab 与 Escape。
        for key in [
            AppKey::Character('a'),
            AppKey::Space,
            AppKey::Backspace,
            AppKey::Delete,
            AppKey::Left,
            AppKey::Right,
            AppKey::Up,
            AppKey::Down,
            AppKey::Home,
            AppKey::End,
            AppKey::Enter,
            AppKey::Tab,
            AppKey::Escape,
        ] {
            assert!(
                InputArbiter::is_l0_widget_command_blocked(true, false, key, bare),
                "text edit must block bare {key:?}"
            );
            assert!(
                InputArbiter::is_l0_widget_command_blocked(true, false, key, shift),
                "text edit must block shift+{key:?}"
            );
        }

        // 3. 文本编辑态下放行带 Ctrl/Alt 修饰命令与功能键（如 Ctrl+C、Alt+F8、F3）。
        assert!(!InputArbiter::is_l0_widget_command_blocked(
            true,
            false,
            AppKey::Character('c'),
            ctrl
        ));
        assert!(!InputArbiter::is_l0_widget_command_blocked(
            true,
            false,
            AppKey::F(8),
            alt
        ));
        assert!(!InputArbiter::is_l0_widget_command_blocked(
            true,
            false,
            AppKey::F(3),
            bare
        ));
        assert!(!InputArbiter::is_l0_widget_command_blocked(
            true,
            false,
            AppKey::Tab,
            ctrl
        ));

        // 4. 非文本编辑态下仍保护裸 Tab / Shift+Tab，但放行方向键、Space 与功能键进入 Widget Command。
        assert!(InputArbiter::is_l0_widget_command_blocked(
            false,
            false,
            AppKey::Tab,
            bare
        ));
        assert!(InputArbiter::is_l0_widget_command_blocked(
            false,
            false,
            AppKey::Tab,
            shift
        ));
        assert!(!InputArbiter::is_l0_widget_command_blocked(
            false,
            false,
            AppKey::Down,
            bare
        ));
        assert!(!InputArbiter::is_l0_widget_command_blocked(
            false,
            false,
            AppKey::Space,
            bare
        ));
        assert!(!InputArbiter::is_l0_widget_command_blocked(
            false,
            false,
            AppKey::Escape,
            bare
        ));

        // 5. plan_key 在通过 L0 护栏时返回 WidgetCommand，且优先级严格位于 IME 与 FocusedControl 之间。
        let snap_ctrl_c = build_key_routing_snapshot(
            false,
            false,
            false,
            false,
            false,
            false,
            true,
            true,
            false,
            true,
            AppKey::Character('c'),
            ctrl,
        );
        let snap_bare_a = build_key_routing_snapshot(
            false,
            false,
            false,
            false,
            false,
            false,
            true,
            true,
            false,
            true,
            AppKey::Character('a'),
            bare,
        );
        assert_eq!(
            InputArbiter::plan_key(&snap_ctrl_c, AppKey::Character('c'), ctrl).primary,
            InputRoutingStage::WidgetCommand
        );
        assert_eq!(
            InputArbiter::plan_key(&snap_bare_a, AppKey::Character('a'), bare).primary,
            InputRoutingStage::FocusedControl
        );
        assert!(
            InputRoutingStage::ImeCapture.priority_rank()
                < InputRoutingStage::WidgetCommand.priority_rank()
        );
        assert!(
            InputRoutingStage::WidgetCommand.priority_rank()
                < InputRoutingStage::FocusedControl.priority_rank()
        );
    }

    #[test]
    fn pointer_and_wheel_arbitration_orders_recording_before_shortcuts_and_normal() {
        let bare = Modifiers::default();
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };

        assert!(!InputArbiter::allows_hotkey_pointer_record(
            PointerButton::Left,
            bare
        ));
        assert!(InputArbiter::allows_hotkey_pointer_record(
            PointerButton::Left,
            ctrl
        ));
        assert!(InputArbiter::allows_hotkey_pointer_record(
            PointerButton::Middle,
            bare
        ));
        assert!(InputArbiter::allows_hotkey_pointer_record(
            PointerButton::Right,
            bare
        ));

        let mut snap = PointerArbiterSnapshot {
            hotkey_recording: true,
            ime_preedit_active: false,
            shortcuts_active: true,
            overlay_blocks_input: false,
        };
        // 录制态下非左键直接拦截录制，裸左键退回常规派发/快捷键流程。
        assert_eq!(
            InputArbiter::resolve_pointer_down(&snap, PointerButton::Middle, bare),
            PointerArbitrationDecision::HotkeyRecording
        );
        assert_eq!(
            InputArbiter::resolve_pointer_down(&snap, PointerButton::Left, bare),
            PointerArbitrationDecision::ShortcutMatch
        );
        assert_eq!(
            InputArbiter::resolve_wheel(&snap),
            PointerArbitrationDecision::HotkeyRecording
        );

        // 非录制态且 IME 激活时阻断鼠标/滚轮快捷键，退回常规派发。
        snap.hotkey_recording = false;
        snap.ime_preedit_active = true;
        assert_eq!(
            InputArbiter::resolve_pointer_down(&snap, PointerButton::Middle, bare),
            PointerArbitrationDecision::NormalDispatch
        );
        assert_eq!(
            InputArbiter::resolve_wheel(&snap),
            PointerArbitrationDecision::NormalDispatch
        );

        // 非录制态、非 IME 且覆盖层阻断滚轮时退回常规派发；未阻断时进入快捷键仲裁。
        snap.ime_preedit_active = false;
        snap.overlay_blocks_input = true;
        assert_eq!(
            InputArbiter::resolve_wheel(&snap),
            PointerArbitrationDecision::NormalDispatch
        );
        snap.overlay_blocks_input = false;
        assert_eq!(
            InputArbiter::resolve_wheel(&snap),
            PointerArbitrationDecision::ShortcutMatch
        );
    }
}
