use unbound_app::{AppContext, AppEvent};

use super::model::{WelcomeCardInteraction, WelcomePageModel, WelcomeQuickAction, WelcomeSection};
use super::state::{WelcomeRecentUndoBuffer, WelcomeViewState};

const ACTION_TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const ACTION_TAG: u64 = 0x5745_0000_0000_0000;

const KIND_SECTION_TOGGLE: u16 = 0x0001;
const KIND_CARD_ACTIVATE: u16 = 0x0002;
const KIND_CARD_TOGGLE: u16 = 0x0003;
const KIND_QUICK_ACTION: u16 = 0x0004;
const KIND_SHOW_ON_STARTUP: u16 = 0x0005;
const KIND_PRIMARY_ACTION: u16 = 0x0006;
const KIND_SECONDARY_ACTION: u16 = 0x0007;
const KIND_CLOSE: u16 = 0x0008;
const KIND_WIZARD_PREV: u16 = 0x0009;
const KIND_WIZARD_NEXT: u16 = 0x000A;
const KIND_WIZARD_STEP: u16 = 0x000B;
const KIND_WIZARD_FINISH: u16 = 0x000C;
const KIND_STEP_EXTRA_LINK: u16 = 0x000D;
const KIND_RECENT_OPEN: u16 = 0x000E;
const KIND_RECENT_PIN: u16 = 0x000F;
const KIND_RECENT_REMOVE: u16 = 0x0010;
const KIND_RECENT_CLEAR_ALL: u16 = 0x0011;
const KIND_RECENT_UNDO: u16 = 0x0012;
const KIND_RECENT_DISMISS_UNDO: u16 = 0x0013;

pub const WELCOME_SHOW_ON_STARTUP_KEY: u64 = encode_action_key(KIND_SHOW_ON_STARTUP, 0);
pub const WELCOME_PRIMARY_ACTION_KEY: u64 = encode_action_key(KIND_PRIMARY_ACTION, 0);
pub const WELCOME_SECONDARY_ACTION_KEY: u64 = encode_action_key(KIND_SECONDARY_ACTION, 0);
pub const WELCOME_CLOSE_BUTTON_KEY: u64 = encode_action_key(KIND_CLOSE, 0);
pub const WELCOME_WIZARD_PREV_KEY: u64 = encode_action_key(KIND_WIZARD_PREV, 0);
pub const WELCOME_WIZARD_NEXT_KEY: u64 = encode_action_key(KIND_WIZARD_NEXT, 0);
pub const WELCOME_WIZARD_FINISH_KEY: u64 = encode_action_key(KIND_WIZARD_FINISH, 0);
pub const WELCOME_RECENT_CLEAR_ALL_KEY: u64 = encode_action_key(KIND_RECENT_CLEAR_ALL, 0);
pub const WELCOME_RECENT_UNDO_KEY: u64 = encode_action_key(KIND_RECENT_UNDO, 0);
pub const WELCOME_RECENT_DISMISS_UNDO_KEY: u64 = encode_action_key(KIND_RECENT_DISMISS_UNDO, 0);

#[must_use]
pub const fn encode_action_key(kind: u16, payload: u32) -> u64 {
    ACTION_TAG | ((kind as u64) << 32) | (payload as u64)
}

#[must_use]
pub const fn decode_action_key(key: u64) -> Option<(u16, u32)> {
    if (key & ACTION_TAG_MASK) != ACTION_TAG {
        return None;
    }
    let kind = ((key >> 32) & 0xFFFF) as u16;
    let payload = (key & 0xFFFF_FFFF) as u32;
    Some((kind, payload))
}

#[must_use]
const fn pack_card_index(section_idx: usize, card_idx: usize) -> u32 {
    (((section_idx as u32) & 0xFFFF) << 16) | ((card_idx as u32) & 0xFFFF)
}

