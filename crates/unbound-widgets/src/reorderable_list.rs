
use accesskit::{Live, Role};
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::{GpuPrimitiveInstance, PrimFlags, PrimType, SubElement};
use unbound_icons::FluentIcon;
use unbound_input::commands::{builtin_commands, builtin_contexts};
use unbound_input::{FocusId, FocusNode, HitRegion, KeyName};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{
    TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome,
};
use crate::icon_renderer::IconDrawCommand;
use crate::primitive;
use crate::settings_card::{SettingsIconSlot, emit_settings_icon_slot};
use crate::shell::{WidgetIcon, icon_motion_m1_dense, push_widget_icon_command_with_motion_and_opacity, push_widget_icon_command_with_opacity};
use crate::{ControlState, FocusEmit, PointerPhase, WidgetOutput};

pub const REORDER_HANDLE_INSET_X: f32 = 17.0;
pub const REORDER_HANDLE_SLOT_WIDTH: f32 = 24.0;
pub const REORDER_HANDLE_SLOT_HEIGHT: f32 = 20.0;
pub const REORDER_HANDLE_ICON_GAP: f32 = 18.0;
pub const REORDER_TEXT_BASELINE_X: f32 =
    REORDER_HANDLE_INSET_X + REORDER_HANDLE_SLOT_WIDTH + REORDER_HANDLE_ICON_GAP;
pub const REORDER_CARD_STACK_GAP: f32 = 3.0;
pub const REORDER_INSERTION_LINE_HEIGHT: f32 = 2.0;
pub use crate::reorder::REORDER_DRAG_THRESHOLD_DP;
pub const REORDER_GHOST_BAR_HEIGHT: f32 = 44.0;
pub const REORDER_GHOST_BAR_RADIUS: f32 = 4.0;
pub const REORDER_GHOST_BAR_MAX_WIDTH: f32 = 420.0;
pub const REORDER_HANDLE_REST_OPACITY: f32 = 0.45;
pub const REORDER_HANDLE_ACTIVE_OPACITY: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReorderDirection {
    Up,
    Down,
    Top,
    Bottom,
}

impl ReorderDirection {
    #[must_use]
    pub fn from_command_id(cmd_id: &str) -> Option<Self> {
        match cmd_id {
            builtin_commands::REORDER_MOVE_UP => Some(Self::Up),
            builtin_commands::REORDER_MOVE_DOWN => Some(Self::Down),
            builtin_commands::REORDER_MOVE_TOP => Some(Self::Top),
            builtin_commands::REORDER_MOVE_BOTTOM => Some(Self::Bottom),
            _ => None,
        }
    }

    #[must_use]
    pub const fn tag(self) -> u64 {
        match self {
            Self::Up => 1,
            Self::Down => 2,
            Self::Top => 3,
            Self::Bottom => 4,
        }
    }
}

#[must_use]
pub fn stable_reorder_item_id(business_id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in business_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    if hash == 0 { 1 } else { hash }
}

#[inline]
#[must_use]
fn mix_reorder_key(base: u64, salt: u64) -> u64 {
    let mut z = base
        .wrapping_add(salt.wrapping_mul(0x9e37_79b9_7f4a_7c15))
        .wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    let out = z ^ (z >> 31);
    if out == 0 { 1 } else { out }
}

#[must_use]
pub fn reorder_item_scope_key(list_key: u64, item_id: u64) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0001)
}

#[must_use]
pub fn reorder_handle_key(list_key: u64, item_id: u64) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0002)
}

#[must_use]
pub fn reorder_item_wrapper_key(list_key: u64, item_id: u64) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0003)
}

#[must_use]
pub fn reorder_command_intent_key(list_key: u64, item_id: u64, dir: ReorderDirection) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0100 | dir.tag())
}

#[must_use]
pub fn reorder_grab_toggle_key(list_key: u64, item_id: u64) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0201)
}

#[must_use]
pub fn reorder_grab_cancel_key(list_key: u64, item_id: u64) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0202)
}

#[must_use]
pub fn reorder_live_region_key(list_key: u64) -> u64 {
    mix_reorder_key(list_key, 0x2e02_0301)
}

#[must_use]
pub fn reorder_ghost_overlay_key(list_key: u64) -> u64 {
    mix_reorder_key(list_key, 0x2e02_0302)
}

