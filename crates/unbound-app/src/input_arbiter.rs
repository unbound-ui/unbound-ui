use crate::Modifiers;
use unbound_input::{
    FocusKey, InputRoutingPipeline, InputRoutingSnapshot, PointerButton, RoutedKeyKind,
    RoutingPlan, RovingKey, is_text_edit_protected_key_kind,
};

use crate::AppKey;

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

#[derive(Clone, Copy, Debug, Default)]
pub struct InputArbiter;

impl InputArbiter {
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

    #[must_use]
    pub const fn is_text_edit_protected_key(key: AppKey, modifiers: Modifiers) -> bool {
        is_text_edit_protected_key_kind(
            Self::classify_routed_key(key, modifiers),
            modifiers.ctrl || modifiers.meta,
            modifiers.alt,
        )
    }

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

    #[must_use]
    pub const fn is_context_menu_key(key: AppKey, modifiers: Modifiers) -> bool {
        if modifiers.ctrl || modifiers.alt || modifiers.meta {
            return false;
        }
        matches!(key, AppKey::ContextMenu) || (modifiers.shift && matches!(key, AppKey::F(10)))
    }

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

    #[must_use]
    pub const fn allows_a11y_target(top_modal_node: Option<u64>, target_in_modal: bool) -> bool {
        match top_modal_node {
            Some(_) => target_in_modal,
            None => true,
        }
    }

    #[must_use]
    pub const fn allows_hotkey_pointer_record(button: PointerButton, modifiers: Modifiers) -> bool {
        !matches!(button, PointerButton::Left)
            || modifiers.ctrl
            || modifiers.alt
            || modifiers.shift
            || modifiers.meta
    }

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

    #[must_use]
    pub fn plan_key(
        snapshot: &InputRoutingSnapshot,
        key: AppKey,
        modifiers: Modifiers,
    ) -> RoutingPlan {
        InputRoutingPipeline::plan(snapshot, Self::classify_routed_key(key, modifiers))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PointerArbiterSnapshot {
    pub hotkey_recording: bool,
    pub ime_preedit_active: bool,
    pub shortcuts_active: bool,
    pub overlay_blocks_input: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PointerArbitrationDecision {
    HotkeyRecording,
    ShortcutMatch,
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
