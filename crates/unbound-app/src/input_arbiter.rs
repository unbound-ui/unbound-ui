//! 6 级确定性全序键盘输入仲裁器（`InputArbiter`）。
//!
//! 统一接管 `AppRuntime::key_inner_with_consumed` 键盘管线，将窗口内所有竞争键盘事件的
//! 交互层按锁定全序收口至单一纯逻辑仲裁入口：
//! 1. [`KeyArbitrationDecision::EngineDebugAndTransient`]（引擎调试热键、拖拽/框选/AutoScroll `Esc` 取消、快捷键录制态）
//! 2. [`KeyArbitrationDecision::ImeComposition`]（IME 组合预编辑态，独占 `Esc`/`Enter`/方向键/字符键）
//!    - Step 2.8：[`KeyArbitrationDecision::WidgetCommandDispatch`]（受 L0 文本/IME/安全逃生护栏保护的 Widget Command 优先分派，ADR-0119）
//! 3. [`KeyArbitrationDecision::TextEditAndFocusedBubble`]（文本编辑保护态与聚焦节点 → 祖先 `FocusScope` 冒泡）
//!    - Step 3.5：[`KeyArbitrationDecision::ScopeKeyCapture`]（祖先 `FocusScope` `KeyCapturePolicy` 作用域按键让渡）
//! 4. [`KeyArbitrationDecision::FrameworkNavAndOverlayEscape`]（L1 框架托管导航：`Tab`/`F6`/`Roving`/`ContextMenu` 与 3 段浮层 `Esc`）
//! 5. [`KeyArbitrationDecision::ScopedAndGlobalShortcuts`]（沿 `FocusScope` 祖先链由内向外匹配局部快捷键 → 全局快捷键）
//! 6. [`KeyArbitrationDecision::UnfocusedFallbackBroadcast`]（无焦点兜底广播，受模态/浮层阻断约束）

use crate::Modifiers;
use unbound_input::{
    FocusKey, InputRoutingDecision, InputRoutingPipeline, InputRoutingSnapshot, PointerButton,
    RoutedKeyKind, RovingKey,
};

use crate::AppKey;

/// 6 级键盘仲裁器在当前帧采样的交互状态快照。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct InputArbiterSnapshot {
    /// 第 1 级：是否命中引擎调试热键（DevTools / PerformanceMonitor）。
    pub engine_debug_hotkey: bool,
    /// 第 1 级：是否存在进行中的瞬态交互（拖拽 / 框选 / AutoScroll）。
    pub transient_interaction_active: bool,
    /// 第 1 级：是否存在处于按键捕获态的快捷键录制控件。
    pub hotkey_recording: bool,
    /// 第 2 级：输入法（IME）是否处于组合预编辑态（`preedit` 非空）。
    pub ime_preedit_active: bool,
    /// 第 3 级：当前焦点是否处于 `TextInputMode::Active` 文本编辑保护态。
    pub text_input_active: bool,
    /// 第 3 级：当前是否存在可冒泡的逻辑聚焦节点。
    pub has_focused_node: bool,
    /// 第 3.5 级：当前焦点（或活跃窗口）祖先 `FocusScope` 链是否命中 `KeyCapturePolicy` 让渡。
    pub scope_key_capture_active: bool,
    /// 第 4 级：是否存在活跃模态陷阱。
    pub modal_active: bool,
    /// 第 4 级：是否存在可按 `Esc` 关闭的临时浮层（或 OSD）。
    pub escape_dismissible_overlay: bool,
    /// 第 5 级：快捷键引擎是否注册了至少一条绑定。
    pub shortcuts_active: bool,
    /// 第 6 级：无焦点兜底广播是否被模态或全幅覆盖层阻断。
    pub block_unfocused_broadcast: bool,
}

/// 键盘事件经 6 级确定性全序仲裁后的目标阶段。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyArbitrationDecision {
    /// 第 1 级：引擎调试与瞬态交互层。
    EngineDebugAndTransient,
    /// 第 2 级：IME 组合预编辑态独占层。
    ImeComposition,
    /// 第 2.8 级：受 L0 文本/IME/安全逃生护栏保护的组件级语义命令优先分派层（ADR-0119）。
    WidgetCommandDispatch,
    /// 第 3 级：文本编辑保护与聚焦节点冒泡层。
    TextEditAndFocusedBubble,
    /// 第 3.5 级：祖先 `FocusScope` `KeyCapturePolicy` 作用域按键让渡层。
    ScopeKeyCapture,
    /// 第 4 级：L1 框架托管导航与浮层 `Esc` 层。
    FrameworkNavAndOverlayEscape,
    /// 第 5 级：作用域局部快捷键 → 全局快捷键层。
    ScopedAndGlobalShortcuts,
    /// 第 6 级：无焦点兜底广播层。
    UnfocusedFallbackBroadcast,
    /// 已被模态或浮层阻断，丢弃本次无焦点按键。
    Blocked,
}