#[must_use]
pub fn reorder_insertion_line_key(list_key: u64) -> u64 {
    mix_reorder_key(list_key, 0x2e02_0303)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReorderMove {
    pub item_id: u64,
    pub from_index: usize,
    pub to_index: usize,
}

impl ReorderMove {
    pub fn apply_to<T>(self, items: &mut Vec<T>) -> bool {
        if self.from_index >= items.len()
            || self.to_index >= items.len()
            || self.from_index == self.to_index
        {
            return false;
        }
        let item = items.remove(self.from_index);
        items.insert(self.to_index, item);
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReorderableCardDrag {
    pub item_id: u64,
    pub origin_index: usize,
    pub target_index: usize,
    pub insertion_slot: usize,
    pub press_origin: Vec2,
    pub pointer_pos: Vec2,
    pub active: bool,
    pub ghost_title: String,
    pub was_expanded: bool,
    pub session: crate::reorder::ReorderDragSession,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReorderKeyboardGrab {
    pub item_id: u64,
    pub origin_index: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReorderOutcome {
    pub consumed: bool,
    pub moved: Option<ReorderMove>,
    pub focus_item_id: Option<u64>,
    pub bring_into_view: bool,
    pub live_announcement: Option<String>,
    pub begin_drag_item: Option<u64>,
    pub finish_drag_item: Option<u64>,
    pub cancel_drag: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReorderableListController {
    pub drag: Option<ReorderableCardDrag>,
    pub keyboard_grab: Option<ReorderKeyboardGrab>,
    pub last_announcement: Option<String>,
    pub announcement_seq: u64,
    pub reorder_commit_revision: u64,
}

impl ReorderableListController {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn is_dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|s| s.active)
    }

    #[must_use]
    pub fn active_drag_item_id(&self) -> Option<u64> {
        self.drag.as_ref().filter(|s| s.active).map(|s| s.item_id)
    }

    #[must_use]
    pub fn keyboard_grabbed_item_id(&self) -> Option<u64> {
        self.keyboard_grab.map(|g| g.item_id)
    }

    #[must_use]
    pub fn is_item_grabbed(&self, item_id: u64) -> bool {
        self.active_drag_item_id() == Some(item_id)
            || self.keyboard_grabbed_item_id() == Some(item_id)
    }

    #[must_use]
    pub const fn reorder_commit_revision(&self) -> u64 {
        self.reorder_commit_revision
    }

    #[must_use]
    pub fn layout_transition_suppression(
        &self,
    ) -> crate::layout_transition::ReorderSuppressionSignal {
        crate::layout_transition::ReorderSuppressionSignal::from_reorderable_list(self)
    }

    fn record_announcement(&mut self, text: String) -> String {
        self.announcement_seq = self.announcement_seq.saturating_add(1);
        self.last_announcement = Some(text.clone());
        text
    }

    pub fn begin_pointer_press_at(
        &mut self,
        item_id: u64,
        index: usize,
        pointer: Vec2,
        ghost_title: impl Into<String>,
        was_expanded: bool,
        now_ms: u64,
    ) {
        let mut session = crate::reorder::ReorderDragSession::new(crate::reorder::ReorderAxis::Vertical);
        session.begin_press_at(item_id.to_string(), pointer, now_ms);
        self.drag = Some(ReorderableCardDrag {
            item_id,
            origin_index: index,
            target_index: index,
            insertion_slot: index,
            press_origin: pointer,
            pointer_pos: pointer,
            active: false,
            ghost_title: ghost_title.into(),
            was_expanded,
            session,
        });
    }

    pub fn update_pointer_move_at(
        &mut self,
        pointer: Vec2,
        item_rects: &[(u64, Rect)],
        now_ms: u64,
    ) -> ReorderOutcome {
        let Some(drag) = self.drag.as_mut() else {
            return ReorderOutcome::default();
        };
        drag.pointer_pos = pointer;
        let mut outcome = ReorderOutcome::default();
        let update = drag.session.update_pointer_at(pointer, now_ms);
        if !drag.active {
            if !matches!(
                update,
                crate::reorder::DragUpdate::StartedDragging | crate::reorder::DragUpdate::Dragging
            ) {
                return outcome;
            }
            drag.active = true;
            outcome.begin_drag_item = Some(drag.item_id);
        }

        outcome.consumed = true;
        if item_rects.is_empty() {
            return outcome;
        }

        let mut slot = item_rects.len();
        for (idx, (_, rect)) in item_rects.iter().enumerate() {
            let mid_y = rect.origin.y + rect.size.y * 0.5;
            if pointer.y < mid_y {
                slot = idx;
                break;
            }
        }
        drag.insertion_slot = slot;
        let max_idx = item_rects.len().saturating_sub(1);
        drag.target_index = if slot > drag.origin_index {
            slot.saturating_sub(1).min(max_idx)
        } else {
            slot.min(max_idx)
        };
        drag.session.set_drop_target(Some(crate::reorder::ReorderDropTarget::new(
            drag.target_index.to_string(),
            crate::reorder::DropPlacement::Before,
        )));
        outcome
    }

    pub fn finish_pointer_release_at(
        &mut self,
        ordered_ids: &[u64],
        now_ms: u64,
    ) -> ReorderOutcome {
        let Some(mut drag) = self.drag.take() else {
            return ReorderOutcome::default();
        };
        if !drag.active {
            let _ = drag.session.cancel();
            return ReorderOutcome::default();
        }
        let finish = drag.session.finish_pointer_up_at(now_ms);
        let allowed_by_guard = matches!(
            finish,
            crate::reorder::DragFinish::Drop {
                target: Some(_),
                ..
            }
        );
        if !allowed_by_guard {
            let msg = format!("Reorder cancelled for {}", drag.ghost_title);
            let announcement = self.record_announcement(msg);
            return ReorderOutcome {
                consumed: true,
                focus_item_id: Some(drag.item_id),
                live_announcement: Some(announcement),
                cancel_drag: true,
                ..Default::default()
            };
        }
        let mut outcome = ReorderOutcome {
            consumed: true,
            focus_item_id: Some(drag.item_id),
            finish_drag_item: Some(drag.item_id),
            ..Default::default()
        };
        let total = ordered_ids.len();
        let current_index = ordered_ids
            .iter()
            .position(|&id| id == drag.item_id)
            .unwrap_or(drag.origin_index);
        let to_index = drag.target_index.min(total.saturating_sub(1));
        if total > 1 && current_index != to_index {
            self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
            outcome.moved = Some(ReorderMove {
                item_id: drag.item_id,
                from_index: current_index,
                to_index,
            });
            outcome.bring_into_view = true;
            let msg = format!(
                "Moved {} to position {} of {}",
                drag.ghost_title,
                to_index + 1,
                total
            );
            outcome.live_announcement = Some(self.record_announcement(msg));
        }
        outcome
    }

    pub fn cancel_pointer_drag(&mut self) -> ReorderOutcome {
        let Some(mut drag) = self.drag.take() else {
            return ReorderOutcome::default();
        };
        let _ = drag.session.cancel();
        if !drag.active {
            return ReorderOutcome::default();
        }
        let msg = format!("Reorder cancelled for {}", drag.ghost_title);
        let announcement = self.record_announcement(msg);
        ReorderOutcome {
            consumed: true,
            focus_item_id: Some(drag.item_id),
            live_announcement: Some(announcement),
            cancel_drag: true,
            ..Default::default()
        }
    }

    pub fn handle_command(
        &mut self,
        item_id: u64,
        item_label: &str,
        ordered_ids: &[u64],
        cmd_id: &str,
    ) -> ReorderOutcome {
        let Some(dir) = ReorderDirection::from_command_id(cmd_id) else {
            return ReorderOutcome::default();
        };
        self.move_in_direction(item_id, item_label, ordered_ids, dir)
    }

    pub fn move_in_direction(
        &mut self,
        item_id: u64,
        item_label: &str,
        ordered_ids: &[u64],
        dir: ReorderDirection,
    ) -> ReorderOutcome {
        let total = ordered_ids.len();
        let Some(from_index) = ordered_ids.iter().position(|&id| id == item_id) else {
            return ReorderOutcome::default();
        };
        if total == 0 {
            return ReorderOutcome::default();
        }
        let last = total.saturating_sub(1);
        let to_index = match dir {
            ReorderDirection::Up => from_index.saturating_sub(1),
            ReorderDirection::Down => (from_index + 1).min(last),
            ReorderDirection::Top => 0,
            ReorderDirection::Bottom => last,
        };
        if from_index == to_index {
            let msg = format!(
                "{item_label} is already at position {} of {total}",
                from_index + 1
            );
            let announcement = self.record_announcement(msg);
            return ReorderOutcome {
                consumed: true,
                focus_item_id: Some(item_id),
                bring_into_view: false,
                live_announcement: Some(announcement),
                ..Default::default()
            };
        }
        self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
        let msg = format!("Moved {item_label} to position {} of {total}", to_index + 1);
        let announcement = self.record_announcement(msg);
        ReorderOutcome {
            consumed: true,
            moved: Some(ReorderMove {
                item_id,
                from_index,
                to_index,
            }),
            focus_item_id: Some(item_id),
            bring_into_view: true,
            live_announcement: Some(announcement),
            ..Default::default()
        }
    }

    pub fn toggle_keyboard_grab(
        &mut self,
        item_id: u64,
        item_label: &str,
        ordered_ids: &[u64],
    ) -> ReorderOutcome {
        let total = ordered_ids.len();
        let Some(current_index) = ordered_ids.iter().position(|&id| id == item_id) else {
            return ReorderOutcome::default();
        };
        if let Some(grab) = self.keyboard_grab {
            if grab.item_id == item_id {
                self.keyboard_grab = None;
                let msg = format!(
                    "Dropped {item_label} at position {} of {total}",
                    current_index + 1
                );
                let announcement = self.record_announcement(msg);
                return ReorderOutcome {
                    consumed: true,
                    focus_item_id: Some(item_id),
                    bring_into_view: true,
                    live_announcement: Some(announcement),
                    ..Default::default()
                };
            }
        }
        self.keyboard_grab = Some(ReorderKeyboardGrab {
            item_id,
            origin_index: current_index,
        });
        let msg = format!(
            "Picked up {item_label} at position {} of {total}",
            current_index + 1
        );
        let announcement = self.record_announcement(msg);
        ReorderOutcome {
            consumed: true,
            focus_item_id: Some(item_id),
            bring_into_view: false,
            live_announcement: Some(announcement),
            ..Default::default()
        }
    }

    pub fn cancel_keyboard_grab(
        &mut self,
        item_id: u64,
        item_label: &str,
        ordered_ids: &[u64],
    ) -> ReorderOutcome {
        let Some(grab) = self.keyboard_grab else {
            return ReorderOutcome::default();
        };
        if grab.item_id != item_id {
            return ReorderOutcome::default();
        }
        self.keyboard_grab = None;
        let total = ordered_ids.len();
        let current_index = ordered_ids
            .iter()
            .position(|&id| id == item_id)
            .unwrap_or(grab.origin_index);
        let target_index = grab.origin_index.min(total.saturating_sub(1));
        let moved = if total > 1 && current_index != target_index {
            Some(ReorderMove {
                item_id,
                from_index: current_index,
                to_index: target_index,
            })
        } else {
            None
        };
        let msg = format!(
            "Reorder cancelled, {item_label} returned to position {} of {total}",
            target_index + 1
        );
        let announcement = self.record_announcement(msg);
        ReorderOutcome {
            consumed: true,
            moved,
            focus_item_id: Some(item_id),
            bring_into_view: moved.is_some(),
            live_announcement: Some(announcement),
            ..Default::default()
        }
    }

    #[must_use]
    pub fn insertion_line_rect(&self, list_rect: Rect, item_rects: &[(u64, Rect)]) -> Option<Rect> {
        let session = self.drag.as_ref().filter(|s| s.active)?;
        if item_rects.is_empty() {
            return None;
        }
        let slot = session.insertion_slot.min(item_rects.len());
        let y = if slot == 0 {
            item_rects[0].1.origin.y - REORDER_INSERTION_LINE_HEIGHT * 0.5
        } else if slot >= item_rects.len() {
            let last = item_rects[item_rects.len() - 1].1;
            last.origin.y + last.size.y - REORDER_INSERTION_LINE_HEIGHT * 0.5
        } else {
            let prev = item_rects[slot - 1].1;
            let next = item_rects[slot].1;
            let gap_mid = ((prev.origin.y + prev.size.y) + next.origin.y) * 0.5;
            gap_mid - REORDER_INSERTION_LINE_HEIGHT * 0.5
        };
        Some(Rect::new(
            list_rect.origin.x,
            y,
            list_rect.size.x.max(1.0),
            REORDER_INSERTION_LINE_HEIGHT,
        ))
    }

    #[must_use]
    pub fn ghost_bar_rect(&self, list_width: f32) -> Option<Rect> {
        let session = self.drag.as_ref().filter(|s| s.active)?;
        let width = list_width.clamp(180.0, REORDER_GHOST_BAR_MAX_WIDTH);
        Some(Rect::new(
            (session.pointer_pos.x - REORDER_HANDLE_INSET_X - REORDER_HANDLE_SLOT_WIDTH * 0.5)
                .max(0.0),
            (session.pointer_pos.y - REORDER_GHOST_BAR_HEIGHT * 0.5).max(0.0),
            width,
            REORDER_GHOST_BAR_HEIGHT,
        ))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReorderableListState<T> {
    pub items: Vec<T>,
    pub dragging_idx: Option<usize>,
    pub drop_target_idx: Option<usize>,
    pub controller: ReorderableListController,
}

impl<T> ReorderableListState<T> {
    #[must_use]
    pub fn new(items: Vec<T>) -> Self {
        Self {
            items,
            dragging_idx: None,
            drop_target_idx: None,
            controller: ReorderableListController::new(),
        }
    }

    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        if from >= self.items.len() || to >= self.items.len() || from == to {
            return false;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        true
    }

    pub fn apply_move(&mut self, mv: ReorderMove) -> bool {
        let moved = mv.apply_to(&mut self.items);
        self.sync_drag_indices();
        moved
    }

    pub fn sync_drag_indices(&mut self) {
        if let Some(drag) = self.controller.drag.as_ref().filter(|d| d.active) {
            self.dragging_idx = Some(drag.origin_index);
            self.drop_target_idx = Some(drag.target_index);
        } else {
            self.dragging_idx = None;
            self.drop_target_idx = None;
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReorderHandleSlotWidget {
    pub list_key: u64,
    pub item_id: u64,
    pub item_label: String,
    pub position: usize,
    pub total: usize,
    pub icon_slot: SettingsIconSlot,
    pub active_highlight: bool,
    pub grabbed: bool,
    pub keyboard_grabbed: bool,
    pub z: u16,
}

impl ReorderHandleSlotWidget {
    #[must_use]
    #[expect(clippy::too_many_arguments)]
    pub fn new(
        list_key: u64,
        item_id: u64,
        item_label: impl Into<String>,
        position: usize,
        total: usize,
        icon_slot: SettingsIconSlot,
        active_highlight: bool,
        grabbed: bool,
        keyboard_grabbed: bool,
    ) -> Self {
        Self {
            list_key,
            item_id,
            item_label: item_label.into(),
            position,
            total,
            icon_slot,
            active_highlight,
            grabbed,
            keyboard_grabbed,
            z: 704,
        }
    }

    #[must_use]
    pub fn should_show_grip(&self, control: ControlState) -> bool {
        let hovered_or_focused = self.active_highlight
            || self.grabbed
            || control.focused
            || !matches!(control.phase, PointerPhase::Idle);
        if self.icon_slot.has_icon() {
            hovered_or_focused
        } else {
            true
        }
    }

    #[must_use]
    pub fn grip_opacity(&self, control: ControlState) -> f32 {
        let highlighted = self.active_highlight
            || self.grabbed
            || control.focused
            || !matches!(control.phase, PointerPhase::Idle);
        if highlighted {
            REORDER_HANDLE_ACTIVE_OPACITY
        } else {
            REORDER_HANDLE_REST_OPACITY
        }
    }
}

impl UiWidget for ReorderHandleSlotWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::None };

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(REORDER_HANDLE_SLOT_WIDTH, REORDER_HANDLE_SLOT_HEIGHT)
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::Command { id, .. } => {
                if let Some(dir) = ReorderDirection::from_command_id(id.as_str()) {
                    let intent_key = reorder_command_intent_key(self.list_key, self.item_id, dir);
                    return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                        sub_key: Some(intent_key),
                    });
                }
                WidgetReduceOutcome::ignored()
            }
            WidgetInputEvent::KeyDown(chord) => {
                let no_mods = !chord.ctrl && !chord.shift && !chord.alt && !chord.meta;
                if no_mods && matches!(chord.key, KeyName::Named("Space") | KeyName::Char(' ')) {
                    let toggle_key = reorder_grab_toggle_key(self.list_key, self.item_id);
                    return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                        sub_key: Some(toggle_key),
                    });
                }
                if self.keyboard_grabbed && no_mods {
                    let dir = match chord.key {
                        KeyName::Named("ArrowUp") => Some(ReorderDirection::Up),
                        KeyName::Named("ArrowDown") => Some(ReorderDirection::Down),
                        KeyName::Named("Home") => Some(ReorderDirection::Top),
                        KeyName::Named("End") => Some(ReorderDirection::Bottom),
                        KeyName::Named("Escape") => {
                            let cancel_key = reorder_grab_cancel_key(self.list_key, self.item_id);
                            return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                                sub_key: Some(cancel_key),
                            });
                        }
                        _ => None,
                    };
                    if let Some(dir) = dir {
                        let intent_key =
                            reorder_command_intent_key(self.list_key, self.item_id, dir);
                        return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: Some(intent_key),
                        });
                    }
                }
                WidgetReduceOutcome::ignored()
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut primitives = Vec::new();
        let mut icons: Vec<IconDrawCommand> = Vec::new();

        if self.should_show_grip(control) {
            let ink = if self.grabbed || matches!(control.phase, PointerPhase::Pressed) {
                Token::ACCENT
            } else if self.active_highlight
                || control.focused
                || matches!(control.phase, PointerPhase::Hovered)
            {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            };
            let opacity = self.grip_opacity(control);
            push_widget_icon_command_with_motion_and_opacity(
                &WidgetIcon::fluent(FluentIcon::DragHandle),
                rect,
                16.0,
                ink,
                opacity,
                control.disabled,
                self.z,
                Some(icon_motion_m1_dense(0, None, control.disabled, false)),
                &mut icons,
            );
        } else {
            emit_settings_icon_slot(
                &self.icon_slot,
                rect,
                Token::TEXT_PRIMARY,
                control.disabled,
                self.z,
                &mut primitives,
                &mut icons,
            );
        }

        let mut actions = A11yActions::single(A11yAction::Focus);
        actions.insert(A11yAction::Click);
        let label = format!(
            "Reorder {}, position {} of {}",
            self.item_label, self.position, self.total
        );
        let mut a11y = A11yNode::new(Role::Button, label, rect)
            .with_focusable(true)
            .with_position_in_set(self.position, self.total)
            .with_actions(actions);
        if self.keyboard_grabbed {
            a11y = a11y.with_description("Picked up for keyboard reordering");
        }

        let focus_node = FocusNode::new(FocusId::new(node))
            .with_shortcut_context(builtin_contexts::REORDERABLE_ITEM);

        let mut out = WidgetOutput {
            primitives,
            icons,
            hit: Some(HitRegion::ui(node, u32::from(self.z), rect)),
            a11y: Some(a11y),
            focusable: true,
            ..Default::default()
        };
        out.focus_emits.push(FocusEmit::Node(focus_node));
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReorderInsertionLineWidget {
    pub z: u16,
}

impl Default for ReorderInsertionLineWidget {
    fn default() -> Self {
        Self { z: 960 }
    }
}

impl UiWidget for ReorderInsertionLineWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(120.0, REORDER_INSERTION_LINE_HEIGHT)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut line = primitive::instance(
            rect,
            [1.0; 4],
            Token::ACCENT,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Line,
            SubElement::Background,
            self.z,
        );
        line.prim_type_and_flags |= u32::from(PrimFlags::NO_AA.bits()) << 16;
        WidgetOutput {
            primitives: vec![line],
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReorderGhostBarWidget {
    pub title: String,
    pub z: u16,
}

impl ReorderGhostBarWidget {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            z: 1400,
        }
    }
}

