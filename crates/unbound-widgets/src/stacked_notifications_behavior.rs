
use accesskit::{Live, Role};
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::alert::{AlertDesc, Severity, emit_alert};
use crate::notice::{NoticeAnchor, NoticeChannel, NoticeEntry, NoticeManager};
use crate::primitive::outlined;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const CARD_RADIUS: f32 = 4.0;
const TITLE_FONT_SIZE: f32 = 13.0;
const DETAIL_FONT_SIZE: f32 = 11.0;
const PARITY_CHANNEL: NoticeChannel = NoticeChannel::Transient;
const PARITY_ANCHOR: NoticeAnchor = NoticeAnchor::TopCenter;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackedNotificationItem {
    pub title: String,
    pub summary: String,
}

impl StackedNotificationItem {
    #[must_use]
    pub fn new(title: impl Into<String>, summary: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            summary: summary.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct StackedNotificationsBehavior {
    manager: NoticeManager,
}

impl Default for StackedNotificationsBehavior {
    fn default() -> Self {
        Self::new()
    }
}

impl StackedNotificationsBehavior {
    #[must_use]
    pub fn new() -> Self {
        let manager = NoticeManager::new()
            .with_default_max_visible(1)
            .with_slot_max_visible(PARITY_CHANNEL, PARITY_ANCHOR, 1)
            .with_reduced_motion(true);
        Self { manager }
    }

    pub fn push(&mut self, item: StackedNotificationItem) -> u64 {
        let id = self.manager.allocate_id();
        let entry = NoticeEntry::standard_card(id, item.title, item.summary)
            .with_channel(PARITY_CHANNEL)
            .with_anchor(PARITY_ANCHOR)
            .with_severity(Severity::Success)
            .with_duration(None);
        let _ = self.manager.push(entry);
        id
    }

    pub fn dismiss_active(&mut self) -> bool {
        let Some(active_id) = self
            .manager
            .visible_entries(PARITY_CHANNEL, PARITY_ANCHOR)
            .first()
            .map(|entry| entry.id)
        else {
            return false;
        };
        self.manager.dismiss(active_id)
    }

    #[must_use]
    pub fn active(&self) -> Option<StackedNotificationItem> {
        let entry = self
            .manager
            .visible_entries(PARITY_CHANNEL, PARITY_ANCHOR)
            .into_iter()
            .next()?;
        Some(StackedNotificationItem::new(
            entry.display_title(),
            entry.body.clone(),
        ))
    }

    #[must_use]
    pub fn queued_count(&self) -> usize {
        self.manager.hidden_count_for(PARITY_CHANNEL, PARITY_ANCHOR)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.manager.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.manager.is_empty()
    }

    pub fn clear(&mut self) {
        self.manager.clear();
    }

    #[must_use]
    pub const fn manager(&self) -> &NoticeManager {
        &self.manager
    }

    pub fn manager_mut(&mut self) -> &mut NoticeManager {
        &mut self.manager
    }

    #[must_use]
    pub fn to_desc(&self, rect: Rect) -> Option<StackedNotificationsBehaviorDesc> {
        StackedNotificationsBehaviorDesc::from_notice_manager(
            rect,
            &self.manager,
            PARITY_CHANNEL,
            PARITY_ANCHOR,
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StackedNotificationsBehaviorDesc {
    pub rect: Rect,
    pub active: StackedNotificationItem,
    pub queued_count: usize,
    pub label: String,
    pub z: f32,
}

impl StackedNotificationsBehaviorDesc {
    #[must_use]
    pub fn new(rect: Rect, active: StackedNotificationItem, queued_count: usize) -> Self {
        Self {
            rect,
            active,
            queued_count,
            label: "StackedNotificationsBehavior".to_owned(),
            z: 710.0,
        }
    }

    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, StackedNotificationItem::new("Saved", "2 queued"), 2)
    }

    #[must_use]
    pub fn from_notice_manager(
        rect: Rect,
        manager: &NoticeManager,
        channel: NoticeChannel,
        anchor: NoticeAnchor,
    ) -> Option<Self> {
        let top = manager.visible_entries(channel, anchor).into_iter().next()?;
        let queued = manager.hidden_count_for(channel, anchor);
        let summary = if !top.body.is_empty() {
            top.body.clone()
        } else if queued > 0 {
            format!("{queued} queued")
        } else {
            String::new()
        };
        Some(Self::new(
            rect,
            StackedNotificationItem::new(top.display_title(), summary),
            queued,
        ))
    }

    #[must_use]
    pub fn to_notice_manager(&self) -> NoticeManager {
        let mut queue = StackedNotificationsBehavior::new();
        for idx in 0..self.queued_count {
            let _ = queue.push(StackedNotificationItem::new(
                format!("Queued {}", idx + 1),
                String::new(),
            ));
        }
        let _ = queue.push(self.active.clone());
        queue.manager
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

#[must_use]
pub fn emit_stacked_notifications_behavior(
    node: u64,
    desc: &StackedNotificationsBehaviorDesc,
    state: ControlState,
) -> WidgetOutput {
    emit_stacked_notifications_behavior_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_stacked_notifications_behavior_with_shaper<
    F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>,
>(
    node: u64,
    desc: &StackedNotificationsBehaviorDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let back_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::SURFACE_SUNKEN
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };

    let stack_offset = 6.0_f32;
    let back_rect = Rect::new(
        desc.rect.origin.x + 8.0,
        desc.rect.origin.y + stack_offset,
        (desc.rect.width() - 16.0).max(0.0),
        (desc.rect.height() - stack_offset).max(0.0),
    );
    let back_prim = outlined(
        back_rect,
        CARD_RADIUS,
        back_bg,
        border,
        1.0,
        0.0,
        base_z,
    );

    let front_h = (desc.rect.height() - stack_offset).max(0.0);
    let front_rect = Rect::new(desc.rect.origin.x, desc.rect.origin.y, desc.rect.width(), front_h);
    let mut front_alert = AlertDesc::new(front_rect, Severity::Success, desc.active.title.clone())
        .with_message(desc.active.summary.clone())
        .copyable(false);
    front_alert.radius = CARD_RADIUS;
    front_alert.z = base_z.saturating_add(1);

    let content_r = front_alert.content_rect();
    let title_origin = Vec2::new(content_r.origin.x, front_rect.origin.y + 8.0);
    let summary_origin = Vec2::new(content_r.origin.x, front_rect.origin.y + 26.0);
    let mut all_glyphs = shape(&desc.active.title, title_origin, TITLE_FONT_SIZE);
    all_glyphs.extend(shape(&desc.active.summary, summary_origin, DETAIL_FONT_SIZE));

    let mut out = emit_alert(node, &front_alert, &all_glyphs, state);
    out.primitives.insert(0, back_prim);

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, CARD_RADIUS));

    out.hit = (!disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
            Shape::Rounded {
                radii: [CARD_RADIUS; 4],
                corner_n: 2.0,
            },
        )
    });
    out.a11y = Some(
        A11yNode::new(
            Role::Status,
            if desc.active.title.trim().is_empty() {
                "Notification".to_owned()
            } else {
                desc.active.title.clone()
            },
            desc.rect,
        )
        .with_live(Live::Polite)
        .disabled(disabled),
    );
    out.focusable = !disabled;
    out.focus_visual = focus_visual;
    out
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::stacked_notifications_behavior::{
        StackedNotificationItem, StackedNotificationsBehavior, StackedNotificationsBehaviorDesc,
        emit_stacked_notifications_behavior,
    };
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_saved_and_queued_summary() {
        let desc =
            StackedNotificationsBehaviorDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 56.0));
        assert_eq!(desc.active.title, "Saved");
        assert_eq!(desc.active.summary, "2 queued");
        assert_eq!(desc.queued_count, 2);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc =
            StackedNotificationsBehaviorDesc::default_parity(Rect::new(0.0, 0.0, 240.0, 56.0));
        let mut counts = Vec::with_capacity(24);
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(
                            emit_stacked_notifications_behavior(1, &desc, state)
                                .primitives
                                .len(),
                        );
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn queue_delegates_to_notice_manager_and_promotes_on_dismiss() {
        let mut queue = StackedNotificationsBehavior::new();
        assert!(queue.is_empty());
        assert_eq!(queue.queued_count(), 0);

        let _ = queue.push(StackedNotificationItem::new("First", "Queued first"));
        let _ = queue.push(StackedNotificationItem::new("Second", "Queued second"));
        let _ = queue.push(StackedNotificationItem::new("Third", "Latest active"));

        assert_eq!(queue.len(), 3);
        assert_eq!(queue.queued_count(), 2);
        let desc = queue
            .to_desc(Rect::new(0.0, 0.0, 240.0, 56.0))
            .expect("active notification projected from NoticeManager");
        assert_eq!(desc.queued_count, 2);
        assert_eq!(desc.active.title, "Third");

        assert!(queue.dismiss_active());
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.queued_count(), 1);

        let out = emit_stacked_notifications_behavior(7, &desc, ControlState::default());
        assert!(
            out.primitives
                .iter()
                .all(|p| p.radii().iter().all(|&r| r < 100.0)),
            "stacked notification parity shell must not emit 999.0 pill radii"
        );
        assert!(
            out.primitives
                .iter()
                .any(|p| p.border_token_or_tex == u32::from(Token::CARD_BORDER.raw())),
            "stacked notification parity shell must use 1px Token::CARD_BORDER"
        );
    }

    #[test]
    fn descriptor_round_trips_through_notice_manager_snapshot() {
        let rect = Rect::new(0.0, 0.0, 260.0, 56.0);
        let original = StackedNotificationsBehaviorDesc::default_parity(rect);
        let manager = original.to_notice_manager();
        assert_eq!(manager.len(), 3);
        let projected = StackedNotificationsBehaviorDesc::from_notice_manager(
            rect,
            &manager,
            crate::notice::NoticeChannel::Transient,
            crate::notice::NoticeAnchor::TopCenter,
        )
        .expect("projected parity descriptor");
        assert_eq!(projected.active.title, original.active.title);
        assert_eq!(projected.queued_count, original.queued_count);
    }
}
