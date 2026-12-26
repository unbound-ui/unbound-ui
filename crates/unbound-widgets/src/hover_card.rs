
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{OverlayElevationTier, Token};

use crate::overlay::{OverlayEntry, PlacedPopup, Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup};
use crate::primitive::surface;
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride};
use crate::{ControlState, WidgetOutput};

pub const HOVER_CARD_DELAY_MS: f32 = 500.0;
pub const HOVER_CARD_GRACE_MS: f32 = 150.0;
pub const HOVER_CARD_RADIUS: f32 = 8.0;

#[derive(Clone, Debug, PartialEq)]
pub struct HoverCardDesc {
    pub anchor: Rect,
    pub viewport: Rect,
    pub size: Vec2,
    pub placement: Placement,
    pub delay_ms: f32,
    pub grace_ms: f32,
    pub radius: f32,
    pub z: u16,
    pub surface_override: Option<SurfaceOverride>,
}

impl HoverCardDesc {
    #[must_use]
    pub fn new(anchor: Rect, viewport: Rect, size: Vec2) -> Self {
        Self {
            anchor,
            viewport,
            size,
            placement: Placement::BottomStart,
            delay_ms: HOVER_CARD_DELAY_MS,
            grace_ms: HOVER_CARD_GRACE_MS,
            radius: HOVER_CARD_RADIUS,
            z: 935,
            surface_override: None,
        }
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub fn with_placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    #[must_use]
    pub fn rect(&self) -> Rect {
        let min_size = Vec2::new(self.size.x.min(120.0), self.size.y.min(64.0));
        let placed: PlacedPopup = place_adaptive_popup(
            self.anchor,
            self.size,
            min_size,
            self.viewport,
            self.placement,
            TOOLTIP_VIEWPORT_MARGIN,
        );
        placed.rect
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HoverCardState {
    visible: bool,
    anchor: Option<u64>,
    now_ms: f32,
    hovered_since: Option<f32>,
    hide_at: Option<f32>,
}

impl HoverCardState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn visible(&self) -> bool {
        self.visible
    }

    pub fn update(
        &mut self,
        desc: &HoverCardDesc,
        hovered: Option<u64>,
        over_card: bool,
        dt_ms: f32,
    ) -> bool {
        let was = self.visible;
        let previous = self.now_ms;
        self.now_ms += dt_ms.max(0.0);

        match hovered {
            Some(node) => {
                if self.anchor != Some(node) {
                    self.anchor = Some(node);
                    self.visible = false;
                    self.hide_at = None;
                    self.hovered_since = Some(previous);
                }
            }
            None => {
                if self.anchor.is_some() {
                    self.anchor = None;
                    self.hovered_since = None;
                }
            }
        }

        if !self.visible {
            if let Some(since) = self.hovered_since {
                if self.anchor.is_some() && self.now_ms - since >= desc.delay_ms.max(0.0) {
                    self.visible = true;
                }
            }
        }

        if self.visible {
            if hovered.is_some() || over_card {
                self.hide_at = None;
            } else {
                let hide_at = *self
                    .hide_at
                    .get_or_insert(previous + desc.grace_ms.max(0.0));
                if self.now_ms >= hide_at {
                    self.visible = false;
                    self.hide_at = None;
                    self.hovered_since = None;
                    self.anchor = None;
                }
            }
        }

        self.visible != was
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.anchor = None;
        self.hovered_since = None;
        self.hide_at = None;
    }
}

#[must_use]
pub fn emit_hover_card(
    node: u64,
    anchor_node: u64,
    desc: &HoverCardDesc,
    card_glyphs: &[GlyphQuad],
    state: ControlState,
) -> (WidgetOutput, OverlayEntry) {
    let rect = desc.rect();
    let chrome = SurfaceChrome::overlay(rect, 0)
        .with_node(node)
        .with_radius(desc.radius)
        .with_elevation(OverlayElevationTier::Flyout)
        .with_override_opt(desc.surface_override);
    let mut overlay = crate::OverlaySurface::popover(node, rect)
        .with_clip_to_bounds(false)
        .with_surface_chrome(chrome);
    crate::primitive::glyphs(
        card_glyphs,
        Token::TEXT_PRIMARY,
        1,
        &mut overlay.primitives,
        &mut overlay.payloads,
    );
    overlay.hits.push(
        HitRegion::new(node, HitLayer::TopMost, 0, rect).with_cursor(CursorKind::Default),
    );
    let a11y = A11yNode::new(Role::Group, "Hover card", rect).disabled(state.disabled);
    overlay.a11y.push((node, a11y));

    let mut out = WidgetOutput::default();
    out.overlays.push(overlay);
    (
        out,
        OverlayEntry::popover(
            node,
            crate::overlay::OverlayAnchor::Mounted(crate::overlay::MountedKey::from_raw(
                anchor_node,
            )),
            rect,
        ),
    )
}

pub const EMPTY_ICON: f32 = 48.0;
pub const EMPTY_ACTION_SIZE: (f32, f32) = (120.0, 32.0);

#[derive(Clone, Debug, PartialEq)]
pub struct EmptyStateDesc {
    pub rect: Rect,
    pub title: String,
    pub message: String,
    pub action_label: Option<String>,
    pub z: u16,
}

impl EmptyStateDesc {
    #[must_use]
    pub fn new(rect: Rect, title: impl Into<String>) -> Self {
        Self {
            rect,
            title: title.into(),
            message: String::new(),
            action_label: None,
            z: 520,
        }
    }

    #[must_use]
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }

    #[must_use]
    pub fn with_action(mut self, label: impl Into<String>) -> Self {
        self.action_label = Some(label.into());
        self
    }

    fn content_height(&self) -> f32 {
        let mut height = EMPTY_ICON + 12.0 + 24.0;
        if !self.message.is_empty() {
            height += 6.0 + 20.0;
        }
        if self.action_label.is_some() {
            height += 16.0 + EMPTY_ACTION_SIZE.1;
        }
        height
    }

    fn content_top(&self) -> f32 {
        self.rect.origin.y + (self.rect.size.y - self.content_height()).max(0.0) * 0.5
    }

    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        Rect::new(
            self.rect.center().x - EMPTY_ICON * 0.5,
            self.content_top(),
            EMPTY_ICON,
            EMPTY_ICON,
        )
    }

