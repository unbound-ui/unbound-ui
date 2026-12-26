use accesskit::Role;
use smallvec::SmallVec;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{
    ExternalTextureFilter, GpuPayload, ImageChannelMask, PrimType, SubElement,
};
use unbound_icons::{IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitLayer, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{AlignX, AlignY, TextCtx};
use crate::icon_renderer::IconDrawCommand;
use crate::overlay::{
    OverlayEntry, OverlayMotionKind, PlacedPopup, Placement, ResolvedOverlayMotion,
    TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup,
};
use crate::primitive::{glyphs as emit_glyphs, instance, outlined};
use crate::surface_chrome::{SurfaceChrome, SurfaceOverride};
use crate::{OverlaySurface, WidgetOutput};

pub const TAB_HOVER_PREVIEW_DELAY_MS: f32 = 400.0;

pub const TAB_HOVER_PREVIEW_WARMUP_MS: f32 = 300.0;

pub const TAB_HOVER_PREVIEW_BRIDGE_GRACE_MS: f32 = 180.0;

pub const TAB_PREVIEW_CARD_WIDTH: f32 = 360.0;

const TAB_PREVIEW_MIN_MEDIA_EXTENT: f32 = 16.0;

pub const TAB_PREVIEW_CARD_RADIUS: f32 = 8.0;

pub const TAB_PREVIEW_CARD_PADDING: f32 = 12.0;

pub const TAB_PREVIEW_CARD_SHADOW: f32 = 22.0;

const TAB_PREVIEW_MEDIA_RADIUS: f32 = 4.0;

const TAB_PREVIEW_TITLE_FONT_SIZE: f32 = 13.0;

const TAB_PREVIEW_SUBTITLE_FONT_SIZE: f32 = 11.5;

const TAB_PREVIEW_BADGE_FONT_SIZE: f32 = 10.5;

const TAB_PREVIEW_HEADER_ICON_SIZE: f32 = 16.0;

const TAB_PREVIEW_L3_ICON_BOX: f32 = 32.0;

const TAB_PREVIEW_L3_ICON_SIZE: f32 = 18.0;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HoverPreviewSessionConfig {
    pub delay_ms: f32,
    pub warmup_ms: f32,
    pub bridge_grace_ms: f32,
}

impl Default for HoverPreviewSessionConfig {
    fn default() -> Self {
        Self {
            delay_ms: TAB_HOVER_PREVIEW_DELAY_MS,
            warmup_ms: TAB_HOVER_PREVIEW_WARMUP_MS,
            bridge_grace_ms: TAB_HOVER_PREVIEW_BRIDGE_GRACE_MS,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverPreviewTarget {
    pub group_id: u64,
    pub tab_id: u64,
    pub anchor_node: u64,
    pub owned_nodes: SmallVec<[u64; 4]>,
}

impl HoverPreviewTarget {
    #[must_use]
    pub fn new(group_id: u64, tab_id: u64, anchor_node: u64) -> Self {
        Self {
            group_id,
            tab_id,
            anchor_node,
            owned_nodes: SmallVec::new(),
        }
    }

    #[must_use]
    pub fn with_owned_node(mut self, child_node: u64) -> Self {
        if child_node != self.anchor_node && !self.owned_nodes.contains(&child_node) {
            self.owned_nodes.push(child_node);
        }
        self
    }

    #[must_use]
    pub fn with_owned_nodes(mut self, children: impl IntoIterator<Item = u64>) -> Self {
        for child in children {
            if child != self.anchor_node && !self.owned_nodes.contains(&child) {
                self.owned_nodes.push(child);
            }
        }
        self
    }

    #[must_use]
    pub fn owns_node(&self, node: u64) -> bool {
        self.anchor_node == node || self.owned_nodes.contains(&node)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub enum HoverPreviewPhase {
    #[default]
    Hidden,
    Pending {
        group_id: u64,
        tab_id: u64,
        anchor_node: u64,
        remaining_ms: f32,
    },
    Visible {
        group_id: u64,
        tab_id: u64,
        anchor_node: u64,
        bridge_grace_remaining_ms: Option<f32>,
    },
}

#[derive(Clone, Debug)]
pub struct HoverPreviewStepInput<'a> {
    pub hovered_node: Option<u64>,
    pub targets: &'a [HoverPreviewTarget],
    pub pointer_over_card: bool,
    pub preview_suppressed: bool,
    pub vertical_strip_expand_steady: bool,
    pub dt_ms: f32,
}

impl<'a> HoverPreviewStepInput<'a> {
    #[must_use]
    pub const fn new(
        hovered_node: Option<u64>,
        targets: &'a [HoverPreviewTarget],
        dt_ms: f32,
    ) -> Self {
        Self {
            hovered_node,
            targets,
            pointer_over_card: false,
            preview_suppressed: false,
            vertical_strip_expand_steady: true,
            dt_ms,
        }
    }

    #[must_use]
    pub const fn with_pointer_over_card(mut self, pointer_over_card: bool) -> Self {
        self.pointer_over_card = pointer_over_card;
        self
    }

    #[must_use]
    pub const fn with_preview_suppressed(mut self, suppressed: bool) -> Self {
        self.preview_suppressed = suppressed;
        self
    }

    #[must_use]
    pub const fn with_vertical_strip_expand_steady(mut self, steady: bool) -> Self {
        self.vertical_strip_expand_steady = steady;
        self
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct HoverPreviewTransition {
    pub visibility_changed: bool,
    pub active_tab_changed: bool,
    pub needs_tick: bool,
}

impl HoverPreviewTransition {
    #[must_use]
    pub const fn needs_repaint(self) -> bool {
        self.visibility_changed || self.active_tab_changed
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HoverPreviewSession {
    config: HoverPreviewSessionConfig,
    phase: HoverPreviewPhase,
    now_ms: f32,
    last_warmup_group: Option<u64>,
    last_hidden_at_ms: Option<f32>,
}

impl Default for HoverPreviewSession {
    fn default() -> Self {
        Self::new()
    }
}

impl HoverPreviewSession {
    #[must_use]
    pub fn new() -> Self {
        Self::with_config(HoverPreviewSessionConfig::default())
    }

    #[must_use]
    pub fn with_config(config: HoverPreviewSessionConfig) -> Self {
        Self {
            config: HoverPreviewSessionConfig {
                delay_ms: config.delay_ms.max(0.0),
                warmup_ms: config.warmup_ms.max(0.0),
                bridge_grace_ms: config.bridge_grace_ms.max(0.0),
            },
            phase: HoverPreviewPhase::Hidden,
            now_ms: 0.0,
            last_warmup_group: None,
            last_hidden_at_ms: None,
        }
    }

    #[must_use]
    pub const fn config(&self) -> HoverPreviewSessionConfig {
        self.config
    }

    #[must_use]
    pub const fn phase(&self) -> HoverPreviewPhase {
        self.phase
    }

    #[must_use]
    pub const fn is_visible(&self) -> bool {
        matches!(self.phase, HoverPreviewPhase::Visible { .. })
    }

    #[must_use]
    pub const fn active_tab(&self) -> Option<(u64, u64)> {
        match self.phase {
            HoverPreviewPhase::Visible {
                group_id, tab_id, ..
            } => Some((group_id, tab_id)),
            HoverPreviewPhase::Hidden | HoverPreviewPhase::Pending { .. } => None,
        }
    }

    #[must_use]
    pub const fn active_anchor_node(&self) -> Option<u64> {
        match self.phase {
            HoverPreviewPhase::Visible { anchor_node, .. } => Some(anchor_node),
            HoverPreviewPhase::Hidden | HoverPreviewPhase::Pending { .. } => None,
        }
    }

    #[must_use]
    pub const fn needs_timer_tick(&self) -> bool {
        match self.phase {
            HoverPreviewPhase::Pending { .. } => true,
            HoverPreviewPhase::Visible {
                bridge_grace_remaining_ms,
                ..
            } => bridge_grace_remaining_ms.is_some(),
            HoverPreviewPhase::Hidden => false,
        }
    }

    #[must_use]
    pub const fn next_deadline_ms(&self) -> Option<f32> {
        match self.phase {
            HoverPreviewPhase::Pending { remaining_ms, .. } => Some(remaining_ms),
            HoverPreviewPhase::Visible {
                bridge_grace_remaining_ms,
                ..
            } => bridge_grace_remaining_ms,
            HoverPreviewPhase::Hidden => None,
        }
    }

    pub fn dismiss(&mut self) {
        if let HoverPreviewPhase::Visible { group_id, .. } = self.phase {
            self.last_warmup_group = Some(group_id);
            self.last_hidden_at_ms = Some(self.now_ms);
        }
        self.phase = HoverPreviewPhase::Hidden;
    }

    pub fn dismiss_and_clear_warmup(&mut self) {
        self.phase = HoverPreviewPhase::Hidden;
        self.last_warmup_group = None;
        self.last_hidden_at_ms = None;
    }

    #[must_use]
    pub fn is_group_warm(&self, group_id: u64) -> bool {
        match (self.last_warmup_group, self.last_hidden_at_ms) {
            (Some(warm_group), Some(hidden_at)) if warm_group == group_id => {
                (self.now_ms - hidden_at) <= self.config.warmup_ms
            }
            _ => false,
        }
    }

    pub fn step(&mut self, input: HoverPreviewStepInput<'_>) -> HoverPreviewTransition {
        let prev_visible = self.is_visible();
        let prev_active = self.active_tab();

        let dt = if input.dt_ms.is_finite() {
            input.dt_ms.max(0.0)
        } else {
            0.0
        };
        self.now_ms += dt;

        if input.preview_suppressed || !input.vertical_strip_expand_steady {
            self.dismiss_and_clear_warmup();
            return HoverPreviewTransition {
                visibility_changed: prev_visible != self.is_visible(),
                active_tab_changed: prev_active != self.active_tab(),
                needs_tick: false,
            };
        }

        let hovered_target = input
            .hovered_node
            .and_then(|node| input.targets.iter().find(|t| t.owns_node(node)));

        match hovered_target {
            Some(target) => {
                self.step_with_hovered_target(target, dt);
            }
            None => {
                self.step_without_hovered_target(input.pointer_over_card, dt);
            }
        }

        HoverPreviewTransition {
            visibility_changed: prev_visible != self.is_visible(),
            active_tab_changed: prev_active != self.active_tab(),
            needs_tick: self.needs_timer_tick(),
        }
    }

    fn step_with_hovered_target(&mut self, target: &HoverPreviewTarget, dt_ms: f32) {
        match self.phase {
            HoverPreviewPhase::Visible {
                group_id, tab_id, ..
            } => {
                if group_id == target.group_id && tab_id == target.tab_id {
                    self.phase = HoverPreviewPhase::Visible {
                        group_id,
                        tab_id,
                        anchor_node: target.anchor_node,
                        bridge_grace_remaining_ms: None,
                    };
                } else if group_id == target.group_id {
                    self.phase = HoverPreviewPhase::Visible {
                        group_id: target.group_id,
                        tab_id: target.tab_id,
                        anchor_node: target.anchor_node,
                        bridge_grace_remaining_ms: None,
                    };
                } else {
                    self.last_warmup_group = Some(group_id);
                    self.last_hidden_at_ms = Some(self.now_ms);
                    self.enter_pending(target);
                }
            }
            HoverPreviewPhase::Pending {
                group_id,
                tab_id,
                remaining_ms,
                ..
            } => {
                if group_id == target.group_id && tab_id == target.tab_id {
                    let next_remaining = (remaining_ms - dt_ms).max(0.0);
                    if next_remaining <= 0.0 {
                        self.phase = HoverPreviewPhase::Visible {
                            group_id: target.group_id,
                            tab_id: target.tab_id,
                            anchor_node: target.anchor_node,
                            bridge_grace_remaining_ms: None,
                        };
                    } else {
                        self.phase = HoverPreviewPhase::Pending {
                            group_id,
                            tab_id,
                            anchor_node: target.anchor_node,
                            remaining_ms: next_remaining,
                        };
                    }
                } else if self.is_group_warm(target.group_id) {
                    self.phase = HoverPreviewPhase::Visible {
                        group_id: target.group_id,
                        tab_id: target.tab_id,
                        anchor_node: target.anchor_node,
                        bridge_grace_remaining_ms: None,
                    };
                } else {
                    self.enter_pending(target);
                }
            }
            HoverPreviewPhase::Hidden => {
                if self.is_group_warm(target.group_id) || self.config.delay_ms <= 0.0 {
                    self.phase = HoverPreviewPhase::Visible {
                        group_id: target.group_id,
                        tab_id: target.tab_id,
                        anchor_node: target.anchor_node,
                        bridge_grace_remaining_ms: None,
                    };
                } else {
                    self.enter_pending(target);
                }
            }
        }
    }

    fn step_without_hovered_target(&mut self, pointer_over_card: bool, dt_ms: f32) {
        match self.phase {
            HoverPreviewPhase::Visible {
                group_id,
                tab_id,
                anchor_node,
                bridge_grace_remaining_ms,
            } => {
                if pointer_over_card {
                    self.phase = HoverPreviewPhase::Visible {
                        group_id,
                        tab_id,
                        anchor_node,
                        bridge_grace_remaining_ms: None,
                    };
                } else {
                    let remaining = match bridge_grace_remaining_ms {
                        Some(rem) => (rem - dt_ms).max(0.0),
                        None => (self.config.bridge_grace_ms - dt_ms).max(0.0),
                    };
                    if remaining <= 0.0 {
                        self.last_warmup_group = Some(group_id);
                        self.last_hidden_at_ms = Some(self.now_ms);
                        self.phase = HoverPreviewPhase::Hidden;
                    } else {
                        self.phase = HoverPreviewPhase::Visible {
                            group_id,
                            tab_id,
                            anchor_node,
                            bridge_grace_remaining_ms: Some(remaining),
                        };
                    }
                }
            }
            HoverPreviewPhase::Pending { .. } => {
                self.phase = HoverPreviewPhase::Hidden;
            }
            HoverPreviewPhase::Hidden => {}
        }
    }

    fn enter_pending(&mut self, target: &HoverPreviewTarget) {
        if self.config.delay_ms <= 0.0 {
            self.phase = HoverPreviewPhase::Visible {
                group_id: target.group_id,
                tab_id: target.tab_id,
                anchor_node: target.anchor_node,
                bridge_grace_remaining_ms: None,
            };
        } else {
            self.phase = HoverPreviewPhase::Pending {
                group_id: target.group_id,
                tab_id: target.tab_id,
                anchor_node: target.anchor_node,
                remaining_ms: self.config.delay_ms,
            };
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TabPreviewTier {
    L1WarmSnapshot,
    L2StaticSdr,
    L3MetadataFallback,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TabPreviewMedia {
    WarmSnapshot {
        slot: u32,
        physical_size: [u32; 2],
        linear_source: bool,
        stale: bool,
    },
    StaticSdrTexture {
        slot: u32,
        physical_size: [u32; 2],
        linear_source: bool,
    },
    #[default]
    MetadataFallback,
}

impl TabPreviewMedia {
    #[must_use]
    pub const fn warm_snapshot(
        slot: u32,
        physical_size: [u32; 2],
        linear_source: bool,
        stale: bool,
    ) -> Self {
        if slot == 0 || physical_size[0] == 0 || physical_size[1] == 0 {
            Self::MetadataFallback
        } else {
            Self::WarmSnapshot {
                slot,
                physical_size,
                linear_source,
                stale,
            }
        }
    }

    #[must_use]
    pub const fn static_sdr(slot: u32, physical_size: [u32; 2], linear_source: bool) -> Self {
        if slot == 0 || physical_size[0] == 0 || physical_size[1] == 0 {
            Self::MetadataFallback
        } else {
            Self::StaticSdrTexture {
                slot,
                physical_size,
                linear_source,
            }
        }
    }

    #[must_use]
    pub const fn effective_tier(self) -> TabPreviewTier {
        match self {
            Self::WarmSnapshot {
                slot,
                physical_size,
                ..
            } if slot > 0 && physical_size[0] > 0 && physical_size[1] > 0 => {
                TabPreviewTier::L1WarmSnapshot
            }
            Self::StaticSdrTexture {
                slot,
                physical_size,
                ..
            } if slot > 0 && physical_size[0] > 0 && physical_size[1] > 0 => {
                TabPreviewTier::L2StaticSdr
            }
            _ => TabPreviewTier::L3MetadataFallback,
        }
    }

    #[must_use]
    pub const fn ready_texture(self) -> Option<(u32, [u32; 2], bool)> {
        match self {
            Self::WarmSnapshot {
                slot,
                physical_size,
                linear_source,
                ..
            }
            | Self::StaticSdrTexture {
                slot,
                physical_size,
                linear_source,
            } if slot > 0 && physical_size[0] > 0 && physical_size[1] > 0 => {
                Some((slot, physical_size, linear_source))
            }
            _ => None,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabPreviewHostMode {
    #[default]
    InlineOverlay,
    FloatingHostOverflow,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabHoverPreviewCardDesc {
    pub anchor: Rect,
    pub viewport: Rect,
    pub placement: Placement,
    pub width: f32,
    pub title: String,
    pub subtitle: Option<String>,
    pub badge: Option<String>,
    pub icon: Option<IconSource>,
    pub media: TabPreviewMedia,
    pub radius: f32,
    pub elevation_shadow: f32,
    pub surface_override: Option<SurfaceOverride>,
    pub motion: OverlayMotionKind,
    pub reduced_motion: bool,
    pub host_mode: TabPreviewHostMode,
}

impl TabHoverPreviewCardDesc {
    #[must_use]
    pub fn new(anchor: Rect, viewport: Rect, title: impl Into<String>) -> Self {
        Self {
            anchor,
            viewport,
            placement: Placement::BottomStart,
            width: TAB_PREVIEW_CARD_WIDTH,
            title: title.into(),
            subtitle: None,
            badge: None,
            icon: None,
            media: TabPreviewMedia::MetadataFallback,
            radius: TAB_PREVIEW_CARD_RADIUS,
            elevation_shadow: TAB_PREVIEW_CARD_SHADOW,
            surface_override: None,
            motion: OverlayMotionKind::Fade,
            reduced_motion: false,
            host_mode: TabPreviewHostMode::InlineOverlay,
        }
    }

    #[must_use]
    pub const fn with_placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    #[must_use]
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width.max(180.0);
        self
    }

    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        let s = subtitle.into();
        self.subtitle = if s.is_empty() { None } else { Some(s) };
        self
    }

    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        let s = badge.into();
        self.badge = if s.is_empty() { None } else { Some(s) };
        self
    }

    #[must_use]
    pub fn with_icon(mut self, icon: IconSource) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub const fn with_media(mut self, media: TabPreviewMedia) -> Self {
        self.media = media;
        self
    }

    #[must_use]
    pub const fn with_surface_override(mut self, surface_override: SurfaceOverride) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub const fn with_motion(mut self, motion: OverlayMotionKind) -> Self {
        self.motion = motion;
        self
    }

    #[must_use]
    pub const fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }

    #[must_use]
    pub const fn with_host_mode(mut self, host_mode: TabPreviewHostMode) -> Self {
        self.host_mode = host_mode;
        self
    }

    #[must_use]
    pub const fn resolved_motion(&self) -> ResolvedOverlayMotion {
        self.motion.resolve(self.reduced_motion)
    }

    #[must_use]
    pub fn overlay_entry(&self, overlay_node: u64, anchor_node: u64) -> OverlayEntry {
        OverlayEntry::hover_preview(overlay_node, anchor_node, self.layout().outer_rect)
    }

    #[must_use]
    pub fn layout(&self) -> TabHoverPreviewCardLayout {
        let effective_tier = self.media.effective_tier();
        let ready_media = self.media.ready_texture();
        let has_media = ready_media.is_some();
        let pad = TAB_PREVIEW_CARD_PADDING;
        let width = self.width.max(180.0);
        let header_h = if has_media {
            if self.subtitle.is_some() { 36.0 } else { 22.0 }
        } else if self.subtitle.is_some() {
            42.0
        } else {
            32.0
        };
        let media_gap = if has_media { 8.0 } else { 0.0 };
        let safe_vp_w = (self.viewport.size.x - TOOLTIP_VIEWPORT_MARGIN * 2.0).max(0.0);
        let effective_w = if safe_vp_w > 0.0 {
            width.min(safe_vp_w)
        } else {
            width
        };
        let natural_inner_w = (effective_w - pad * 2.0).max(0.0);
        let natural_mh = match ready_media {
            Some((_, [phys_w, phys_h], _)) if phys_w > 0 && phys_h > 0 => {
                natural_inner_w * (phys_h as f32 / phys_w as f32)
            }
            _ => 0.0,
        };
        let natural_h = pad * 2.0 + header_h + media_gap + natural_mh;
        let natural_size = Vec2::new(effective_w, natural_h);
        let min_size = Vec2::new(effective_w.min(180.0), natural_h.min(64.0));

        let placed: PlacedPopup = place_adaptive_popup(
            self.anchor,
            natural_size,
            min_size,
            self.viewport,
            self.placement,
            TOOLTIP_VIEWPORT_MARGIN,
        );
        let outer = placed.rect;
        let inner_w = (outer.size.x - pad * 2.0).max(0.0);
        let header_rect = Rect::new(
            outer.origin.x + pad,
            outer.origin.y + pad,
            inner_w,
            header_h.min((outer.size.y - pad * 2.0).max(0.0)),
        );

        let (icon_rect, text_left) = if self.icon.is_some() {
            if has_media {
                let ir = Rect::new(
                    header_rect.origin.x,
                    header_rect.origin.y + ((20.0 - TAB_PREVIEW_HEADER_ICON_SIZE) * 0.5).max(0.0),
                    TAB_PREVIEW_HEADER_ICON_SIZE,
                    TAB_PREVIEW_HEADER_ICON_SIZE,
                );
                (
                    Some(ir),
                    header_rect.origin.x + TAB_PREVIEW_HEADER_ICON_SIZE + 8.0,
                )
            } else {
                let box_sz = TAB_PREVIEW_L3_ICON_BOX.min(header_rect.size.y);
                let ir = Rect::new(
                    header_rect.origin.x,
                    header_rect.origin.y + ((header_rect.size.y - box_sz) * 0.5).max(0.0),
                    box_sz,
                    box_sz,
                );
                (Some(ir), header_rect.origin.x + box_sz + 10.0)
            }
        } else {
            (None, header_rect.origin.x)
        };

        let badge_width = self
            .badge
            .as_ref()
            .map(|b| (b.chars().count() as f32 * 6.5 + 12.0).clamp(32.0, 76.0))
            .unwrap_or(0.0);
        let badge_rect = if badge_width > 0.0 && inner_w > badge_width + 64.0 {
            Some(Rect::new(
                header_rect.max().x - badge_width,
                header_rect.origin.y + 1.0,
                badge_width,
                18.0,
            ))
        } else {
            None
        };

        let title_right = badge_rect
            .map(|br| br.origin.x - 6.0)
            .unwrap_or(header_rect.max().x);
        let title_w = (title_right - text_left).max(0.0);
        let title_h = 20.0f32.min(header_rect.size.y);
        let title_rect = Rect::new(text_left, header_rect.origin.y, title_w, title_h);

        let subtitle_rect = if self.subtitle.is_some() && header_rect.size.y > title_h + 2.0 {
            let sub_y = header_rect.origin.y + title_h + 2.0;
            let sub_h = (header_rect.max().y - sub_y).max(0.0);
            let sub_w = (header_rect.max().x - text_left).max(0.0);
            Some(Rect::new(text_left, sub_y, sub_w, sub_h))
        } else {
            None
        };

        let media_rect = match ready_media {
            Some((_, [phys_w, phys_h], _)) if phys_w > 0 && phys_h > 0 => {
                let my = header_rect.max().y + media_gap;
                let avail_mh = (outer.max().y - pad - my).max(0.0);
                let aspect = phys_w as f32 / phys_h as f32;
                let slot_natural_mh = inner_w / aspect;
                let (fitted_w, fitted_h) = if avail_mh >= slot_natural_mh {
                    (inner_w, slot_natural_mh)
                } else {
                    let fw = (avail_mh * aspect).min(inner_w);
                    let fh = (fw / aspect).min(avail_mh);
                    (fw, fh)
                };
                if avail_mh >= TAB_PREVIEW_MIN_MEDIA_EXTENT
                    && fitted_w >= TAB_PREVIEW_MIN_MEDIA_EXTENT
                    && fitted_h >= TAB_PREVIEW_MIN_MEDIA_EXTENT
                {
                    let mx = outer.origin.x + pad + (inner_w - fitted_w) * 0.5;
                    Some(Rect::new(mx, my, fitted_w, fitted_h))
                } else {
                    None
                }
            }
            _ => None,
        };

        TabHoverPreviewCardLayout {
            outer_rect: outer,
            header_rect,
            icon_rect,
            badge_rect,
            title_rect,
            subtitle_rect,
            media_rect,
            chosen_placement: placed.chosen_placement,
            resolved_motion: self.resolved_motion(),
            effective_tier,
            host_mode: self.host_mode,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TabHoverPreviewCardLayout {
    pub outer_rect: Rect,
    pub header_rect: Rect,
    pub icon_rect: Option<Rect>,
    pub badge_rect: Option<Rect>,
    pub title_rect: Rect,
    pub subtitle_rect: Option<Rect>,
    pub media_rect: Option<Rect>,
    pub chosen_placement: Placement,
    pub resolved_motion: ResolvedOverlayMotion,
    pub effective_tier: TabPreviewTier,
    pub host_mode: TabPreviewHostMode,
}

#[must_use]
pub fn emit_tab_hover_preview_card(
    node: u64,
    anchor_node: u64,
    desc: &TabHoverPreviewCardDesc,
    text_ctx: &mut TextCtx<'_>,
) -> (WidgetOutput, OverlayEntry, TabHoverPreviewCardLayout) {
    let layout = desc.layout();
    let rect = layout.outer_rect;

    let chrome = SurfaceChrome::overlay(rect, 0)
        .with_node(node)
        .with_radius(desc.radius)
        .with_shadow(desc.elevation_shadow)
        .with_override_opt(desc.surface_override);

    let mut overlay = OverlaySurface::hover_preview(node, rect)
        .with_clip_to_bounds(false)
        .with_surface_chrome(chrome);

    if let (Some(icon_source), Some(icon_rect)) = (&desc.icon, layout.icon_rect) {
        let is_l3 = layout.effective_tier == TabPreviewTier::L3MetadataFallback;
        if is_l3 {
            overlay.primitives.push(outlined(
                icon_rect,
                6.0,
                Token::CONTROL_FILL,
                Token::CONTROL_STROKE,
                1.0,
                0.0,
                1,
            ));
        }
        let optical = if is_l3 {
            TAB_PREVIEW_L3_ICON_SIZE
        } else {
            TAB_PREVIEW_HEADER_ICON_SIZE
        };
        let mut icon_opts = IconRenderOptions::new(Token::TEXT_PRIMARY);
        icon_opts.z = 2;
        icon_opts.reduced_motion = desc.reduced_motion;
        overlay.icons.push(IconDrawCommand::centered(
            icon_source.clone(),
            icon_rect,
            optical,
            icon_opts,
        ));
    }

    if !desc.title.is_empty() && layout.title_rect.size.x > 1.0 {
        let title_quads = text_ctx.shape_line_ellipsized(
            &desc.title,
            layout.title_rect,
            TAB_PREVIEW_TITLE_FONT_SIZE,
            600,
            AlignX::Left,
            AlignY::Middle,
        );
        emit_glyphs(
            &title_quads,
            Token::TEXT_PRIMARY,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    }

    if let (Some(badge_text), Some(badge_rect)) = (&desc.badge, layout.badge_rect) {
        overlay.primitives.push(outlined(
            badge_rect,
            4.0,
            Token::CONTROL_FILL,
            Token::CONTROL_STROKE,
            1.0,
            0.0,
            1,
        ));
        let badge_inner = Rect::new(
            badge_rect.origin.x + 4.0,
            badge_rect.origin.y,
            (badge_rect.size.x - 8.0).max(0.0),
            badge_rect.size.y,
        );
        let badge_quads = text_ctx.shape_line_ellipsized(
            badge_text,
            badge_inner,
            TAB_PREVIEW_BADGE_FONT_SIZE,
            500,
            AlignX::Center,
            AlignY::Middle,
        );
        emit_glyphs(
            &badge_quads,
            Token::TEXT_SECONDARY,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    }

    if let (Some(sub_text), Some(sub_rect)) = (&desc.subtitle, layout.subtitle_rect) {
        if sub_rect.size.x > 1.0 && sub_rect.size.y > 1.0 {
            let sub_quads = text_ctx.shape_line_ellipsized(
                sub_text,
                sub_rect,
                TAB_PREVIEW_SUBTITLE_FONT_SIZE,
                400,
                AlignX::Left,
                AlignY::Middle,
            );
            emit_glyphs(
                &sub_quads,
                Token::TEXT_SECONDARY,
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
        }
    }

    if let (Some((slot, _phys, linear_source)), Some(media_rect)) =
        (desc.media.ready_texture(), layout.media_rect)
    {
        let mut img_prim = instance(
            media_rect,
            [TAB_PREVIEW_MEDIA_RADIUS; 4],
            Token::NONE,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Image,
            SubElement::Content,
            2,
        );
        img_prim.border_token_or_tex = slot;
        let payload_idx = overlay.payloads.len() as u32;
        img_prim.extra_payload_idx = payload_idx;
        let payload = GpuPayload::image_sampled(
            [0.0, 0.0],
            [1.0, 1.0],
            ImageChannelMask::Rgba,
            true,
            ExternalTextureFilter::Bilinear,
            false,
        )
        .with_image_linear_source(linear_source);
        overlay.payloads.push(payload);
        overlay.primitives.push(img_prim);
    }

    overlay
        .hits
        .push(HitRegion::new(node, HitLayer::TopMost, 0, rect).with_cursor(CursorKind::Default));
    let a11y_label = if desc.title.is_empty() {
        "Tab preview".to_string()
    } else {
        format!("Tab preview: {}", desc.title)
    };
    overlay
        .a11y
        .push((node, A11yNode::new(Role::Group, a11y_label, rect)));

    let mut out = WidgetOutput::default();
    out.overlays.push(overlay);
    let entry = desc.overlay_entry(node, anchor_node);
    (out, entry, layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_icons::FluentIcon;

    fn sample_targets() -> Vec<HoverPreviewTarget> {
        vec![
            HoverPreviewTarget::new(1, 10, 1001).with_owned_node(2001),
            HoverPreviewTarget::new(1, 11, 1002).with_owned_node(2002),
            HoverPreviewTarget::new(2, 20, 1003).with_owned_node(2003),
        ]
    }

    #[test]
    fn delay_400ms_and_same_group_300ms_zero_latency_switch() {
        let targets = sample_targets();
        let mut session = HoverPreviewSession::new();

        let _ = session.step(HoverPreviewStepInput::new(Some(1001), &targets, 0.0));
        let t1 = session.step(HoverPreviewStepInput::new(Some(1001), &targets, 200.0));
        assert!(!session.is_visible());
        assert!(!t1.visibility_changed);
        assert!(t1.needs_tick);

        let t2 = session.step(HoverPreviewStepInput::new(Some(1001), &targets, 200.0));
        assert!(session.is_visible());
        assert!(t2.visibility_changed);
        assert_eq!(session.active_tab(), Some((1, 10)));

        let t3 = session.step(HoverPreviewStepInput::new(Some(1002), &targets, 16.0));
        assert!(session.is_visible());
        assert!(t3.active_tab_changed);
        assert_eq!(session.active_tab(), Some((1, 11)));

        session.step(HoverPreviewStepInput::new(None, &targets, 200.0));
        assert!(!session.is_visible());
        assert!(session.is_group_warm(1));

        session.step(HoverPreviewStepInput::new(None, &targets, 250.0));
        assert!(session.is_group_warm(1));

        let t4 = session.step(HoverPreviewStepInput::new(Some(1001), &targets, 16.0));
        assert!(session.is_visible());
        assert!(t4.visibility_changed);
        assert_eq!(session.active_tab(), Some((1, 10)));
    }

    #[test]
    fn cross_group_isolation_requires_full_400ms_delay() {
        let targets = sample_targets();
        let mut session = HoverPreviewSession::new();

        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 0.0));
        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 400.0));
        assert_eq!(session.active_tab(), Some((1, 10)));

        let t_switch = session.step(HoverPreviewStepInput::new(Some(1003), &targets, 16.0));
        assert!(!session.is_visible());
        assert!(t_switch.visibility_changed);
        assert!(matches!(
            session.phase(),
            HoverPreviewPhase::Pending {
                group_id: 2,
                tab_id: 20,
                ..
            }
        ));

        session.step(HoverPreviewStepInput::new(Some(1003), &targets, 399.0));
        assert!(!session.is_visible());
        session.step(HoverPreviewStepInput::new(Some(1003), &targets, 1.0));
        assert_eq!(session.active_tab(), Some((2, 20)));
    }

    #[test]
    fn owned_child_node_like_close_button_does_not_flicker() {
        let targets = sample_targets();
        let mut session = HoverPreviewSession::new();

        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 0.0));
        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 250.0));
        session.step(HoverPreviewStepInput::new(Some(2001), &targets, 150.0));
        assert!(session.is_visible());
        assert_eq!(session.active_tab(), Some((1, 10)));

        let t = session.step(HoverPreviewStepInput::new(Some(2001), &targets, 50.0));
        assert!(session.is_visible());
        assert!(!t.visibility_changed);
        assert!(!t.active_tab_changed);
    }

    #[test]
    fn pointer_over_card_interactive_bridge_keeps_alive() {
        let targets = sample_targets();
        let mut session = HoverPreviewSession::new();

        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 0.0));
        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 400.0));
        assert!(session.is_visible());

        session.step(HoverPreviewStepInput::new(None, &targets, 100.0));
        assert!(session.is_visible());

        let t_bridge = session
            .step(HoverPreviewStepInput::new(None, &targets, 1000.0).with_pointer_over_card(true));
        assert!(session.is_visible());
        assert!(!t_bridge.needs_tick);

        session.step(HoverPreviewStepInput::new(None, &targets, 200.0));
        assert!(!session.is_visible());
    }

    #[test]
    fn suppressed_and_vertical_strip_unsteady_immediately_hide_and_clear_warmup() {
        let targets = sample_targets();
        let mut session = HoverPreviewSession::new();

        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 0.0));
        session.step(HoverPreviewStepInput::new(Some(1001), &targets, 400.0));
        assert!(session.is_visible());

        session.step(
            HoverPreviewStepInput::new(Some(1001), &targets, 16.0).with_preview_suppressed(true),
        );
        assert!(!session.is_visible());
        assert!(!session.is_group_warm(1));

        session.step(
            HoverPreviewStepInput::new(Some(1001), &targets, 500.0)
                .with_vertical_strip_expand_steady(false),
        );
        assert!(!session.is_visible());
    }

    #[test]
    fn card_l1_l2_l3_degradation_and_reduced_motion_contract() {
        let anchor = Rect::new(40.0, 20.0, 120.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);

        let degenerate = TabPreviewMedia::warm_snapshot(0, [256, 160], true, false);
        assert_eq!(degenerate, TabPreviewMedia::MetadataFallback);
        assert_eq!(
            degenerate.effective_tier(),
            TabPreviewTier::L3MetadataFallback
        );

        let desc_l3 = TabHoverPreviewCardDesc::new(anchor, viewport, "Workspace Overview")
            .with_subtitle("Inactive tab · metadata summary")
            .with_icon(IconSource::fluent(FluentIcon::Documents))
            .with_reduced_motion(true);
        let layout_l3 = desc_l3.layout();
        assert_eq!(layout_l3.effective_tier, TabPreviewTier::L3MetadataFallback);
        assert!(layout_l3.media_rect.is_none());
        assert_eq!(
            layout_l3.resolved_motion.effective_kind,
            OverlayMotionKind::None
        );
        assert_eq!(layout_l3.resolved_motion.enter_duration_ms, 0);
        assert_eq!(layout_l3.resolved_motion.exit_duration_ms, 0);
        assert!(!layout_l3.resolved_motion.allow_spatial_motion);

        let desc_l1 = TabHoverPreviewCardDesc::new(anchor, viewport, "Live Canvas")
            .with_media(TabPreviewMedia::warm_snapshot(7, [480, 270], true, false))
            .with_host_mode(TabPreviewHostMode::FloatingHostOverflow);
        let layout_l1 = desc_l1.layout();
        assert_eq!(layout_l1.effective_tier, TabPreviewTier::L1WarmSnapshot);
        assert!(layout_l1.media_rect.is_some());
        assert_eq!(
            layout_l1.host_mode,
            TabPreviewHostMode::FloatingHostOverflow
        );
    }

    #[test]
    fn overlay_entry_and_emit_share_hover_preview_single_source_of_truth() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: false,
        };
        let anchor = Rect::new(48.0, 12.0, 150.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 800.0, 500.0);
        let desc = TabHoverPreviewCardDesc::new(anchor, viewport, "Preview Tab");

        let direct_entry = desc.overlay_entry(7701, 1001);
        let (out, emitted_entry, layout) = emit_tab_hover_preview_card(7701, 1001, &desc, &mut ctx);

        assert_eq!(direct_entry.kind, crate::overlay::OverlayKind::HoverPreview);
        assert_eq!(direct_entry, emitted_entry);
        assert_eq!(emitted_entry.bounds, layout.outer_rect);
        assert_eq!(emitted_entry.geometry_anchor, Some(1001));
        assert_eq!(emitted_entry.lifecycle_anchor, Some(1001));
        assert_eq!(emitted_entry.focus_scope, None);
        assert_eq!(out.overlays.len(), 1);
        assert_eq!(
            out.overlays[0].kind,
            crate::overlay::OverlayKind::HoverPreview
        );
        assert!(
            out.overlays[0].hits.iter().any(|h| h.node == 7701),
            "TabHoverPreviewCard must preserve HitRegion for Interactive Bridge"
        );
    }
    #[test]
    fn default_card_width_is_360_and_l1_l2_preserve_aspect_without_fixed_height_cap() {
        let anchor = Rect::new(40.0, 20.0, 140.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 1440.0, 960.0);
        let expected_inner_w = TAB_PREVIEW_CARD_WIDTH - TAB_PREVIEW_CARD_PADDING * 2.0;
        assert!((TAB_PREVIEW_CARD_WIDTH - 360.0).abs() < 1e-3);
        assert!((expected_inner_w - 336.0).abs() < 1e-3);

        let cases: &[(&str, TabPreviewMedia, [u32; 2])] = &[
            (
                "landscape_16_9",
                TabPreviewMedia::warm_snapshot(11, [768, 432], true, false),
                [768, 432],
            ),
            (
                "square_1_1",
                TabPreviewMedia::static_sdr(12, [600, 600], false),
                [600, 600],
            ),
            (
                "portrait_2_3",
                TabPreviewMedia::warm_snapshot(13, [512, 768], true, false),
                [512, 768],
            ),
            (
                "ultrawide_32_9",
                TabPreviewMedia::static_sdr(14, [768, 216], false),
                [768, 216],
            ),
        ];

        for &(label, media, [pw, ph]) in cases {
            let desc = TabHoverPreviewCardDesc::new(anchor, viewport, label).with_media(media);
            let layout = desc.layout();
            assert!(
                (layout.outer_rect.size.x - 360.0).abs() < 1e-3,
                "{label}: outer width should stay at default 360.0, got {}",
                layout.outer_rect.size.x
            );
            let mr = layout
                .media_rect
                .unwrap_or_else(|| panic!("{label}: expected Some(media_rect)"));
            let expected_aspect = pw as f32 / ph as f32;
            let actual_aspect = mr.size.x / mr.size.y;
            assert!(
                (actual_aspect - expected_aspect).abs() < 1e-3,
                "{label}: aspect mismatch expected={expected_aspect} actual={actual_aspect}"
            );
            assert!(
                (mr.size.x - expected_inner_w).abs() < 1e-3,
                "{label}: unconstrained slot should fill inner_w={expected_inner_w}, got {}",
                mr.size.x
            );
            assert!(
                layout.outer_rect.origin.x >= viewport.origin.x + TOOLTIP_VIEWPORT_MARGIN - 1e-3
                    && layout.outer_rect.origin.y
                        >= viewport.origin.y + TOOLTIP_VIEWPORT_MARGIN - 1e-3
                    && layout.outer_rect.max().x
                        <= viewport.max().x - TOOLTIP_VIEWPORT_MARGIN + 1e-3
                    && layout.outer_rect.max().y
                        <= viewport.max().y - TOOLTIP_VIEWPORT_MARGIN + 1e-3,
                "{label}: outer_rect {:?} escaped viewport safe area",
                layout.outer_rect
            );
        }

        let portrait_layout = TabHoverPreviewCardDesc::new(anchor, viewport, "Portrait")
            .with_media(TabPreviewMedia::warm_snapshot(13, [512, 768], true, false))
            .layout();
        let portrait_mr = portrait_layout.media_rect.expect("portrait media_rect");
        assert!(
            portrait_mr.size.y > 500.0,
            "portrait media should expand naturally beyond old 126dp cap, got {}",
            portrait_mr.size.y
        );
    }

    #[test]
    fn short_viewport_and_tall_split_screen_contain_fit_and_center_horizontally() {
        let anchor = Rect::new(40.0, 12.0, 140.0, 32.0);
        let cases: &[(&str, Rect, [u32; 2])] = &[
            (
                "short_window_landscape",
                Rect::new(0.0, 0.0, 1280.0, 220.0),
                [768, 432],
            ),
            (
                "tall_split_screen_in_720p",
                Rect::new(0.0, 0.0, 1280.0, 560.0),
                [256, 768],
            ),
        ];

        for &(label, viewport, [pw, ph]) in cases {
            let desc = TabHoverPreviewCardDesc::new(anchor, viewport, label)
                .with_subtitle("Constrained viewport check")
                .with_media(TabPreviewMedia::warm_snapshot(21, [pw, ph], true, false));
            let layout = desc.layout();
            let outer = layout.outer_rect;
            assert!(
                (outer.size.x - TAB_PREVIEW_CARD_WIDTH).abs() < 1e-3,
                "{label}: card outer width must remain stable at 360.0, got {}",
                outer.size.x
            );
            assert!(
                outer.origin.y >= viewport.origin.y + TOOLTIP_VIEWPORT_MARGIN - 1e-3
                    && outer.max().y <= viewport.max().y - TOOLTIP_VIEWPORT_MARGIN + 1e-3,
                "{label}: card height must stay clamped within viewport safe margin: {outer:?}"
            );

            let mr = layout
                .media_rect
                .unwrap_or_else(|| panic!("{label}: expected contain-fitted media_rect"));
            let expected_aspect = pw as f32 / ph as f32;
            let actual_aspect = mr.size.x / mr.size.y;
            assert!(
                (actual_aspect - expected_aspect).abs() < 1e-3,
                "{label}: contain fit must preserve aspect ratio: expected={expected_aspect} actual={actual_aspect}"
            );
            assert!(
                mr.size.x < (outer.size.x - TAB_PREVIEW_CARD_PADDING * 2.0),
                "{label}: height-constrained contain fit should shrink width below inner_w"
            );
            let left_margin = mr.origin.x - (outer.origin.x + TAB_PREVIEW_CARD_PADDING);
            let right_margin = (outer.max().x - TAB_PREVIEW_CARD_PADDING) - mr.max().x;
            assert!(
                (left_margin - right_margin).abs() < 1e-2,
                "{label}: contain-fitted media must be horizontally centered (left={left_margin}, right={right_margin})"
            );
            assert!(
                mr.max().y <= outer.max().y - TAB_PREVIEW_CARD_PADDING + 1e-3,
                "{label}: media_rect must not overflow card bottom padding"
            );
        }
    }

    #[test]
    fn tiny_slot_and_zero_dimension_textures_safely_skip_media_rect() {
        let anchor = Rect::new(40.0, 8.0, 120.0, 24.0);
        let ultra_short_vp = Rect::new(0.0, 0.0, 1280.0, 96.0);
        let short_layout = TabHoverPreviewCardDesc::new(anchor, ultra_short_vp, "Ultra Short")
            .with_subtitle("Tiny media slot")
            .with_media(TabPreviewMedia::warm_snapshot(31, [768, 432], true, false))
            .layout();
        assert!(
            short_layout.media_rect.is_none(),
            "avail_mh < 16.0 must safely skip media_rect"
        );

        let narrow_strip_vp = Rect::new(0.0, 0.0, 1280.0, 260.0);
        let strip_layout = TabHoverPreviewCardDesc::new(anchor, narrow_strip_vp, "Extreme Strip")
            .with_media(TabPreviewMedia::warm_snapshot(32, [10, 768], true, false))
            .layout();
        assert!(
            strip_layout.media_rect.is_none(),
            "fitted_w < 16.0 must safely skip media_rect"
        );

        let normal_vp = Rect::new(0.0, 0.0, 1280.0, 720.0);
        for zero_media in [
            TabPreviewMedia::WarmSnapshot {
                slot: 33,
                physical_size: [0, 432],
                linear_source: true,
                stale: false,
            },
            TabPreviewMedia::StaticSdrTexture {
                slot: 34,
                physical_size: [768, 0],
                linear_source: false,
            },
        ] {
            let layout = TabHoverPreviewCardDesc::new(anchor, normal_vp, "Zero Dim")
                .with_media(zero_media)
                .layout();
            assert_eq!(layout.effective_tier, TabPreviewTier::L3MetadataFallback);
            assert!(layout.media_rect.is_none());
        }
    }

    #[test]
    fn emit_tab_hover_preview_card_omits_media_stroke_and_keeps_radius_and_overlay_chrome() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: false,
        };
        let anchor = Rect::new(48.0, 12.0, 150.0, 32.0);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);

        for (node, media) in [
            (
                8801,
                TabPreviewMedia::warm_snapshot(41, [768, 432], true, false),
            ),
            (8802, TabPreviewMedia::static_sdr(42, [512, 768], false)),
        ] {
            let desc = TabHoverPreviewCardDesc::new(anchor, viewport, "No Inner Stroke")
                .with_subtitle("Borderless preview media")
                .with_media(media);
            let (out, _entry, layout) = emit_tab_hover_preview_card(node, 1001, &desc, &mut ctx);
            let mr = layout.media_rect.expect("expected media_rect");
            let ov = out.overlays.first().expect("expected overlay");
            assert!(
                ov.surface_chrome.is_some(),
                "outer SurfaceChrome::overlay must remain intact"
            );

            let img_prim = ov
                .primitives
                .iter()
                .find(|p| p.prim_type() == PrimType::Image)
                .expect("expected PrimType::Image primitive");
            assert!(
                img_prim.corner_radii.iter().all(|&r| r > 0),
                "PrimType::Image must preserve non-zero 4.0dp inner corner radius"
            );
            assert!(
                !ov.primitives.iter().any(|p| {
                    p.prim_type() != PrimType::Image
                        && (p.local_pos[0] - mr.origin.x).abs() < 0.5
                        && (p.local_pos[1] - mr.origin.y).abs() < 0.5
                        && (p.size[0] - mr.size.x).abs() < 0.5
                        && (p.size[1] - mr.size.y).abs() < 0.5
                }),
                "media_rect must not carry an inner 1px stroke primitive"
            );
        }

        let desc_l3 = TabHoverPreviewCardDesc::new(anchor, viewport, "Fallback Tab")
            .with_subtitle("Metadata fallback")
            .with_icon(IconSource::fluent(FluentIcon::Documents));
        let (out_l3, _entry_l3, layout_l3) =
            emit_tab_hover_preview_card(8803, 1001, &desc_l3, &mut ctx);
        assert!(layout_l3.media_rect.is_none());
        assert!((layout_l3.outer_rect.size.x - TAB_PREVIEW_CARD_WIDTH).abs() < 1e-3);
        assert!(
            !out_l3.overlays[0]
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Image)
        );
    }

    #[test]
    fn narrow_tall_viewport_clamps_effective_width_without_bottom_dead_space() {
        let anchor = Rect::new(16.0, 12.0, 120.0, 32.0);
        let narrow_tall_vp = Rect::new(0.0, 0.0, 260.0, 800.0);
        let expected_w = narrow_tall_vp.size.x - TOOLTIP_VIEWPORT_MARGIN * 2.0;

        for (label, [pw, ph]) in [
            ("square_narrow", [600, 600]),
            ("landscape_narrow", [768, 432]),
        ] {
            let desc = TabHoverPreviewCardDesc::new(anchor, narrow_tall_vp, label)
                .with_subtitle("Narrow viewport")
                .with_media(TabPreviewMedia::warm_snapshot(51, [pw, ph], true, false));
            let layout = desc.layout();
            let outer = layout.outer_rect;
            assert!(
                (outer.size.x - expected_w).abs() < 1e-2,
                "{label}: outer width should match safe viewport width {expected_w}, got {}",
                outer.size.x
            );
            let mr = layout
                .media_rect
                .unwrap_or_else(|| panic!("{label}: expected media_rect"));
            let expected_aspect = pw as f32 / ph as f32;
            let actual_aspect = mr.size.x / mr.size.y;
            assert!(
                (actual_aspect - expected_aspect).abs() < 1e-3,
                "{label}: aspect ratio mismatch expected={expected_aspect} actual={actual_aspect}"
            );
            let bottom_slack = (outer.max().y - TAB_PREVIEW_CARD_PADDING) - mr.max().y;
            assert!(
                bottom_slack.abs() < 1e-2,
                "{label}: narrow-tall viewport should not leave excess bottom dead space (slack={bottom_slack})"
            );
        }

        let flat_strip =
            TabHoverPreviewCardDesc::new(anchor, Rect::new(0.0, 0.0, 1280.0, 720.0), "Flat Strip")
                .with_media(TabPreviewMedia::warm_snapshot(52, [768, 10], true, false))
                .layout();
        assert!(
            flat_strip.media_rect.is_none(),
            "fitted_h < 16.0 must safely skip media_rect"
        );
    }
}