#[must_use]
const fn unpack_card_index(payload: u32) -> (usize, usize) {
    let section_idx = ((payload >> 16) & 0xFFFF) as usize;
    let card_idx = (payload & 0xFFFF) as usize;
    (section_idx, card_idx)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WelcomeEvent {
    SectionToggled { section_id: String, expanded: bool },
    CardActivated(String),
    CardToggled { card_id: String, enabled: bool },
    QuickActionTriggered(String),
    ShowOnStartupChanged(bool),
    PrimaryActionTriggered(String),
    SecondaryActionTriggered(String),
    CloseRequested,
    StepChanged(usize),
    ExtraLinkActivated(String),
    RecentItemActivated(String),
    RecentItemPinToggled { item_id: String, pinned: bool },
    RecentItemRemoved(String),
    RecentItemsCleared,
    RecentItemsUndoRequested,
    RecentItemsUndoDismissed,
}

#[derive(Copy, Clone, Debug, Default)]
pub struct WelcomeActionDecoder;

impl WelcomeActionDecoder {
    #[must_use]
    pub const fn section_toggle_key(section_idx: usize) -> u64 {
        encode_action_key(KIND_SECTION_TOGGLE, section_idx as u32)
    }

    #[must_use]
    pub const fn card_action_key(section_idx: usize, card_idx: usize) -> u64 {
        encode_action_key(KIND_CARD_ACTIVATE, pack_card_index(section_idx, card_idx))
    }

    #[must_use]
    pub const fn card_toggle_key(section_idx: usize, card_idx: usize) -> u64 {
        encode_action_key(KIND_CARD_TOGGLE, pack_card_index(section_idx, card_idx))
    }

    #[must_use]
    pub const fn quick_action_key(action_idx: usize) -> u64 {
        encode_action_key(KIND_QUICK_ACTION, action_idx as u32)
    }

    #[must_use]
    pub const fn step_key(step_idx: usize) -> u64 {
        encode_action_key(KIND_WIZARD_STEP, step_idx as u32)
    }

    #[must_use]
    pub const fn step_extra_link_key(step_idx: usize) -> u64 {
        encode_action_key(KIND_STEP_EXTRA_LINK, step_idx as u32)
    }

    #[must_use]
    pub const fn recent_item_open_key(item_idx: usize) -> u64 {
        encode_action_key(KIND_RECENT_OPEN, item_idx as u32)
    }

    #[must_use]
    pub const fn recent_item_pin_key(item_idx: usize) -> u64 {
        encode_action_key(KIND_RECENT_PIN, item_idx as u32)
    }

    #[must_use]
    pub const fn recent_item_remove_key(item_idx: usize) -> u64 {
        encode_action_key(KIND_RECENT_REMOVE, item_idx as u32)
    }

    #[must_use]
    pub fn decode(
        key: u64,
        model: &WelcomePageModel,
        view_state: &WelcomeViewState,
    ) -> Option<WelcomeEvent> {
        let (kind, payload) = decode_action_key(key)?;
        match kind {
            KIND_SECTION_TOGGLE => {
                let section = active_sections(model, view_state).get(payload as usize)?;
                if !section.collapsible {
                    return None;
                }
                let next = !view_state.is_section_expanded(&section.id);
                Some(WelcomeEvent::SectionToggled {
                    section_id: section.id.clone(),
                    expanded: next,
                })
            }
            KIND_CARD_ACTIVATE => {
                let (section_idx, card_idx) = unpack_card_index(payload);
                let card = active_sections(model, view_state)
                    .get(section_idx)?
                    .cards
                    .get(card_idx)?;
                if card.disabled {
                    return None;
                }
                match card.interaction {
                    WelcomeCardInteraction::Action => {
                        Some(WelcomeEvent::CardActivated(card.id.clone()))
                    }
                    WelcomeCardInteraction::Toggle { enabled } => Some(WelcomeEvent::CardToggled {
                        card_id: card.id.clone(),
                        enabled: !enabled,
                    }),
                    WelcomeCardInteraction::CustomSlot(_)
                    | WelcomeCardInteraction::Informational => None,
                }
            }
            KIND_CARD_TOGGLE => {
                let (section_idx, card_idx) = unpack_card_index(payload);
                let card = active_sections(model, view_state)
                    .get(section_idx)?
                    .cards
                    .get(card_idx)?;
                if card.disabled {
                    return None;
                }
                match card.interaction {
                    WelcomeCardInteraction::Toggle { enabled } => Some(WelcomeEvent::CardToggled {
                        card_id: card.id.clone(),
                        enabled: !enabled,
                    }),
                    _ => None,
                }
            }
            KIND_QUICK_ACTION => {
                let action = active_quick_actions(model, view_state).get(payload as usize)?;
                if action.disabled {
                    return None;
                }
                Some(WelcomeEvent::QuickActionTriggered(action.id.clone()))
            }
            KIND_SHOW_ON_STARTUP => {
                if !model.footer.show_on_startup_visible {
                    return None;
                }
                Some(WelcomeEvent::ShowOnStartupChanged(
                    !model.footer.show_on_startup,
                ))
            }
            KIND_PRIMARY_ACTION => {
                let action_id = model.footer.primary_action_id.as_ref()?;
                Some(WelcomeEvent::PrimaryActionTriggered(action_id.clone()))
            }
            KIND_SECONDARY_ACTION => {
                let action_id = model.footer.secondary_action_id.as_ref()?;
                Some(WelcomeEvent::SecondaryActionTriggered(action_id.clone()))
            }
            KIND_CLOSE => Some(WelcomeEvent::CloseRequested),
            KIND_WIZARD_PREV => {
                if !model.is_wizard() || view_state.current_step == 0 {
                    return None;
                }
                Some(WelcomeEvent::StepChanged(view_state.current_step - 1))
            }
            KIND_WIZARD_NEXT => {
                let next_step = view_state.current_step.saturating_add(1);
                if !model.is_wizard() || next_step >= model.steps.len() {
                    return None;
                }
                Some(WelcomeEvent::StepChanged(next_step))
            }
            KIND_WIZARD_STEP => {
                let target = payload as usize;
                if !model.is_wizard() || target >= model.steps.len() {
                    return None;
                }
                Some(WelcomeEvent::StepChanged(target))
            }
            KIND_WIZARD_FINISH => {
                if !model.is_wizard()
                    || view_state.current_step.saturating_add(1) < model.steps.len()
                {
                    return None;
                }
                let action_id = model
                    .footer
                    .primary_action_id
                    .clone()
                    .unwrap_or_else(|| "finish".to_owned());
                Some(WelcomeEvent::PrimaryActionTriggered(action_id))
            }
            KIND_STEP_EXTRA_LINK => {
                let link = model.steps.get(payload as usize)?.extra_link.as_ref()?;
                Some(WelcomeEvent::ExtraLinkActivated(link.target.clone()))
            }
            KIND_RECENT_OPEN => {
                let item = model.recent_items.get(payload as usize)?;
                Some(WelcomeEvent::RecentItemActivated(item.id.clone()))
            }
            KIND_RECENT_PIN => {
                let item = model.recent_items.get(payload as usize)?;
                Some(WelcomeEvent::RecentItemPinToggled {
                    item_id: item.id.clone(),
                    pinned: !item.pinned,
                })
            }
            KIND_RECENT_REMOVE => {
                let item = model.recent_items.get(payload as usize)?;
                Some(WelcomeEvent::RecentItemRemoved(item.id.clone()))
            }
            KIND_RECENT_CLEAR_ALL => {
                if model.recent_items.is_empty() {
                    return None;
                }
                Some(WelcomeEvent::RecentItemsCleared)
            }
            KIND_RECENT_UNDO => view_state
                .recent_undo
                .as_ref()
                .map(|_| WelcomeEvent::RecentItemsUndoRequested),
            KIND_RECENT_DISMISS_UNDO => view_state
                .recent_undo
                .as_ref()
                .map(|_| WelcomeEvent::RecentItemsUndoDismissed),
            _ => None,
        }
    }

    #[must_use]
    pub fn decode_app_event(
        event: &AppEvent,
        ctx: &AppContext,
        model: &WelcomePageModel,
        view_state: &WelcomeViewState,
    ) -> Option<WelcomeEvent> {
        match event {
            AppEvent::Click { node, .. } => Self::decode(*node, model, view_state),
            AppEvent::Command {
                id,
                target,
                phase: unbound_input::TriggerPhase::Press,
            } if id.as_str() == unbound_input::builtin_commands::NAV_CONFIRM => {
                let focused = (*target).or_else(|| ctx.focused_raw())?;
                Self::decode(focused, model, view_state)
            }
            AppEvent::Command {
                id,
                phase: unbound_input::TriggerPhase::Press,
                ..
            } if id.as_str() == unbound_input::builtin_commands::NAV_CANCEL => {
                Some(WelcomeEvent::CloseRequested)
            }
            AppEvent::Key {
                key: unbound_app::AppKey::Delete,
                pressed: true,
                ..
            } => {
                if let Some(focused) = ctx.focused_raw() {
                    if ctx.event_target().is_some_and(|target| target != focused) {
                        return None;
                    }
                    let (kind, payload) = decode_action_key(focused)?;
                    if matches!(
                        kind,
                        KIND_RECENT_OPEN | KIND_RECENT_PIN | KIND_RECENT_REMOVE
                    ) {
                        let item = model.recent_items.get(payload as usize)?;
                        return Some(WelcomeEvent::RecentItemRemoved(item.id.clone()));
                    }
                    return None;
                }
                let focused_id = view_state.focused_item_id.as_deref()?;
                let item = model.find_recent_item(focused_id)?;
                Some(WelcomeEvent::RecentItemRemoved(item.id.clone()))
            }
            AppEvent::Key {
                key: unbound_app::AppKey::Escape,
                pressed: true,
                ..
            } => Some(WelcomeEvent::CloseRequested),
            _ => None,
        }
    }
}

pub fn apply_welcome_event(
    model: &mut WelcomePageModel,
    view_state: &mut WelcomeViewState,
    event: &WelcomeEvent,
) -> bool {
    match event {
        WelcomeEvent::SectionToggled {
            section_id,
            expanded,
        } => {
            view_state.focused_item_id = Some(section_id.clone());
            view_state.set_section_expanded(section_id.clone(), *expanded)
        }
        WelcomeEvent::CardToggled { card_id, enabled } => {
            view_state.focused_item_id = Some(card_id.clone());
            let Some(card) = model.find_card_mut(card_id) else {
                return false;
            };
            if card.disabled {
                return false;
            }
            match &mut card.interaction {
                WelcomeCardInteraction::Toggle { enabled: current } => {
                    if *current == *enabled {
                        false
                    } else {
                        *current = *enabled;
                        true
                    }
                }
                _ => false,
            }
        }
        WelcomeEvent::ShowOnStartupChanged(enabled) => {
            if model.footer.show_on_startup == *enabled {
                false
            } else {
                model.footer.show_on_startup = *enabled;
                true
            }
        }
        WelcomeEvent::CardActivated(card_id) => {
            view_state.focused_item_id = Some(card_id.clone());
            false
        }
        WelcomeEvent::QuickActionTriggered(action_id) => {
            view_state.focused_item_id = Some(action_id.clone());
            false
        }
        WelcomeEvent::StepChanged(step) => {
            view_state.step_count = model.steps.len();
            view_state.set_step(*step)
        }
        WelcomeEvent::RecentItemActivated(item_id) => {
            view_state.focused_item_id = Some(item_id.clone());
            false
        }
        WelcomeEvent::RecentItemPinToggled { item_id, pinned } => {
            view_state.focused_item_id = Some(item_id.clone());
            let Some(item) = model.find_recent_item_mut(item_id) else {
                return false;
            };
            if item.pinned == *pinned {
                false
            } else {
                item.pinned = *pinned;
                true
            }
        }
        WelcomeEvent::RecentItemRemoved(item_id) => {
            let Some(index) = model
                .recent_items
                .iter()
                .position(|item| item.id == *item_id)
            else {
                return false;
            };
            let item = model.recent_items.remove(index);
            if view_state.focused_item_id.as_deref() == Some(item_id.as_str()) {
                view_state.focused_item_id = None;
            }
            view_state.recent_undo = Some(WelcomeRecentUndoBuffer::Single { index, item });
            true
        }
        WelcomeEvent::RecentItemsCleared => {
            if model.recent_items.is_empty() {
                return false;
            }
            let snapshot = std::mem::take(&mut model.recent_items);
            if let Some(focused) = view_state.focused_item_id.as_deref() {
                if snapshot.iter().any(|item| item.id == focused) {
                    view_state.focused_item_id = None;
                }
            }
            view_state.recent_undo = Some(WelcomeRecentUndoBuffer::ClearedAll(snapshot));
            true
        }
        WelcomeEvent::RecentItemsUndoRequested => {
            let Some(undo) = view_state.recent_undo.take() else {
                return false;
            };
            match undo {
                WelcomeRecentUndoBuffer::Single { index, item } => {
                    if model
                        .recent_items
                        .iter()
                        .any(|existing| existing.id == item.id)
                    {
                        return false;
                    }
                    let insert_at = index.min(model.recent_items.len());
                    model.recent_items.insert(insert_at, item);
                    true
                }
                WelcomeRecentUndoBuffer::ClearedAll(items) => {
                    if items.is_empty() {
                        return false;
                    }
                    if model.recent_items.is_empty() {
                        model.recent_items = items;
                    } else {
                        for item in items {
                            if !model
                                .recent_items
                                .iter()
                                .any(|existing| existing.id == item.id)
                            {
                                model.recent_items.push(item);
                            }
                        }
                    }
                    true
                }
            }
        }
        WelcomeEvent::RecentItemsUndoDismissed => view_state.clear_recent_undo(),
        WelcomeEvent::PrimaryActionTriggered(_)
        | WelcomeEvent::SecondaryActionTriggered(_)
        | WelcomeEvent::CloseRequested
        | WelcomeEvent::ExtraLinkActivated(_) => false,
    }
}

#[must_use]
fn active_sections<'a>(
    model: &'a WelcomePageModel,
    view_state: &WelcomeViewState,
) -> &'a [WelcomeSection] {
    if model.is_wizard() {
        let clamped = view_state
            .current_step
            .min(model.steps.len().saturating_sub(1));
        model
            .steps
            .get(clamped)
            .map_or(&[], |step| step.sections.as_slice())
    } else {
        model.sections.as_slice()
    }
}

#[must_use]
fn active_quick_actions<'a>(
    model: &'a WelcomePageModel,
    view_state: &WelcomeViewState,
) -> &'a [WelcomeQuickAction] {
    if model.is_wizard() {
        let clamped = view_state
            .current_step
            .min(model.steps.len().saturating_sub(1));
        model
            .steps
            .get(clamped)
            .map_or(&[], |step| step.quick_actions.as_slice())
    } else {
        model.quick_actions.as_slice()
    }
}
