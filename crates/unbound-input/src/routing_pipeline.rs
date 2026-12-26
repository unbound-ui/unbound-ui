use smallvec::SmallVec;

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputRoutingStage {
    EngineTransient,
    ModalTrap,
    ImeCapture,
    OverlaySession,
    WidgetCommand,
    FocusedControl,
    ScopeCapture,
    NavOrRoving,
    ShortcutScope,
    AppFallback,
}

impl InputRoutingStage {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoutedKeyKind {
    Tab,
    Escape,
    Arrow,
    HomeEnd,
    PageKey,
    Activation,
    F6,
    ContextMenu,
    TextCharacter,
    ShortcutChord,
    Other,
}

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct InputRoutingSnapshot {
    pub engine_transient_active: bool,
    pub modal_trap_active: bool,
    pub modal_absorbs_escape: bool,
    pub ime_preedit_active: bool,
    pub overlay_layer_active: bool,
    pub overlay_escape_dismissible: bool,
    pub widget_command_active: bool,
    pub text_input_focused: bool,
    pub focused_control_active: bool,
    pub scope_capture_active: bool,
    pub nav_or_roving_active: bool,
    pub shortcut_scope_active: bool,
    pub shortcut_exempt_in_text_input: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RoutingPlan {
    pub primary: InputRoutingStage,
    pub fallback_chain: SmallVec<[InputRoutingStage; 4]>,
    pub blocks_app_fallback: bool,
    pub blocks_text_fallback: bool,
}

impl RoutingPlan {
    #[must_use]
    pub fn allows_stage(&self, stage: InputRoutingStage) -> bool {
        self.primary == stage || self.fallback_chain.contains(&stage)
    }

    pub fn stages(&self) -> impl Iterator<Item = InputRoutingStage> + '_ {
        core::iter::once(self.primary).chain(self.fallback_chain.iter().copied())
    }
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WheelRoutingStage {
    EngineIntercept,
    HotkeyRecording,
    ShortcutMatch,
    TopHitPolicyDispatch,
    ScrollTarget,
    RouterWheelBubble,
    UiScaleFallback,
}

impl WheelRoutingStage {
    pub const ALL: [Self; 7] = [
        Self::EngineIntercept,
        Self::HotkeyRecording,
        Self::ShortcutMatch,
        Self::TopHitPolicyDispatch,
        Self::ScrollTarget,
        Self::RouterWheelBubble,
        Self::UiScaleFallback,
    ];

    #[must_use]
    pub const fn priority_rank(self) -> u8 {
        match self {
            Self::EngineIntercept => 0,
            Self::HotkeyRecording => 1,
            Self::ShortcutMatch => 2,
            Self::TopHitPolicyDispatch => 3,
            Self::ScrollTarget => 4,
            Self::RouterWheelBubble => 5,
            Self::UiScaleFallback => 6,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WheelBoundaryPolicy {
    pub overscroll_contain: bool,
    pub is_modal_portal_boundary: bool,
}

impl WheelBoundaryPolicy {
    #[must_use]
    pub const fn new(overscroll_contain: bool, is_modal_portal_boundary: bool) -> Self {
        Self {
            overscroll_contain,
            is_modal_portal_boundary,
        }
    }

    #[must_use]
    pub const fn should_hard_stop(self) -> bool {
        self.overscroll_contain || self.is_modal_portal_boundary
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WheelRoutingSnapshot {
    pub engine_intercept_active: bool,
    pub hotkey_recording: bool,
    pub ime_preedit_active: bool,
    pub shortcuts_active: bool,
    pub overlay_blocks_wheel: bool,
    pub top_hit_has_wheel_policy: bool,
    pub top_hit_occluded: bool,
    pub ctrl_held: bool,
    pub ctrl_wheel_zoom_enabled: bool,
    pub has_vertical_delta: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WheelRoutingPlan {
    pub primary: WheelRoutingStage,
    pub fallback_chain: SmallVec<[WheelRoutingStage; 5]>,
    pub allow_top_hit_policy: bool,
    pub allow_ui_scale_fallback: bool,
}

impl WheelRoutingPlan {
    #[must_use]
    pub fn allows_stage(&self, stage: WheelRoutingStage) -> bool {
        self.primary == stage || self.fallback_chain.contains(&stage)
    }

    pub fn stages(&self) -> impl Iterator<Item = WheelRoutingStage> + '_ {
        core::iter::once(self.primary).chain(self.fallback_chain.iter().copied())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct InputRoutingPipeline;

impl InputRoutingPipeline {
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

    #[must_use]
    pub fn plan(snapshot: &InputRoutingSnapshot, key: RoutedKeyKind) -> RoutingPlan {
        if snapshot.engine_transient_active {
            return RoutingPlan {
                primary: InputRoutingStage::EngineTransient,
                fallback_chain: SmallVec::new(),
                blocks_app_fallback: true,
                blocks_text_fallback: true,
            };
        }

        if snapshot.modal_trap_active
            && (matches!(key, RoutedKeyKind::Tab)
                || (matches!(key, RoutedKeyKind::Escape) && snapshot.modal_absorbs_escape))
        {
            let mut fallback = SmallVec::new();
            if matches!(key, RoutedKeyKind::Escape) && snapshot.focused_control_active {
                fallback.push(InputRoutingStage::FocusedControl);
            }
            return RoutingPlan {
                primary: InputRoutingStage::ModalTrap,
                fallback_chain: fallback,
                blocks_app_fallback: true,
                blocks_text_fallback: true,
            };
        }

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

        let text_blocks_shortcut = snapshot.text_input_focused
            && matches!(key, RoutedKeyKind::ShortcutChord)
            && !snapshot.shortcut_exempt_in_text_input;

        let nav_key = Self::is_nav_or_roving_key(key);
        let shortcut_key = Self::is_shortcut_scope_key(snapshot, key);

        let widget_command_key = matches!(
            key,
            RoutedKeyKind::ShortcutChord | RoutedKeyKind::ContextMenu | RoutedKeyKind::Activation
        ) || (!snapshot.text_input_focused
            && matches!(
                key,
                RoutedKeyKind::Arrow
                    | RoutedKeyKind::HomeEnd
                    | RoutedKeyKind::PageKey
                    | RoutedKeyKind::TextCharacter
            ));
        if snapshot.widget_command_active && !text_blocks_shortcut && widget_command_key {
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

        RoutingPlan {
            primary: InputRoutingStage::AppFallback,
            fallback_chain: SmallVec::new(),
            blocks_app_fallback: false,
            blocks_text_fallback: false,
        }
    }

    #[must_use]
    pub fn plan_wheel(snapshot: &WheelRoutingSnapshot) -> WheelRoutingPlan {
        if snapshot.engine_intercept_active {
            return WheelRoutingPlan {
                primary: WheelRoutingStage::EngineIntercept,
                fallback_chain: SmallVec::new(),
                allow_top_hit_policy: false,
                allow_ui_scale_fallback: false,
            };
        }

        let allow_top_hit_policy = snapshot.top_hit_has_wheel_policy
            && !snapshot.top_hit_occluded
            && !snapshot.overlay_blocks_wheel;
        let allow_ui_scale_fallback = snapshot.ctrl_held
            && snapshot.ctrl_wheel_zoom_enabled
            && snapshot.has_vertical_delta
            && !snapshot.overlay_blocks_wheel;

        let mut stages: SmallVec<[WheelRoutingStage; 6]> = SmallVec::new();
        if snapshot.hotkey_recording {
            stages.push(WheelRoutingStage::HotkeyRecording);
        }
        if snapshot.shortcuts_active
            && !snapshot.ime_preedit_active
            && !snapshot.overlay_blocks_wheel
        {
            stages.push(WheelRoutingStage::ShortcutMatch);
        }
        if allow_top_hit_policy {
            stages.push(WheelRoutingStage::TopHitPolicyDispatch);
        }
        if !snapshot.ctrl_held {
            stages.push(WheelRoutingStage::ScrollTarget);
        }
        stages.push(WheelRoutingStage::RouterWheelBubble);
        if allow_ui_scale_fallback {
            stages.push(WheelRoutingStage::UiScaleFallback);
        }

        let mut iter = stages.into_iter();
        let primary = iter.next().unwrap_or(WheelRoutingStage::RouterWheelBubble);
        let fallback_chain: SmallVec<[WheelRoutingStage; 5]> = iter.collect();
        WheelRoutingPlan {
            primary,
            fallback_chain,
            allow_top_hit_policy,
            allow_ui_scale_fallback,
        }
    }

    #[must_use]
    pub const fn should_deliver_text_to_app_fallback(widget_consumed: bool) -> bool {
        !widget_consumed
    }
}

#[cfg(test)]
mod tests {
    use super::{
        InputRoutingPipeline, InputRoutingSnapshot, InputRoutingStage, RoutedKeyKind,
        WheelBoundaryPolicy, WheelRoutingSnapshot, WheelRoutingStage,
        is_text_edit_protected_key_kind,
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
        assert_eq!(
            WheelRoutingStage::ALL,
            [
                WheelRoutingStage::EngineIntercept,
                WheelRoutingStage::HotkeyRecording,
                WheelRoutingStage::ShortcutMatch,
                WheelRoutingStage::TopHitPolicyDispatch,
                WheelRoutingStage::ScrollTarget,
                WheelRoutingStage::RouterWheelBubble,
                WheelRoutingStage::UiScaleFallback,
            ]
        );
        for (idx, stage) in WheelRoutingStage::ALL.iter().enumerate() {
            assert_eq!(usize::from(stage.priority_rank()), idx);
        }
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
        assert!(plan.allows_stage(InputRoutingStage::EngineTransient));
        assert!(!plan.allows_stage(InputRoutingStage::ModalTrap));
        assert!(plan.blocks_app_fallback);
        assert!(plan.blocks_text_fallback);
        assert!(plan.fallback_chain.is_empty());
        assert_eq!(
            plan.stages().collect::<Vec<_>>(),
            vec![InputRoutingStage::EngineTransient]
        );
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
        let tab_plan = InputRoutingPipeline::plan(&snap, RoutedKeyKind::Tab);
        assert_eq!(tab_plan.primary, InputRoutingStage::ModalTrap);
        assert!(tab_plan.allows_stage(InputRoutingStage::ModalTrap));
        assert!(!tab_plan.allows_stage(InputRoutingStage::OverlaySession));
        assert!(!tab_plan.allows_stage(InputRoutingStage::AppFallback));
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
        for key in [
            RoutedKeyKind::Escape,
            RoutedKeyKind::Tab,
            RoutedKeyKind::Arrow,
            RoutedKeyKind::ShortcutChord,
        ] {
            let plan = InputRoutingPipeline::plan(&snap, key);
            assert_eq!(plan.primary, InputRoutingStage::ImeCapture);
            assert!(!plan.allows_stage(InputRoutingStage::OverlaySession));
            assert!(!plan.allows_stage(InputRoutingStage::ShortcutScope));
            assert!(plan.blocks_app_fallback);
            assert!(plan.blocks_text_fallback);
        }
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
        let esc_plan = InputRoutingPipeline::plan(&snap, RoutedKeyKind::Escape);
        assert_eq!(esc_plan.primary, InputRoutingStage::OverlaySession);
        assert!(esc_plan.allows_stage(InputRoutingStage::OverlaySession));
        assert!(!esc_plan.allows_stage(InputRoutingStage::FocusedControl));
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
        assert_eq!(
            cmd_plan.stages().collect::<Vec<_>>(),
            vec![
                InputRoutingStage::WidgetCommand,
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
        let blocked_chord = InputRoutingPipeline::plan(&focused, RoutedKeyKind::ShortcutChord);
        assert_eq!(blocked_chord.primary, InputRoutingStage::FocusedControl);
        assert!(blocked_chord.blocks_text_fallback);
        assert!(!blocked_chord.allows_stage(InputRoutingStage::ShortcutScope));

        let exempt = InputRoutingSnapshot {
            widget_command_active: false,
            shortcut_exempt_in_text_input: true,
            ..focused
        };
        assert_eq!(
            InputRoutingPipeline::plan(&exempt, RoutedKeyKind::ShortcutChord).primary,
            InputRoutingStage::ShortcutScope
        );
    }

    #[test]
    fn plan_wheel_enforces_engine_occlusion_consume_ctrl_and_scale_order() {
        let engine_plan = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            engine_intercept_active: true,
            hotkey_recording: true,
            shortcuts_active: true,
            top_hit_has_wheel_policy: true,
            ctrl_held: true,
            ctrl_wheel_zoom_enabled: true,
            has_vertical_delta: true,
            ..WheelRoutingSnapshot::default()
        });
        assert_eq!(engine_plan.primary, WheelRoutingStage::EngineIntercept);
        assert!(!engine_plan.allow_top_hit_policy);
        assert!(!engine_plan.allow_ui_scale_fallback);
        assert!(engine_plan.fallback_chain.is_empty());

        let occluded_plan = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            shortcuts_active: true,
            top_hit_has_wheel_policy: true,
            top_hit_occluded: true,
            ..WheelRoutingSnapshot::default()
        });
        assert!(!occluded_plan.allow_top_hit_policy);
        assert!(!occluded_plan.allows_stage(WheelRoutingStage::TopHitPolicyDispatch));
        assert_eq!(occluded_plan.primary, WheelRoutingStage::ShortcutMatch);

        let overlay_blocked_plan = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            shortcuts_active: true,
            overlay_blocks_wheel: true,
            top_hit_has_wheel_policy: true,
            ctrl_held: true,
            ctrl_wheel_zoom_enabled: true,
            has_vertical_delta: true,
            ..WheelRoutingSnapshot::default()
        });
        assert!(!overlay_blocked_plan.allow_top_hit_policy);
        assert!(!overlay_blocked_plan.allow_ui_scale_fallback);
        assert!(!overlay_blocked_plan.allows_stage(WheelRoutingStage::ShortcutMatch));
        assert!(!overlay_blocked_plan.allows_stage(WheelRoutingStage::ScrollTarget));
        assert_eq!(
            overlay_blocked_plan.primary,
            WheelRoutingStage::RouterWheelBubble
        );

        let normal_plan = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            hotkey_recording: true,
            shortcuts_active: true,
            top_hit_has_wheel_policy: true,
            has_vertical_delta: true,
            ..WheelRoutingSnapshot::default()
        });
        assert_eq!(
            normal_plan.stages().collect::<Vec<_>>(),
            vec![
                WheelRoutingStage::HotkeyRecording,
                WheelRoutingStage::ShortcutMatch,
                WheelRoutingStage::TopHitPolicyDispatch,
                WheelRoutingStage::ScrollTarget,
                WheelRoutingStage::RouterWheelBubble,
            ]
        );
        assert!(normal_plan.allow_top_hit_policy);
        assert!(!normal_plan.allow_ui_scale_fallback);

        let ctrl_plan = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            ctrl_held: true,
            ctrl_wheel_zoom_enabled: true,
            has_vertical_delta: true,
            ..WheelRoutingSnapshot::default()
        });
        assert!(!ctrl_plan.allows_stage(WheelRoutingStage::ScrollTarget));
        assert!(ctrl_plan.allow_ui_scale_fallback);
        assert_eq!(
            ctrl_plan.stages().collect::<Vec<_>>(),
            vec![
                WheelRoutingStage::RouterWheelBubble,
                WheelRoutingStage::UiScaleFallback,
            ]
        );

        let no_vert = InputRoutingPipeline::plan_wheel(&WheelRoutingSnapshot {
            ctrl_held: true,
            ctrl_wheel_zoom_enabled: true,
            has_vertical_delta: false,
            ..WheelRoutingSnapshot::default()
        });
        assert!(!no_vert.allow_ui_scale_fallback);
        assert!(!no_vert.allows_stage(WheelRoutingStage::UiScaleFallback));
    }

    #[test]
    fn wheel_boundary_policy_hard_stops_only_for_contain_or_modal_portal() {
        assert!(!WheelBoundaryPolicy::new(false, false).should_hard_stop());
        assert!(WheelBoundaryPolicy::new(true, false).should_hard_stop());
        assert!(WheelBoundaryPolicy::new(false, true).should_hard_stop());
        assert!(WheelBoundaryPolicy::new(true, true).should_hard_stop());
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