impl KeyArbitrationDecision {
    /// 返回决策阶段在 6 级全序中的优先级序位（`0` 为最高优先级）。
    #[must_use]
    pub const fn priority_rank(self) -> u8 {
        match self {
            Self::EngineDebugAndTransient => 0,
            Self::ImeComposition => 1,
            Self::WidgetCommandDispatch => 2,
            Self::TextEditAndFocusedBubble => 3,
            Self::ScopeKeyCapture => 4,
            Self::FrameworkNavAndOverlayEscape => 5,
            Self::ScopedAndGlobalShortcuts => 6,
            Self::UnfocusedFallbackBroadcast => 7,
            Self::Blocked => 8,
        }
    }
}

/// 6 级确定性全序键盘输入仲裁器。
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
        if modifiers.ctrl || modifiers.alt || modifiers.meta {
            return false;
        }
        matches!(
            key,
            AppKey::Character(_)
                | AppKey::Space
                | AppKey::Backspace
                | AppKey::Delete
                | AppKey::Enter
                | AppKey::Left
                | AppKey::Right
                | AppKey::Up
                | AppKey::Down
                | AppKey::Home
                | AppKey::End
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

    /// 依据 6 级确定性全序规则判定本次键盘事件的首个命中阶段。
    #[must_use]
    pub const fn resolve_key(
        snapshot: &InputArbiterSnapshot,
        key: AppKey,
        modifiers: Modifiers,
    ) -> KeyArbitrationDecision {
        // 第 1 级：引擎调试热键、瞬态交互取消（Esc）与快捷键录制态。
        if snapshot.engine_debug_hotkey
            || snapshot.hotkey_recording
            || (snapshot.transient_interaction_active && matches!(key, AppKey::Escape))
        {
            return KeyArbitrationDecision::EngineDebugAndTransient;
        }

        // 第 2 级：IME 组合预编辑态独占。
        if snapshot.ime_preedit_active && Self::is_ime_exclusive_key(key, modifiers) {
            return KeyArbitrationDecision::ImeComposition;
        }

        // 第 2.8 级：受 L0 文本/IME/安全逃生护栏保护的 Widget Command 优先分派（ADR-0119）。
        if snapshot.has_focused_node
            && snapshot.shortcuts_active
            && !Self::is_l0_widget_command_blocked(
                snapshot.text_input_active,
                snapshot.ime_preedit_active,
                key,
                modifiers,
            )
        {
            return KeyArbitrationDecision::WidgetCommandDispatch;
        }

        // 第 3 级：文本编辑保护与聚焦节点冒泡。
        if snapshot.has_focused_node {
            return KeyArbitrationDecision::TextEditAndFocusedBubble;
        }

        // 第 3.5 级：祖先 FocusScope 按键捕获让渡。
        if snapshot.scope_key_capture_active {
            return KeyArbitrationDecision::ScopeKeyCapture;
        }

        // 第 4 级：L1 框架托管导航与浮层 Esc。
        if Self::framework_tab_key(key, modifiers).is_some()
            || Self::framework_f6_backwards(key, modifiers).is_some()
            || Self::is_context_menu_key(key, modifiers)
            || (matches!(key, AppKey::Escape) && snapshot.escape_dismissible_overlay)
        {
            return KeyArbitrationDecision::FrameworkNavAndOverlayEscape;
        }

        // 第 5 级：作用域局部快捷键 → 全局快捷键。
        if snapshot.shortcuts_active
            && !Self::should_block_shortcut_in_text_input(
                snapshot.text_input_active,
                key,
                modifiers,
                false,
            )
        {
            return KeyArbitrationDecision::ScopedAndGlobalShortcuts;
        }

        // 第 6 级：无焦点兜底广播（受模态/浮层阻断约束）。
        if snapshot.modal_active || snapshot.block_unfocused_broadcast {
            KeyArbitrationDecision::Blocked
        } else {
            KeyArbitrationDecision::UnfocusedFallbackBroadcast
        }
    }

    /// 判断当前是否处于文本输入保护态（IME 预编辑激活或 `TextInputMode::Active`）。
    #[must_use]
    pub const fn is_text_input_protected(snapshot: &InputArbiterSnapshot) -> bool {
        snapshot.ime_preedit_active || snapshot.text_input_active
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

    /// 将运行时 [`AppKey`] 与 [`Modifiers`] 分类为四级统一输入路由管线的 [`RoutedKeyKind`]。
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
        if Self::is_text_edit_protected_key(key, modifiers) {
            return RoutedKeyKind::TextCharacter;
        }
        if matches!(key, AppKey::F(_)) {
            return RoutedKeyKind::ShortcutChord;
        }
        RoutedKeyKind::Other
    }

    /// 按统一四级单向有序管线（`ModalTrap → OverlayLayer → TextInputCapture → ShortcutScope`）
    /// 仲裁本次键盘输入。
    #[must_use]
    pub const fn arbitrate_routing_pipeline(
        snapshot: &InputRoutingSnapshot,
        key: AppKey,
        modifiers: Modifiers,
    ) -> InputRoutingDecision {
        InputRoutingPipeline::arbitrate(snapshot, Self::classify_routed_key(key, modifiers))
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
    use unbound_input::{FocusKey, RovingKey};

    use unbound_input::PointerButton;

    use crate::input_arbiter::{
        InputArbiter, InputArbiterSnapshot, KeyArbitrationDecision, PointerArbiterSnapshot,
        PointerArbitrationDecision,
    };
    use crate::{AppKey, Modifiers};

    #[test]
    fn enforces_six_level_total_order() {
        let mut snap = InputArbiterSnapshot {
            engine_debug_hotkey: true,
            transient_interaction_active: true,
            hotkey_recording: true,
            ime_preedit_active: true,
            text_input_active: true,
            has_focused_node: true,
            scope_key_capture_active: true,
            modal_active: false,
            escape_dismissible_overlay: true,
            shortcuts_active: true,
            block_unfocused_broadcast: false,
        };
        let mods = Modifiers::default();

        // 第 1 级：引擎调试与瞬态交互层。
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Escape, mods),
            KeyArbitrationDecision::EngineDebugAndTransient
        );
        snap.engine_debug_hotkey = false;
        snap.hotkey_recording = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Escape, mods),
            KeyArbitrationDecision::EngineDebugAndTransient
        );

        // 第 2 级：IME 组合态。
        snap.transient_interaction_active = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Escape, mods),
            KeyArbitrationDecision::ImeComposition
        );

        // 第 3 级：文本编辑保护与聚焦节点冒泡。
        snap.ime_preedit_active = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Character('a'), mods),
            KeyArbitrationDecision::TextEditAndFocusedBubble
        );

        // 第 3.5 级：作用域按键让渡先于第 4 级框架导航。
        snap.has_focused_node = false;
        snap.text_input_active = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Tab, mods),
            KeyArbitrationDecision::ScopeKeyCapture
        );

        // 第 4 级：无聚焦节点且未命中让渡时，L1 框架导航与浮层 Esc 接管。
        snap.scope_key_capture_active = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Tab, mods),
            KeyArbitrationDecision::FrameworkNavAndOverlayEscape
        );
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Escape, mods),
            KeyArbitrationDecision::FrameworkNavAndOverlayEscape
        );

        // 第 5 级：作用域局部快捷键 → 全局快捷键。
        snap.escape_dismissible_overlay = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Character('k'), mods),
            KeyArbitrationDecision::ScopedAndGlobalShortcuts
        );

        // 第 6 级：无焦点兜底广播与模态阻断。
        snap.shortcuts_active = false;
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Character('k'), mods),
            KeyArbitrationDecision::UnfocusedFallbackBroadcast
        );
        snap.modal_active = true;
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Character('k'), mods),
            KeyArbitrationDecision::Blocked
        );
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

        // 5. resolve_key 在通过 L0 护栏时返回 WidgetCommandDispatch，且优先级严格位于 IME 与 Step 3 之间。
        let snap = InputArbiterSnapshot {
            has_focused_node: true,
            text_input_active: true,
            shortcuts_active: true,
            ..InputArbiterSnapshot::default()
        };
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Character('c'), ctrl),
            KeyArbitrationDecision::WidgetCommandDispatch
        );
        assert_eq!(
            InputArbiter::resolve_key(&snap, AppKey::Character('a'), bare),
            KeyArbitrationDecision::TextEditAndFocusedBubble
        );
        assert!(
            KeyArbitrationDecision::ImeComposition.priority_rank()
                < KeyArbitrationDecision::WidgetCommandDispatch.priority_rank()
        );
        assert!(
            KeyArbitrationDecision::WidgetCommandDispatch.priority_rank()
                < KeyArbitrationDecision::TextEditAndFocusedBubble.priority_rank()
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