impl UiWidget for ReorderGhostBarWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(260.0, REORDER_GHOST_BAR_HEIGHT)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut primitives: Vec<GpuPrimitiveInstance> = Vec::with_capacity(8);
        let mut payloads = Vec::new();
        primitives.push(primitive::outlined(
            rect,
            REORDER_GHOST_BAR_RADIUS,
            Token::CARD_BG,
            Token::ACCENT,
            1.0,
            0.0,
            self.z,
        ));
        let mut icons = Vec::new();
        let grip_rect = Rect::new(
            rect.origin.x + REORDER_HANDLE_INSET_X,
            rect.origin.y + (rect.size.y - REORDER_HANDLE_SLOT_HEIGHT) * 0.5,
            REORDER_HANDLE_SLOT_WIDTH,
            REORDER_HANDLE_SLOT_HEIGHT,
        );
        push_widget_icon_command_with_opacity(
            &WidgetIcon::fluent(FluentIcon::DragHandle),
            grip_rect,
            16.0,
            Token::ACCENT,
            1.0,
            false,
            self.z + 1,
            &mut icons,
        );
        let text_left = grip_rect.max().x + 8.0;
        let text_width = (rect.max().x - text_left - 12.0).max(0.0);
        if !self.title.is_empty() && text_width > 1.0 {
            let text_rect = Rect::new(text_left, rect.origin.y, text_width, rect.size.y);
            let quads = text_ctx.shape_line_ellipsized(
                &self.title,
                text_rect,
                14.0,
                500,
                crate::AlignX::Left,
                crate::AlignY::Middle,
            );
            primitive::glyphs(
                &quads,
                Token::TEXT_PRIMARY,
                self.z + 1,
                &mut primitives,
                &mut payloads,
            );
        }
        WidgetOutput {
            primitives,
            payloads,
            icons,
            a11y: Some(
                A11yNode::new(Role::Status, format!("Dragging {}", self.title), rect)
                    .with_live(Live::Polite),
            ),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rects() -> Vec<(u64, Rect)> {
        vec![
            (101, Rect::new(0.0, 0.0, 400.0, 69.0)),
            (102, Rect::new(0.0, 72.0, 400.0, 69.0)),
            (103, Rect::new(0.0, 144.0, 400.0, 69.0)),
        ]
    }

    #[test]
    fn baseline_constants_match_win11_59px_contract() {
        assert!((REORDER_HANDLE_INSET_X - 17.0).abs() < f32::EPSILON);
        assert!((REORDER_HANDLE_SLOT_WIDTH - 24.0).abs() < f32::EPSILON);
        assert!((REORDER_HANDLE_SLOT_HEIGHT - 20.0).abs() < f32::EPSILON);
        assert!((REORDER_HANDLE_ICON_GAP - 18.0).abs() < f32::EPSILON);
        assert!((REORDER_TEXT_BASELINE_X - 59.0).abs() < f32::EPSILON);
        assert!((REORDER_CARD_STACK_GAP - 3.0).abs() < f32::EPSILON);
        assert!((REORDER_INSERTION_LINE_HEIGHT - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn stable_item_id_is_deterministic_and_non_zero() {
        let a = stable_reorder_item_id("rule-alpha");
        let b = stable_reorder_item_id("rule-beta");
        assert_ne!(a, 0);
        assert_ne!(b, 0);
        assert_ne!(a, b);
        assert_eq!(a, stable_reorder_item_id("rule-alpha"));
    }

    #[test]
    fn pointer_drag_respects_threshold_and_commits_reorder_with_announcement() {
        let mut ctrl = ReorderableListController::new();
        let rects = sample_rects();
        let ids = [101, 102, 103];

        ctrl.begin_pointer_press_at(101, 0, Vec2::new(25.0, 34.0), "Alpha", true, 1_000);
        let small = ctrl.update_pointer_move_at(Vec2::new(25.0, 37.0), &rects, 1_020);
        assert!(!ctrl.is_dragging());
        assert_eq!(small.begin_drag_item, None);

        let active = ctrl.update_pointer_move_at(Vec2::new(25.0, 200.0), &rects, 1_060);
        assert!(ctrl.is_dragging());
        assert_eq!(active.begin_drag_item, Some(101));
        assert!(
            ctrl.insertion_line_rect(Rect::new(0.0, 0.0, 400.0, 213.0), &rects)
                .is_some()
        );
        assert!(ctrl.ghost_bar_rect(400.0).is_some());

        let drop = ctrl.finish_pointer_release_at(&ids, 1_200);
        assert!(!ctrl.is_dragging());
        assert_eq!(drop.finish_drag_item, Some(101));
        assert_eq!(
            drop.moved,
            Some(ReorderMove {
                item_id: 101,
                from_index: 0,
                to_index: 2,
            })
        );
        assert_eq!(drop.focus_item_id, Some(101));
        assert!(drop.bring_into_view);
        assert_eq!(
            drop.live_announcement.as_deref(),
            Some("Moved Alpha to position 3 of 3")
        );
    }

    #[test]
    fn pointer_drag_cancel_rolls_back_without_mutation() {
        let mut ctrl = ReorderableListController::new();
        let rects = sample_rects();

        ctrl.begin_pointer_press_at(102, 1, Vec2::new(25.0, 100.0), "Beta", false, 1_000);
        let _ = ctrl.update_pointer_move_at(Vec2::new(25.0, 10.0), &rects, 1_050);
        assert!(ctrl.is_dragging());

        let cancelled = ctrl.cancel_pointer_drag();
        assert!(!ctrl.is_dragging());
        assert!(cancelled.cancel_drag);
        assert!(cancelled.moved.is_none());
        assert_eq!(cancelled.focus_item_id, Some(102));
        assert_eq!(
            cancelled.live_announcement.as_deref(),
            Some("Reorder cancelled for Beta")
        );
    }

    #[test]
    fn keyboard_commands_and_space_grab_produce_stable_id_moves_and_announcements() {
        let mut ctrl = ReorderableListController::new();
        let ids = [101, 102, 103];

        let down = ctrl.handle_command(101, "Alpha", &ids, builtin_commands::REORDER_MOVE_DOWN);
        assert_eq!(
            down.moved,
            Some(ReorderMove {
                item_id: 101,
                from_index: 0,
                to_index: 1,
            })
        );
        assert_eq!(down.focus_item_id, Some(101));
        assert!(down.bring_into_view);
        assert_eq!(
            down.live_announcement.as_deref(),
            Some("Moved Alpha to position 2 of 3")
        );

        let bottom = ctrl.handle_command(101, "Alpha", &ids, builtin_commands::REORDER_MOVE_BOTTOM);
        assert_eq!(
            bottom.moved,
            Some(ReorderMove {
                item_id: 101,
                from_index: 0,
                to_index: 2,
            })
        );

        let top_noop = ctrl.handle_command(101, "Alpha", &ids, builtin_commands::REORDER_MOVE_TOP);
        assert!(top_noop.consumed);
        assert!(top_noop.moved.is_none());
        assert_eq!(
            top_noop.live_announcement.as_deref(),
            Some("Alpha is already at position 1 of 3")
        );

        let picked = ctrl.toggle_keyboard_grab(102, "Beta", &ids);
        assert_eq!(ctrl.keyboard_grabbed_item_id(), Some(102));
        assert_eq!(
            picked.live_announcement.as_deref(),
            Some("Picked up Beta at position 2 of 3")
        );
        let reordered = [102, 101, 103];
        let cancel = ctrl.cancel_keyboard_grab(102, "Beta", &reordered);
        assert_eq!(ctrl.keyboard_grabbed_item_id(), None);
        assert_eq!(
            cancel.moved,
            Some(ReorderMove {
                item_id: 102,
                from_index: 0,
                to_index: 1,
            })
        );
    }

    #[test]
    fn handle_slot_visibility_matches_icon_and_iconless_rules() {
        let with_icon = ReorderHandleSlotWidget::new(
            1,
            101,
            "Alpha",
            1,
            3,
            SettingsIconSlot::fluent(FluentIcon::Globe),
            false,
            false,
            false,
        );
        let rest = ControlState::default();
        let hovered = ControlState {
            phase: PointerPhase::Hovered,
            ..Default::default()
        };
        assert!(!with_icon.should_show_grip(rest));
        assert!(with_icon.should_show_grip(hovered));

        let iconless = ReorderHandleSlotWidget::new(
            1,
            102,
            "Beta",
            2,
            3,
            SettingsIconSlot::ExplicitlyIconless,
            false,
            false,
            false,
        );
        assert!(iconless.should_show_grip(rest));
        assert!((iconless.grip_opacity(rest) - REORDER_HANDLE_REST_OPACITY).abs() < f32::EPSILON);
        assert!(
            (iconless.grip_opacity(hovered) - REORDER_HANDLE_ACTIVE_OPACITY).abs() < f32::EPSILON
        );
    }

    #[test]
    fn reorder_ghost_bar_emits_title_glyph_primitives() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 0,
            raster_scale: 1.0,
            caret_blink_visible: false,
        };
        let widget = ReorderGhostBarWidget::new("Inspector Panel Title");
        let output = widget.emit_laid_out(
            99,
            Rect::new(0.0, 0.0, 260.0, REORDER_GHOST_BAR_HEIGHT),
            ControlState::default(),
            &(),
            &mut text_ctx,
        );
        assert!(
            !output.icons.is_empty(),
            "fallback ghost bar must still emit drag handle icon"
        );
        assert!(
            output
                .primitives
                .iter()
                .any(|p| p.prim_type() == unbound_gpu::PrimType::Glyph),
            "fallback ghost bar must render title text glyph primitives"
        );
    }
}