    #[must_use]
    pub fn title_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.icon_rect().max().y + 12.0,
            self.rect.size.x,
            24.0,
        )
    }

    #[must_use]
    pub fn message_rect(&self) -> Rect {
        Rect::new(
            self.rect.origin.x,
            self.title_rect().max().y + 6.0,
            self.rect.size.x,
            20.0,
        )
    }

    #[must_use]
    pub fn action_rect(&self) -> Option<Rect> {
        self.action_label.as_ref().map(|_| {
            let top = if self.message.is_empty() {
                self.title_rect().max().y + 16.0
            } else {
                self.message_rect().max().y + 16.0
            };
            Rect::new(
                self.rect.center().x - EMPTY_ACTION_SIZE.0 * 0.5,
                top,
                EMPTY_ACTION_SIZE.0,
                EMPTY_ACTION_SIZE.1,
            )
        })
    }
}

#[derive(Clone, Debug)]
pub struct EmptyStateOutput {
    pub output: WidgetOutput,
    pub action: Option<HitRegion>,
}

#[must_use]
pub fn emit_empty_state(
    node: u64,
    desc: &EmptyStateDesc,
    empty_glyphs: &[GlyphQuad],
    control: ControlState,
) -> EmptyStateOutput {
    let icon = desc.icon_rect();
    let mut primitives = Vec::with_capacity(5 + empty_glyphs.len());
    primitives.push(surface(
        icon,
        icon.size.x * 0.5,
        Token::SURFACE_SUNKEN,
        desc.z,
    ));
    primitives.push(surface(
        Rect::new(
            icon.origin.x + 12.0,
            icon.origin.y + 16.0,
            icon.size.x - 24.0,
            icon.size.y - 28.0,
        ),
        3.0,
        Token::PRIMARY_SOFT,
        desc.z + 1,
    ));
    let mut payloads = Vec::with_capacity(empty_glyphs.len());
    crate::primitive::glyphs(
        empty_glyphs,
        Token::TEXT_PRIMARY,
        desc.z + 1,
        &mut primitives,
        &mut payloads,
    );

    let action = desc.action_rect();
    let mut focus_visual = None;
    if let Some(action) = action {
        primitives.push(surface(action, 4.0, Token::PRIMARY_SOFT, desc.z + 1));
        focus_visual = control
            .focus_visible
            .then(|| crate::FocusVisualSpec::standard(action, 4.0));
    }

    let mut a11y = A11yNode::new(Role::Group, desc.title.clone(), desc.rect);
    a11y.description = desc.message.clone();

    EmptyStateOutput {
        output: WidgetOutput {
            primitives,
            payloads,
            hit: None,
            a11y: Some(a11y),
            focusable: false,
            focus_visual,
            ..Default::default()
        },
        action: action.map(|action| {
            HitRegion::new(node, HitLayer::TopMost, u32::from(desc.z), action)
                .with_cursor(CursorKind::Pointer)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Rect {
        Rect::new(0.0, 0.0, 1280.0, 720.0)
    }

    fn card() -> HoverCardDesc {
        HoverCardDesc::new(
            Rect::new(200.0, 200.0, 120.0, 32.0),
            viewport(),
            Vec2::new(240.0, 160.0),
        )
    }

    #[test]
    fn the_card_waits_for_the_delay_and_shows_once() {
        let desc = card();
        let mut state = HoverCardState::new();
        assert!(!state.update(&desc, Some(7), false, 499.0));
        assert!(!state.visible());
        assert!(state.update(&desc, Some(7), false, 2.0));
        assert!(state.visible());
        assert!(!state.update(&desc, Some(7), false, 16.0));
    }

    #[test]
    fn leaving_the_trigger_before_the_delay_cancels_it() {
        let desc = card();
        let mut state = HoverCardState::new();
        state.update(&desc, Some(7), false, 300.0);
        state.update(&desc, None, false, 16.0);
        assert!(!state.update(&desc, None, false, 500.0));
        assert!(!state.visible());
    }

    #[test]
    fn moving_into_the_card_keeps_it_open() {
        let desc = card();
        let mut state = HoverCardState::new();
        state.update(&desc, Some(7), false, 500.0);
        assert!(state.visible());
        state.update(&desc, None, true, 16.0);
        assert!(!state.update(&desc, None, true, 500.0));
        assert!(state.visible());
    }

    #[test]
    fn leaving_both_waits_for_the_grace_period() {
        let desc = card();
        let mut state = HoverCardState::new();
        state.update(&desc, Some(7), false, 500.0);
        state.update(&desc, None, false, 100.0);
        assert!(state.visible());
        assert!(state.update(&desc, None, false, 60.0));
        assert!(!state.visible());
    }

    #[test]
    fn the_card_stays_inside_the_viewport() {
        let mut desc = card();
        desc.anchor = Rect::new(1200.0, 690.0, 60.0, 24.0);
        let rect = desc.rect();
        assert!(viewport().contains_rect(&rect));
    }

    #[test]
    fn the_card_is_interactive_unlike_a_tooltip() {
        let desc = card();
        let (output, entry) = emit_hover_card(9, 4, &desc, &[], ControlState::default());
        assert_eq!(output.overlays.len(), 1);
        let hit = &output.overlays[0].hits[0];
        assert_eq!(hit.node, 9);
        assert_eq!(hit.cursor, Some(CursorKind::Default));
        assert_eq!(entry.geometry_anchor, Some(4));
        assert_eq!(entry.lifecycle_anchor, Some(4));
        assert!(output.overlays[0].surface_chrome.is_some());
        let mut collector = crate::SceneCollector::new(0);
        collector.push(9, output);
        assert_eq!(collector.primitives.len(), 1);
        assert_eq!(collector.backdrops.len(), 1);
    }

    fn empty() -> EmptyStateDesc {
        EmptyStateDesc::new(Rect::new(0.0, 0.0, 600.0, 400.0), "Nothing here yet")
            .with_message("Create your first item to begin.")
            .with_action("Create")
    }

    #[test]
    fn the_empty_state_is_vertically_centred() {
        let desc = empty();
        let icon = desc.icon_rect();
        assert_eq!(icon.center().x, desc.rect.center().x);
        let top_gap = icon.origin.y - desc.rect.origin.y;
        let bottom_gap = desc.rect.max().y - desc.action_rect().unwrap().max().y;
        assert!(
            (top_gap - bottom_gap).abs() < 0.5,
            "{top_gap} vs {bottom_gap}"
        );
    }

    #[test]
    fn the_empty_state_without_an_action_has_no_hit_region() {
        let desc = EmptyStateDesc::new(Rect::new(0.0, 0.0, 600.0, 400.0), "Empty");
        let output = emit_empty_state(3, &desc, &[], ControlState::default());
        assert!(output.action.is_none());
        assert!(output.output.hit.is_none());
        assert_eq!(output.output.a11y.map(|node| node.role), Some(Role::Group));
    }

    #[test]
    fn the_empty_state_action_is_clickable() {
        let desc = empty();
        let output = emit_empty_state(3, &desc, &[], ControlState::default());
        let action = output.action.expect("action");
        assert_eq!(action.bounds, desc.action_rect().unwrap());
        assert_eq!(action.cursor, Some(CursorKind::Pointer));
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = empty();
        let mut counts = Vec::new();
        for phase in [
            crate::PointerPhase::Idle,
            crate::PointerPhase::Hovered,
            crate::PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let output = emit_empty_state(3, &desc, &[], control);
                        counts.push(output.output.primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }
}
