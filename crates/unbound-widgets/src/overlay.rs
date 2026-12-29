
use serde::{Deserialize, Serialize};
use unbound_abi::Edges;
use unbound_gpu::data::PassLayer;
use unbound_input::{DefaultActionPolicy, EscapePolicy, ScopeId};
use unbound_math::{Rect, Vec2};

pub use crate::layer_contract::LayerTier;

pub const POPUP_GAP: f32 = 4.0;

pub const TOOLTIP_VIEWPORT_MARGIN: f32 = 8.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    #[default]
    BottomStart,
    BottomEnd,
    Bottom,
    TopStart,
    TopEnd,
    Top,
    RightStart,
    RightEnd,
    Right,
    LeftStart,
    LeftEnd,
    Left,
}

impl Placement {
    #[must_use]
    pub const fn flip(self) -> Self {
        match self {
            Self::BottomStart => Self::TopStart,
            Self::BottomEnd => Self::TopEnd,
            Self::Bottom => Self::Top,
            Self::TopStart => Self::BottomStart,
            Self::TopEnd => Self::BottomEnd,
            Self::Top => Self::Bottom,
            Self::RightStart => Self::LeftStart,
            Self::RightEnd => Self::LeftEnd,
            Self::Right => Self::Left,
            Self::LeftStart => Self::RightStart,
            Self::LeftEnd => Self::RightEnd,
            Self::Left => Self::Right,
        }
    }

    const fn vertical(self) -> bool {
        matches!(
            self,
            Self::BottomStart
                | Self::BottomEnd
                | Self::Bottom
                | Self::TopStart
                | Self::TopEnd
                | Self::Top
        )
    }

    const fn below(self) -> bool {
        matches!(self, Self::BottomStart | Self::BottomEnd | Self::Bottom)
    }

    const fn right(self) -> bool {
        matches!(self, Self::RightStart | Self::RightEnd | Self::Right)
    }

    const fn aligned_to_end(self) -> bool {
        matches!(self, Self::BottomEnd | Self::TopEnd)
    }

    const fn aligned_y_to_end(self) -> bool {
        matches!(self, Self::RightEnd | Self::LeftEnd)
    }

    const fn centered(self) -> bool {
        matches!(self, Self::Bottom | Self::Top | Self::Right | Self::Left)
    }
}

pub type PopupPlacement = Placement;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PlacedPopup {
    pub rect: Rect,
    pub chosen_placement: Placement,
    pub arrow_tip: Vec2,
}

#[must_use]
pub fn place_adaptive_popup(
    anchor: Rect,
    natural_size: Vec2,
    min_size: Vec2,
    viewport: Rect,
    placement: PopupPlacement,
    margin: f32,
) -> PlacedPopup {
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let non_neg = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let anchor = Rect::new(
        finite(anchor.origin.x),
        finite(anchor.origin.y),
        non_neg(anchor.size.x),
        non_neg(anchor.size.y),
    );
    let viewport = Rect::new(
        finite(viewport.origin.x),
        finite(viewport.origin.y),
        non_neg(viewport.size.x),
        non_neg(viewport.size.y),
    );
    let m = non_neg(margin);
    let vw = viewport.width();
    let vh = viewport.height();
    let inset_x = m.min(vw * 0.5);
    let inset_y = m.min(vh * 0.5);
    let safe = Rect::new(
        viewport.origin.x + inset_x,
        viewport.origin.y + inset_y,
        (vw - inset_x * 2.0).max(0.0),
        (vh - inset_y * 2.0).max(0.0),
    );

    let natural_w = non_neg(natural_size.x);
    let natural_h = non_neg(natural_size.y);
    let min_size = Vec2::new(non_neg(min_size.x), non_neg(min_size.y));

    if !placement.vertical() {
        let min_w = min_size.x.max(0.0).min(natural_w);
        let height = natural_h.min(safe.height());
        let space_right = (safe.max().x - (anchor.max().x + POPUP_GAP)).max(0.0);
        let space_left = ((anchor.origin.x - POPUP_GAP) - safe.origin.x).max(0.0);
        let prefer_right = placement.right();
        let (pref_space, opp_space) = if prefer_right {
            (space_right, space_left)
        } else {
            (space_left, space_right)
        };

        let (chosen, width, raw_x) = if pref_space >= natural_w {
            let w = natural_w;
            let x = if prefer_right {
                anchor.max().x + POPUP_GAP
            } else {
                anchor.origin.x - POPUP_GAP - w
            };
            (placement, w, x)
        } else if opp_space >= natural_w {
            let flipped = placement.flip();
            let w = natural_w;
            let x = if prefer_right {
                anchor.origin.x - POPUP_GAP - w
            } else {
                anchor.max().x + POPUP_GAP
            };
            (flipped, w, x)
        } else {
            let best_right = if (space_right - space_left).abs() <= f32::EPSILON {
                prefer_right
            } else {
                space_right > space_left
            };
            let best_space = if best_right { space_right } else { space_left };
            let chosen_side = if best_right == prefer_right {
                placement
            } else {
                placement.flip()
            };
            if best_space >= min_w {
                let w = best_space.min(natural_w);
                let x = if best_right {
                    anchor.max().x + POPUP_GAP
                } else {
                    anchor.origin.x - POPUP_GAP - w
                };
                (chosen_side, w, x)
            } else {
                let w = safe.width().min(natural_w);
                let x = if best_right {
                    anchor.max().x + POPUP_GAP
                } else {
                    anchor.origin.x - POPUP_GAP - w
                };
                (chosen_side, w, x)
            }
        };

        let cand_y = candidate_origin(anchor, Vec2::new(width, height), chosen, POPUP_GAP).y;
        let max_x = (safe.max().x - width).max(safe.origin.x);
        let max_y = (safe.max().y - height).max(safe.origin.y);
        let x = raw_x.clamp(safe.origin.x, max_x);
        let y = cand_y.clamp(safe.origin.y, max_y);

        let rect = Rect::new(x, y, width, height);
        let arrow_tip = compute_arrow_tip(anchor, rect, chosen);
        return PlacedPopup {
            rect,
            chosen_placement: chosen,
            arrow_tip,
        };
    }

    let min_h = min_size.y.max(0.0).min(natural_h);
    let width = natural_w.min(safe.width());

    let space_below = (safe.max().y - (anchor.max().y + POPUP_GAP)).max(0.0);
    let space_above = ((anchor.origin.y - POPUP_GAP) - safe.origin.y).max(0.0);
    let prefer_below = placement.below();
    let (pref_space, opp_space) = if prefer_below {
        (space_below, space_above)
    } else {
        (space_above, space_below)
    };

    let (chosen, height, raw_y) = if pref_space >= natural_h {
        let h = natural_h;
        let y = if prefer_below {
            anchor.max().y + POPUP_GAP
        } else {
            anchor.origin.y - POPUP_GAP - h
        };
        (placement, h, y)
    } else if opp_space >= natural_h {
        let flipped = placement.flip();
        let h = natural_h;
        let y = if prefer_below {
            anchor.origin.y - POPUP_GAP - h
        } else {
            anchor.max().y + POPUP_GAP
        };
        (flipped, h, y)
    } else {
        let best_below = if (space_below - space_above).abs() <= f32::EPSILON {
            prefer_below
        } else {
            space_below > space_above
        };
        let best_space = if best_below { space_below } else { space_above };
        let chosen_side = if best_below == prefer_below {
            placement
        } else {
            placement.flip()
        };
        if best_space >= min_h {
            let h = best_space.min(natural_h);
            let y = if best_below {
                anchor.max().y + POPUP_GAP
            } else {
                anchor.origin.y - POPUP_GAP - h
            };
            (chosen_side, h, y)
        } else {
            let h = safe.height().min(natural_h);
            let y = if best_below {
                anchor.max().y + POPUP_GAP
            } else {
                anchor.origin.y - POPUP_GAP - h
            };
            (chosen_side, h, y)
        }
    };

    let cand_x = candidate_origin(anchor, Vec2::new(width, height), chosen, POPUP_GAP).x;
    let max_x = (safe.max().x - width).max(safe.origin.x);
    let max_y = (safe.max().y - height).max(safe.origin.y);
    let x = cand_x.clamp(safe.origin.x, max_x);
    let y = raw_y.clamp(safe.origin.y, max_y);

    let rect = Rect::new(x, y, width, height);
    let arrow_tip = compute_arrow_tip(anchor, rect, chosen);
    PlacedPopup {
        rect,
        chosen_placement: chosen,
        arrow_tip,
    }
}

#[must_use]
pub fn place_combo_popup(
    anchor: Rect,
    popup_size: Vec2,
    row_height: f32,
    content_inset: f32,
    selected: Option<usize>,
    viewport: Rect,
    margin: f32,
) -> Rect {
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let non_neg = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let anchor = Rect::new(
        finite(anchor.origin.x),
        finite(anchor.origin.y),
        non_neg(anchor.size.x),
        non_neg(anchor.size.y),
    );
    let viewport = Rect::new(
        finite(viewport.origin.x),
        finite(viewport.origin.y),
        non_neg(viewport.size.x),
        non_neg(viewport.size.y),
    );
    let margin = non_neg(margin);
    let width = non_neg(popup_size.x).min((viewport.width() - margin * 2.0).max(0.0));
    let height = non_neg(popup_size.y).min((viewport.height() - margin * 2.0).max(0.0));
    let selected_offset =
        non_neg(content_inset) + (selected.unwrap_or(0) as f32 + 0.5) * non_neg(row_height);

    let mut y = anchor.center().y - selected_offset;
    if y < viewport.origin.y + margin {
        y = anchor.max().y - height;
    }
    let min_y = viewport.origin.y + margin;
    let max_y = (viewport.max().y - height - margin).max(min_y);
    let min_x = viewport.origin.x + margin;
    let safe_max_x = (viewport.max().x - margin).max(min_x);
    let max_x = (safe_max_x - width).max(min_x);
    let raw_x = if anchor.origin.x + width > safe_max_x {
        anchor.max().x - width
    } else {
        anchor.origin.x
    };
    Rect::new(
        raw_x.clamp(min_x, max_x),
        y.clamp(min_y, max_y),
        width,
        height,
    )
}

#[must_use]
fn candidate_origin(anchor: Rect, size: Vec2, placement: Placement, gap: f32) -> Vec2 {
    let width = size.x;
    let height = size.y;
    if placement.vertical() {
        let x = if placement.centered() {
            anchor.center().x - width * 0.5
        } else if placement.aligned_to_end() {
            anchor.max().x - width
        } else {
            anchor.origin.x
        };
        let y = if placement.below() {
            anchor.max().y + gap
        } else {
            anchor.origin.y - gap - height
        };
        Vec2::new(x, y)
    } else {
        let y = if placement.centered() {
            anchor.center().y - height * 0.5
        } else if placement.aligned_y_to_end() {
            anchor.max().y - height
        } else {
            anchor.origin.y
        };
        let x = if placement.right() {
            anchor.max().x + gap
        } else {
            anchor.origin.x - gap - width
        };
        Vec2::new(x, y)
    }
}

#[must_use]
fn fits_primary_axis(origin: Vec2, size: Vec2, bounds: Rect, placement: Placement) -> bool {
    if placement.vertical() {
        origin.y >= bounds.origin.y && origin.y + size.y <= bounds.max().y
    } else {
        origin.x >= bounds.origin.x && origin.x + size.x <= bounds.max().x
    }
}

#[must_use]
fn available_primary_space(anchor: Rect, bounds: Rect, placement: Placement) -> f32 {
    if placement.vertical() {
        if placement.below() {
            bounds.max().y - anchor.max().y
        } else {
            anchor.origin.y - bounds.origin.y
        }
    } else if placement.right() {
        bounds.max().x - anchor.max().x
    } else {
        anchor.origin.x - bounds.origin.x
    }
}

#[must_use]
fn compute_arrow_tip(anchor: Rect, rect: Rect, chosen: Placement) -> Vec2 {
    let center = anchor.center();
    if chosen.vertical() {
        Vec2::new(
            center.x.clamp(rect.origin.x, rect.max().x),
            if chosen.below() {
                rect.origin.y
            } else {
                rect.max().y
            },
        )
    } else {
        Vec2::new(
            if chosen.right() {
                rect.origin.x
            } else {
                rect.max().x
            },
            center.y.clamp(rect.origin.y, rect.max().y),
        )
    }
}

#[must_use]
pub fn place_tooltip_in_window(
    anchor: Rect,
    tooltip_size: Vec2,
    viewport: Rect,
    preferred: Placement,
    gap: f32,
    viewport_margin: f32,
) -> PlacedPopup {
    let gap = gap.max(0.0);
    let margin = viewport_margin.max(0.0);
    let safe_viewport = if viewport.width() > margin * 2.0 && viewport.height() > margin * 2.0 {
        viewport.inflate(-margin)
    } else {
        viewport
    };

    let width = tooltip_size.x.max(0.0).min(safe_viewport.width().max(0.0));
    let height = tooltip_size.y.max(0.0).min(safe_viewport.height().max(0.0));
    let clamped_size = Vec2::new(width, height);

    let (cross_first, cross_second) = if preferred.vertical() {
        let space_right = available_primary_space(anchor, safe_viewport, Placement::Right);
        let space_left = available_primary_space(anchor, safe_viewport, Placement::Left);
        if space_right >= space_left {
            (Placement::Right, Placement::Left)
        } else {
            (Placement::Left, Placement::Right)
        }
    } else {
        let space_top = available_primary_space(anchor, safe_viewport, Placement::Top);
        let space_bottom = available_primary_space(anchor, safe_viewport, Placement::Bottom);
        if space_top >= space_bottom {
            (Placement::Top, Placement::Bottom)
        } else {
            (Placement::Bottom, Placement::Top)
        }
    };

    let candidates = [preferred, preferred.flip(), cross_first, cross_second];

    let mut chosen = preferred;
    let mut found_clean_fit = false;
    for candidate in candidates {
        let orig = candidate_origin(anchor, clamped_size, candidate, gap);
        if fits_primary_axis(orig, clamped_size, safe_viewport, candidate) {
            chosen = candidate;
            found_clean_fit = true;
            break;
        }
    }

    if !found_clean_fit {
        let mut best_space = f32::NEG_INFINITY;
        for candidate in candidates {
            let space = available_primary_space(anchor, safe_viewport, candidate);
            if space > best_space {
                best_space = space;
                chosen = candidate;
            }
        }
    }

    let mut origin = candidate_origin(anchor, clamped_size, chosen, gap);
    let max_x = (safe_viewport.max().x - width).max(safe_viewport.origin.x);
    let max_y = (safe_viewport.max().y - height).max(safe_viewport.origin.y);
    origin.x = origin.x.clamp(safe_viewport.origin.x, max_x);
    origin.y = origin.y.clamp(safe_viewport.origin.y, max_y);

    let rect = Rect::new(origin.x, origin.y, width, height);
    let arrow_tip = compute_arrow_tip(anchor, rect, chosen);

    PlacedPopup {
        rect,
        chosen_placement: chosen,
        arrow_tip,
    }
}

impl From<PlacedPopup> for Rect {
    fn from(placed: PlacedPopup) -> Self {
        placed.rect
    }
}

pub use unbound_theme::AcrylicPreset;

pub const ACRYLIC_SURFACE_GLAZE_OPACITY: f32 = 0.08;

pub const ACRYLIC_OVERLAY_RADIUS: f32 = 8.0;

pub const ACRYLIC_OVERLAY_SHADOW: f32 = unbound_theme::OverlayElevationTier::Island.shadow_radius();

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BackdropRequest {
    pub node: u64,
    pub rect: Rect,
    pub blur: f32,
    pub corner_radii: [f32; 4],
    pub z: u16,
    pub preset: AcrylicPreset,
    pub tint_color: Option<[f32; 4]>,
    pub luminosity_opacity: Option<f32>,
    pub noise_opacity: Option<f32>,
    pub saturation: Option<f32>,
    pub corner_n: f32,
    pub opacity: f32,
}

impl BackdropRequest {
    #[must_use]
    pub(crate) fn new(node: u64, rect: Rect, blur: f32) -> Option<Self> {
        (blur > 0.0 && !rect.is_empty()).then_some(Self {
            node,
            rect,
            blur,
            corner_radii: [0.0; 4],
            z: 0,
            preset: AcrylicPreset::Transient,
            tint_color: None,
            luminosity_opacity: None,
            noise_opacity: None,
            saturation: None,
            corner_n: unbound_math::corner::CORNER_N_ROUND,
            opacity: 1.0,
        })
    }

    #[must_use]
    pub(crate) fn acrylic(node: u64, rect: Rect, preset: AcrylicPreset) -> Option<Self> {
        let blur = preset.default_blur();
        Self::new(node, rect, blur).map(|req| req.with_preset(preset))
    }

    #[must_use]
    pub const fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radii = [radius; 4];
        self
    }

    #[must_use]
    pub const fn with_corner_radii(mut self, corner_radii: [f32; 4]) -> Self {
        self.corner_radii = corner_radii;
        self
    }

    #[must_use]
    pub fn with_corner_n(mut self, n: f32) -> Self {
        self.corner_n = unbound_math::corner::canonicalize_corner_n(n);
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub const fn with_preset(mut self, preset: AcrylicPreset) -> Self {
        self.preset = preset;
        self
    }

    #[must_use]
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = if opacity.is_finite() {
            opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self
    }

    #[must_use]
    pub const fn with_material(
        mut self,
        tint_color: [f32; 4],
        luminosity_opacity: f32,
        noise_opacity: f32,
        saturation: f32,
    ) -> Self {
        self.tint_color = Some(tint_color);
        self.luminosity_opacity = Some(luminosity_opacity);
        self.noise_opacity = Some(noise_opacity);
        self.saturation = Some(saturation);
        self
    }
}

pub const ANCHORED_FLYOUT_DEFAULT_BLUR: f32 = 16.0;

pub const ANCHORED_FLYOUT_DEFAULT_SURFACE_OPACITY: f32 = 0.94;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AnchoredFlyoutStyle {
    pub padding: OverlayPaddingPreset,
    pub elevation: unbound_theme::OverlayElevationTier,
    pub surface_override: Option<unbound_theme::SurfaceOverride>,
}

impl Default for AnchoredFlyoutStyle {
    fn default() -> Self {
        Self {
            padding: OverlayPaddingPreset::Compact,
            elevation: unbound_theme::OverlayElevationTier::Flyout,
            surface_override: None,
        }
    }
}

impl AnchoredFlyoutStyle {
    #[must_use]
    pub const fn with_padding_preset(mut self, padding: OverlayPaddingPreset) -> Self {
        self.padding = padding;
        self
    }

    #[must_use]
    pub const fn with_elevation(mut self, elevation: unbound_theme::OverlayElevationTier) -> Self {
        self.elevation = elevation;
        self
    }

    #[must_use]
    pub const fn with_surface_override(
        mut self,
        surface_override: unbound_theme::SurfaceOverride,
    ) -> Self {
        self.surface_override = Some(surface_override);
        self
    }

    #[must_use]
    pub const fn corner_radius(&self) -> f32 {
        ACRYLIC_OVERLAY_RADIUS
    }

    #[must_use]
    pub const fn shadow_radius(&self) -> f32 {
        self.elevation.shadow_radius()
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AnchoredFlyoutFrame {
    pub placed: PlacedPopup,
    pub inner_rect: Rect,
    pub style: AnchoredFlyoutStyle,
}

impl AnchoredFlyoutFrame {
    #[must_use]
    pub fn place(
        anchor: Rect,
        desired_size: Vec2,
        viewport: Rect,
        placement: Placement,
        style: AnchoredFlyoutStyle,
    ) -> Self {
        let placed =
            place_adaptive_popup(anchor, desired_size, desired_size, viewport, placement, 0.0);
        Self::from_placed(placed, style)
    }

    #[must_use]
    pub fn place_adaptive(
        anchor: Rect,
        natural_size: Vec2,
        min_size: Vec2,
        viewport: Rect,
        placement: PopupPlacement,
        margin: f32,
        style: AnchoredFlyoutStyle,
    ) -> Self {
        let placed =
            place_adaptive_popup(anchor, natural_size, min_size, viewport, placement, margin);
        Self::from_placed(placed, style)
    }

    #[must_use]
    pub fn from_rect(popup_rect: Rect, style: AnchoredFlyoutStyle) -> Self {
        let placed = PlacedPopup {
            rect: popup_rect,
            chosen_placement: Placement::BottomStart,
            arrow_tip: popup_rect.origin,
        };
        Self::from_placed(placed, style)
    }

    #[must_use]
    fn from_placed(placed: PlacedPopup, style: AnchoredFlyoutStyle) -> Self {
        let edges = style.padding.to_edges();
        let w = placed.rect.width().max(0.0);
        let h = placed.rect.height().max(0.0);
        let left = edges.left.max(0.0);
        let right = edges.right.max(0.0);
        let top = edges.top.max(0.0);
        let bottom = edges.bottom.max(0.0);
        let total_x = left + right;
        let (pad_l, pad_r) = if total_x > w && total_x > 0.0 {
            let scale = w / total_x;
            (left * scale, right * scale)
        } else {
            (left, right)
        };
        let total_y = top + bottom;
        let (pad_t, pad_b) = if total_y > h && total_y > 0.0 {
            let scale = h / total_y;
            (top * scale, bottom * scale)
        } else {
            (top, bottom)
        };
        let inner_rect = Rect::new(
            placed.rect.origin.x + pad_l,
            placed.rect.origin.y + pad_t,
            (w - pad_l - pad_r).max(0.0),
            (h - pad_t - pad_b).max(0.0),
        );
        Self {
            placed,
            inner_rect,
            style,
        }
    }

    #[must_use]
    pub const fn popup_rect(&self) -> Rect {
        self.placed.rect
    }

    #[must_use]
    pub fn build_popover_surface(&self, overlay_key: u64) -> crate::OverlaySurface {
        let popup_rect = self.placed.rect;
        let chrome = crate::surface_chrome::SurfaceChrome::overlay(popup_rect, 0)
            .with_node(overlay_key)
            .with_radius(self.style.corner_radius())
            .with_elevation(self.style.elevation)
            .with_override_opt(self.style.surface_override);
        crate::OverlaySurface::popover(overlay_key, popup_rect)
            .with_surface_chrome(chrome)
            .with_motion(OverlayMotionKind::PopupSlide)
            .with_placement(self.placed.chosen_placement)
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FixedRowVirtualWindow {
    pub viewport: Rect,
    pub row_height: f32,
    pub item_count: usize,
    pub total_content_height: f32,
    pub max_scroll: f32,
    pub scroll_y: f32,
    pub first_visible: usize,
    pub end_visible: usize,
}

impl FixedRowVirtualWindow {
    #[must_use]
    pub fn new(viewport: Rect, row_height: f32, item_count: usize, scroll_y: f32) -> Self {
        let row_height = row_height.max(1.0);
        let total_content_height = (item_count.max(1) as f32) * row_height;
        let max_scroll = (total_content_height - viewport.height()).max(0.0);
        let scroll_y = if scroll_y.is_finite() {
            scroll_y.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        let first_visible = (scroll_y / row_height).floor().max(0.0) as usize;
        let visible_slots =
            ((viewport.height() / row_height).ceil().max(0.0) as usize).saturating_add(1);
        let end_visible = first_visible.saturating_add(visible_slots).min(item_count);
        Self {
            viewport,
            row_height,
            item_count,
            total_content_height,
            max_scroll,
            scroll_y,
            first_visible,
            end_visible,
        }
    }

    #[must_use]
    pub const fn visible_range(&self) -> core::ops::Range<usize> {
        self.first_visible..self.end_visible
    }

    #[must_use]
    pub fn row_rect(&self, index: usize) -> Rect {
        self.row_rect_with_height(index, self.row_height)
    }

    #[must_use]
    pub fn row_rect_with_height(&self, index: usize, visual_height: f32) -> Rect {
        let y = self.viewport.origin.y + index as f32 * self.row_height - self.scroll_y;
        Rect::new(
            self.viewport.origin.x,
            y,
            self.viewport.width(),
            visual_height.max(0.0),
        )
    }

    #[must_use]
    pub fn is_row_visible(&self, row_rect: Rect) -> bool {
        row_rect.max().y > self.viewport.origin.y && row_rect.origin.y < self.viewport.max().y
    }

    pub fn register_ephemeral_scroll(&self, scroll_node: u64, out: &mut crate::WidgetOutput) {
        out.scroll_areas
            .push(crate::scroll::ScrollableArea::vertical(
                scroll_node,
                self.viewport,
                self.total_content_height,
                crate::scroll::ScrollPersistence::Ephemeral,
            ));
    }

    pub fn register_popup_ephemeral_scroll(
        &self,
        scroll_node: u64,
        popup_rect: Rect,
        out: &mut crate::WidgetOutput,
    ) {
        self.register_popup_ephemeral_scroll_with_z(
            scroll_node,
            popup_rect,
            unbound_abi::LayerTier::TRANSIENT_POPUP_BASE,
            out,
        );
    }

    pub fn register_popup_ephemeral_scroll_with_z(
        &self,
        scroll_node: u64,
        popup_rect: Rect,
        overlay_z: u16,
        out: &mut crate::WidgetOutput,
    ) {
        out.scroll_areas.push(
            crate::scroll::ScrollableArea::vertical(
                scroll_node,
                self.viewport,
                self.total_content_height,
                crate::scroll::ScrollPersistence::Ephemeral,
            )
            .with_scrollbar_host_rect(popup_rect)
            .with_layer(unbound_input::HitLayer::TransientPopup)
            .with_z(overlay_z.saturating_add(100)),
        );
    }

    pub fn push_viewport_clip(&self, overlay: &mut crate::OverlaySurface) -> u32 {
        let clip_idx = u32::try_from(overlay.clips.len()).unwrap_or(unbound_gpu::CLIP_NONE - 1);
        overlay.clips.push(unbound_gpu::GpuClipNode::from_aabb([
            self.viewport.origin.x,
            self.viewport.origin.y,
            self.viewport.max().x,
            self.viewport.max().y,
        ]));
        clip_idx
    }

    pub fn apply_viewport_clip(
        &self,
        overlay: &mut crate::OverlaySurface,
        prim_start: usize,
        clip_idx: u32,
    ) {
        if let Some(slice) = overlay.primitives.get_mut(prim_start..) {
            for prim in slice {
                if prim.clip_idx == unbound_gpu::CLIP_NONE {
                    prim.clip_idx = clip_idx;
                }
            }
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OverlayKind {
    FloatingChrome,
    WindowOverlay,
    Popover,
    Menu,
    HoverPreview,
    Tooltip,
    Toast,
    Modal,
}

impl OverlayKind {
    #[must_use]
    pub const fn layer(self) -> PassLayer {
        match self {
            Self::FloatingChrome
            | Self::WindowOverlay
            | Self::Popover
            | Self::Menu
            | Self::HoverPreview
            | Self::Tooltip
            | Self::Toast => PassLayer::Overlay,
            Self::Modal => PassLayer::Modal,
        }
    }

    #[must_use]
    pub const fn light_dismiss(self) -> bool {
        !matches!(
            self,
            Self::Modal
                | Self::FloatingChrome
                | Self::WindowOverlay
                | Self::HoverPreview
                | Self::Toast
        )
    }

    #[must_use]
    pub const fn escape_closes(self) -> bool {
        !matches!(
            self,
            Self::Tooltip
                | Self::HoverPreview
                | Self::FloatingChrome
                | Self::WindowOverlay
                | Self::Toast
        )
    }

    #[must_use]
    pub const fn is_non_blocking(self) -> bool {
        matches!(
            self,
            Self::FloatingChrome
                | Self::WindowOverlay
                | Self::HoverPreview
                | Self::Tooltip
                | Self::Toast
        )
    }

    #[must_use]
    pub const fn blocks_tooltips(self) -> bool {
        !self.is_non_blocking()
    }

    #[must_use]
    pub const fn blocks_sibling_wheel(self) -> bool {
        !self.is_non_blocking()
    }

    #[inline]
    #[must_use]
    pub const fn default_layer_tier(self) -> LayerTier {
        match self {
            Self::Modal => LayerTier::ModalStack,
            Self::Popover | Self::Menu => LayerTier::TransientPopup,
            Self::FloatingChrome | Self::WindowOverlay | Self::HoverPreview => {
                LayerTier::GlobalIsland
            }
            Self::Toast => LayerTier::GlobalNotice,
            Self::Tooltip => LayerTier::TopMost,
        }
    }

    #[inline]
    #[must_use]
    pub const fn default_layer_kind(self) -> OverlayLayerKind {
        match self {
            Self::Modal => OverlayLayerKind::Modal,
            Self::Popover => OverlayLayerKind::Popup,
            Self::Menu => OverlayLayerKind::ContextMenu,
            Self::FloatingChrome
            | Self::HoverPreview
            | Self::Tooltip
            | Self::WindowOverlay
            | Self::Toast => OverlayLayerKind::Persistent,
        }
    }

    #[inline]
    #[must_use]
    pub const fn has_focus_scope(self) -> bool {
        matches!(
            self,
            Self::Modal | Self::Menu | Self::Popover | Self::WindowOverlay
        )
    }

    #[inline]
    #[must_use]
    pub const fn occludes_lower_dismiss_targets(self) -> bool {
        !self.is_non_blocking()
    }

    #[inline]
    #[must_use]
    pub const fn blocks_outside_light_dismiss_cascade(self, point_inside: bool) -> bool {
        match self {
            Self::Modal => true,
            Self::Popover | Self::Menu | Self::Toast => point_inside,
            Self::FloatingChrome
            | Self::WindowOverlay
            | Self::HoverPreview
            | Self::Tooltip => false,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OverlayPaddingPreset {
    None,
    Compact,
    #[default]
    Comfortable,
}

impl OverlayPaddingPreset {
    #[must_use]
    pub const fn to_edges(self) -> Edges {
        match self {
            Self::None => Edges::ZERO,
            Self::Compact => Edges::all(4.0),
            Self::Comfortable => Edges::ltrb(16.0, 12.0, 14.0, 12.0),
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OverlayMotionKind {
    None,
    Fade,
    #[default]
    PopupSlide,
    ModalScale,
    DrawerSlide,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResolvedOverlayMotion {
    pub effective_kind: OverlayMotionKind,
    pub allow_spatial_motion: bool,
    pub enter_duration_ms: u16,
    pub exit_duration_ms: u16,
}

impl OverlayMotionKind {
    #[must_use]
    pub const fn default_for_kind(kind: OverlayKind) -> Self {
        match kind {
            OverlayKind::Popover | OverlayKind::Menu => Self::PopupSlide,
            OverlayKind::Modal => Self::ModalScale,
            OverlayKind::FloatingChrome
            | OverlayKind::WindowOverlay
            | OverlayKind::HoverPreview
            | OverlayKind::Tooltip
            | OverlayKind::Toast => Self::Fade,
        }
    }

    #[must_use]
    pub const fn is_spatial(self) -> bool {
        matches!(
            self,
            Self::PopupSlide | Self::ModalScale | Self::DrawerSlide
        )
    }

    #[must_use]
    pub const fn resolve(self, reduced_motion: bool) -> ResolvedOverlayMotion {
        if reduced_motion {
            return ResolvedOverlayMotion {
                effective_kind: Self::None,
                allow_spatial_motion: false,
                enter_duration_ms: 0,
                exit_duration_ms: 0,
            };
        }
        match self {
            Self::None => ResolvedOverlayMotion {
                effective_kind: Self::None,
                allow_spatial_motion: false,
                enter_duration_ms: 0,
                exit_duration_ms: 0,
            },
            Self::Fade => ResolvedOverlayMotion {
                effective_kind: Self::Fade,
                allow_spatial_motion: false,
                enter_duration_ms: 120,
                exit_duration_ms: 100,
            },
            Self::PopupSlide => ResolvedOverlayMotion {
                effective_kind: Self::PopupSlide,
                allow_spatial_motion: true,
                enter_duration_ms: 150,
                exit_duration_ms: 100,
            },
            Self::ModalScale => ResolvedOverlayMotion {
                effective_kind: Self::ModalScale,
                allow_spatial_motion: true,
                enter_duration_ms: 180,
                exit_duration_ms: 120,
            },
            Self::DrawerSlide => ResolvedOverlayMotion {
                effective_kind: Self::DrawerSlide,
                allow_spatial_motion: true,
                enter_duration_ms: 200,
                exit_duration_ms: 150,
            },
        }
    }
}

#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct OverlayGroupId(pub u64);

impl OverlayGroupId {
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }
}

#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct MountedKey(u64);

impl MountedKey {
    #[inline]
    #[must_use]
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    #[inline]
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OverlayAnchor {
    SelfKey,
    Mounted(MountedKey),
}

impl OverlayAnchor {
    #[inline]
    #[must_use]
    pub const fn key(self) -> Option<u64> {
        match self {
            Self::SelfKey => None,
            Self::Mounted(mounted) => Some(mounted.raw()),
        }
    }

    #[inline]
    #[must_use]
    pub const fn mounted_key(self) -> Option<MountedKey> {
        match self {
            Self::SelfKey => None,
            Self::Mounted(mounted) => Some(mounted),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverlayEntry {
    pub node: u64,
    pub geometry_anchor: Option<u64>,
    pub lifecycle_anchor: Option<u64>,
    pub exclusive_group: Option<OverlayGroupId>,
    pub kind: OverlayKind,
    pub bounds: Rect,
    pub focus_scope: Option<ScopeId>,
    pub pass_through_outside_pointer: bool,
    pub anchor_clipped: bool,
    pub prefer_native_popup: bool,
    pub parent_overlay: Option<u64>,
    pub default_action: DefaultActionPolicy,
    pub escape_policy: EscapePolicy,
    pub blur_on_dismiss: bool,
}

impl OverlayEntry {
    #[must_use]
    pub fn popover(node: u64, anchor: OverlayAnchor, bounds: Rect) -> Self {
        let anchor_key = anchor.key();
        Self {
            node,
            geometry_anchor: anchor_key,
            lifecycle_anchor: anchor_key,
            exclusive_group: None,
            kind: OverlayKind::Popover,
            bounds,
            focus_scope: Some(ScopeId::from_raw(node)),
            pass_through_outside_pointer: false,
            anchor_clipped: false,
            prefer_native_popup: false,
            parent_overlay: None,
            default_action: DefaultActionPolicy::None,
            escape_policy: EscapePolicy::Dismiss,
            blur_on_dismiss: true,
        }
    }

    #[must_use]
    pub fn menu(node: u64, anchor: u64, bounds: Rect) -> Self {
        Self {
            node,
            geometry_anchor: Some(anchor),
            lifecycle_anchor: Some(anchor),
            exclusive_group: None,
            kind: OverlayKind::Menu,
            bounds,
            focus_scope: Some(ScopeId::from_raw(node)),
            pass_through_outside_pointer: false,
            anchor_clipped: false,
            prefer_native_popup: false,
            parent_overlay: None,
            default_action: DefaultActionPolicy::None,
            escape_policy: EscapePolicy::Dismiss,
            blur_on_dismiss: true,
        }
    }

    #[must_use]
    pub fn hover_preview(node: u64, anchor: u64, bounds: Rect) -> Self {
        Self {
            node,
            geometry_anchor: Some(anchor),
            lifecycle_anchor: Some(anchor),
            exclusive_group: None,
            kind: OverlayKind::HoverPreview,
            bounds,
            focus_scope: None,
            pass_through_outside_pointer: true,
            anchor_clipped: false,
            prefer_native_popup: false,
            parent_overlay: None,
            default_action: DefaultActionPolicy::None,
            escape_policy: EscapePolicy::Dismiss,
            blur_on_dismiss: true,
        }
    }

    #[must_use]
    pub fn tooltip(node: u64, anchor: u64, bounds: Rect) -> Self {
        Self {
            node,
            geometry_anchor: Some(anchor),
            lifecycle_anchor: Some(anchor),
            exclusive_group: None,
            kind: OverlayKind::Tooltip,
            bounds,
            focus_scope: None,
            pass_through_outside_pointer: true,
            anchor_clipped: false,
            prefer_native_popup: false,
            parent_overlay: None,
            default_action: DefaultActionPolicy::None,
            escape_policy: EscapePolicy::Dismiss,
            blur_on_dismiss: true,
        }
    }

    #[must_use]
    pub fn toast(node: u64, bounds: Rect) -> Self {
        Self {
            node,
            geometry_anchor: None,
            lifecycle_anchor: None,
            exclusive_group: None,
            kind: OverlayKind::Toast,
            bounds,
            focus_scope: None,
            pass_through_outside_pointer: true,
            anchor_clipped: false,
            prefer_native_popup: false,
            parent_overlay: None,
            default_action: DefaultActionPolicy::None,
            escape_policy: EscapePolicy::Dismiss,
            blur_on_dismiss: true,
        }
    }

    #[must_use]
    pub fn floating_chrome(node: u64, bounds: Rect) -> Self {
        Self {
            node,
            geometry_anchor: None,
            lifecycle_anchor: None,
            exclusive_group: None,
            kind: OverlayKind::FloatingChrome,
            bounds,
            focus_scope: None,
            pass_through_outside_pointer: true,
            anchor_clipped: false,
            prefer_native_popup: false,
            parent_overlay: None,
            default_action: DefaultActionPolicy::None,
            escape_policy: EscapePolicy::Dismiss,
            blur_on_dismiss: true,
        }
    }

    #[must_use]
    pub fn window_overlay(node: u64, bounds: Rect) -> Self {
        Self {
            node,
            geometry_anchor: None,
            lifecycle_anchor: None,
            exclusive_group: None,
            kind: OverlayKind::WindowOverlay,
            bounds,
            focus_scope: None,
            pass_through_outside_pointer: true,
            anchor_clipped: false,
            prefer_native_popup: false,
            parent_overlay: None,
            default_action: DefaultActionPolicy::None,
            escape_policy: EscapePolicy::Dismiss,
            blur_on_dismiss: true,
        }
    }

    #[must_use]
    pub fn modal(node: u64, bounds: Rect, focus_scope: ScopeId) -> Self {
        Self {
            node,
            geometry_anchor: None,
            lifecycle_anchor: None,
            exclusive_group: None,
            kind: OverlayKind::Modal,
            bounds,
            focus_scope: Some(focus_scope),
            pass_through_outside_pointer: false,
            anchor_clipped: false,
            prefer_native_popup: false,
            parent_overlay: None,
            default_action: DefaultActionPolicy::None,
            escape_policy: EscapePolicy::Dismiss,
            blur_on_dismiss: true,
        }
    }

    #[must_use]
    pub const fn with_geometry_anchor(mut self, anchor: Option<u64>) -> Self {
        self.geometry_anchor = anchor;
        self
    }

    #[must_use]
    pub const fn with_lifecycle_anchor(mut self, anchor: Option<u64>) -> Self {
        self.lifecycle_anchor = anchor;
        self
    }

    #[must_use]
    pub const fn with_exclusive_group(mut self, group: OverlayGroupId) -> Self {
        self.exclusive_group = Some(group);
        self
    }

    #[must_use]
    pub const fn with_focus_scope(mut self, focus_scope: ScopeId) -> Self {
        self.focus_scope = Some(focus_scope);
        self
    }

    #[must_use]
    pub const fn with_pass_through_outside_pointer(mut self, pass_through: bool) -> Self {
        self.pass_through_outside_pointer = pass_through;
        self
    }

    #[must_use]
    pub fn with_anchor_clipped(mut self, clipped: bool) -> Self {
        self.anchor_clipped = clipped;
        self
    }

    #[must_use]
    pub const fn with_prefer_native_popup(mut self, prefer: bool) -> Self {
        self.prefer_native_popup = prefer;
        self
    }

    #[must_use]
    pub const fn with_parent_overlay(mut self, parent: u64) -> Self {
        self.parent_overlay = Some(parent);
        self
    }

    #[must_use]
    pub const fn with_default_action(mut self, policy: DefaultActionPolicy) -> Self {
        self.default_action = policy;
        self
    }

    #[must_use]
    pub const fn with_escape_policy(mut self, policy: EscapePolicy) -> Self {
        self.escape_policy = policy;
        self
    }

    #[must_use]
    pub const fn with_blur_on_dismiss(mut self, blur: bool) -> Self {
        self.blur_on_dismiss = blur;
        self
    }

    #[inline]
    #[must_use]
    pub const fn layer_tier(&self) -> LayerTier {
        self.kind.default_layer_tier()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutsideCascadeCloseResult {
    pub closed_nodes: Vec<u64>,
    pub closed_non_tooltip: bool,
    pub consumes_outside_pointer: bool,
}

impl OutsideCascadeCloseResult {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.closed_nodes.is_empty()
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct OverlayStackMeta {
    layer_kind: OverlayLayerKind,
    escape_dismissible: bool,
    priority: i32,
    escape_only: bool,
}

impl OverlayStackMeta {
    #[must_use]
    const fn from_entry(entry: &OverlayEntry) -> Self {
        let layer_kind = entry.kind.default_layer_kind();
        let escape_dismissible = layer_kind.consumes_escape()
            && !matches!(entry.escape_policy, EscapePolicy::StrongModal);
        Self {
            layer_kind,
            escape_dismissible,
            priority: 0,
            escape_only: false,
        }
    }

    #[must_use]
    const fn consumes_escape(self, escape_policy: EscapePolicy) -> bool {
        self.layer_kind.consumes_escape()
            && self.escape_dismissible
            && matches!(escape_policy, EscapePolicy::Dismiss)
    }

    #[must_use]
    const fn is_strong_modal_barrier(self, escape_policy: EscapePolicy) -> bool {
        matches!(escape_policy, EscapePolicy::StrongModal)
            || (matches!(self.layer_kind, OverlayLayerKind::Modal) && !self.escape_dismissible)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverlayEscapeOutcome {
    PassThrough,
    Dismiss {
        id: u64,
        kind: OverlayLayerKind,
        priority: i32,
    },
    SwallowedByStrongModal(u64),
}

#[derive(Clone, Debug, Default)]
pub struct OverlayStack {
    entries: Vec<OverlayEntry>,
    entry_orders: Vec<u64>,
    entry_meta: Vec<OverlayStackMeta>,
    next_order: u64,
}

impl OverlayStack {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn is_escape_only(&self, index: usize) -> bool {
        self.entry_meta
            .get(index)
            .is_some_and(|meta| meta.escape_only)
    }

    fn meta_for(&self, index: usize) -> OverlayStackMeta {
        self.entry_meta
            .get(index)
            .copied()
            .unwrap_or_else(|| OverlayStackMeta::from_entry(&self.entries[index]))
    }

    pub fn push(&mut self, entry: OverlayEntry) -> u64 {
        let mut meta = OverlayStackMeta::from_entry(&entry);
        if let Some(index) = self.entries.iter().position(|e| e.node == entry.node) {
            if let Some(existing_meta) = self.entry_meta.get(index) {
                meta.priority = existing_meta.priority;
            }
            self.entries[index] = entry;
            if let Some(slot) = self.entry_meta.get_mut(index) {
                *slot = meta;
            } else {
                self.entry_meta.push(meta);
            }
            return self.key_of_index(index);
        }
        self.next_order = self.next_order.wrapping_add(1);
        let order = self.next_order;
        self.entries.push(entry);
        self.entry_orders.push(order);
        self.entry_meta.push(meta);
        self.key_of_index(self.entries.len() - 1)
    }

    pub fn register_layer(
        &mut self,
        id: u64,
        layer_kind: OverlayLayerKind,
        priority: i32,
        escape_dismissible: bool,
        escape_policy: EscapePolicy,
    ) -> u64 {
        let effective_dismissible =
            escape_dismissible && !matches!(escape_policy, EscapePolicy::StrongModal);
        if let Some(index) = self.entries.iter().position(|e| e.node == id) {
            self.entries[index].escape_policy = escape_policy;
            if let Some(meta) = self.entry_meta.get_mut(index) {
                meta.layer_kind = layer_kind;
                meta.priority = priority;
                meta.escape_dismissible = effective_dismissible;
            }
            return self.entry_orders.get(index).copied().unwrap_or(0);
        }
        let kind = match layer_kind {
            OverlayLayerKind::Modal => OverlayKind::Modal,
            OverlayLayerKind::Popup => OverlayKind::Popover,
            OverlayLayerKind::ContextMenu => OverlayKind::Menu,
            OverlayLayerKind::Transient | OverlayLayerKind::Persistent => {
                OverlayKind::WindowOverlay
            }
        };
        let entry = OverlayEntry {
            node: id,
            geometry_anchor: None,
            lifecycle_anchor: None,
            exclusive_group: None,
            kind,
            bounds: Rect::ZERO,
            focus_scope: None,
            pass_through_outside_pointer: true,
            anchor_clipped: false,
            prefer_native_popup: false,
            parent_overlay: None,
            default_action: DefaultActionPolicy::None,
            escape_policy,
            blur_on_dismiss: true,
        };
        self.next_order = self.next_order.wrapping_add(1);
        let order = self.next_order;
        self.entries.push(entry);
        self.entry_orders.push(order);
        self.entry_meta.push(OverlayStackMeta {
            layer_kind,
            escape_dismissible: effective_dismissible,
            priority,
            escape_only: true,
        });
        order
    }

    pub fn set_layer_meta(
        &mut self,
        id: u64,
        layer_kind: OverlayLayerKind,
        priority: i32,
        escape_dismissible: bool,
        escape_policy: EscapePolicy,
    ) {
        if let Some(index) = self.entries.iter().position(|e| e.node == id) {
            self.entries[index].escape_policy = escape_policy;
            let effective_dismissible =
                escape_dismissible && !matches!(escape_policy, EscapePolicy::StrongModal);
            if let Some(meta) = self.entry_meta.get_mut(index) {
                meta.layer_kind = layer_kind;
                meta.priority = priority;
                meta.escape_dismissible = effective_dismissible;
            }
        }
    }

    #[must_use]
    pub fn layer_kind(&self, id: u64) -> Option<OverlayLayerKind> {
        let index = self.entries.iter().position(|e| e.node == id)?;
        Some(self.meta_for(index).layer_kind)
    }

    #[must_use]
    pub fn layer_priority(&self, id: u64) -> Option<i32> {
        let index = self.entries.iter().position(|e| e.node == id)?;
        Some(self.meta_for(index).priority)
    }

    #[must_use]
    pub fn order_of(&self, id: u64) -> Option<u64> {
        let index = self.entries.iter().position(|e| e.node == id)?;
        self.entry_orders.get(index).copied()
    }

    #[must_use]
    pub fn has_transient_escape(&self) -> bool {
        self.entries
            .iter()
            .enumerate()
            .any(|(idx, entry)| self.meta_for(idx).consumes_escape(entry.escape_policy))
    }

    #[must_use]
    pub fn peek_escape_outcome(&self, filter: OverlayEscapeFilter) -> OverlayEscapeOutcome {
        let mut indices: Vec<usize> = (0..self.entries.len()).collect();
        indices.sort_by(|&a, &b| {
            let ma = self.meta_for(a);
            let mb = self.meta_for(b);
            let oa = self.entry_orders.get(a).copied().unwrap_or(0);
            let ob = self.entry_orders.get(b).copied().unwrap_or(0);
            (mb.priority, ob).cmp(&(ma.priority, oa))
        });
        for idx in indices {
            let entry = &self.entries[idx];
            let meta = self.meta_for(idx);
            if meta.is_strong_modal_barrier(entry.escape_policy) {
                return OverlayEscapeOutcome::SwallowedByStrongModal(entry.node);
            }
            if filter.matches_meta(
                meta.layer_kind,
                meta.escape_dismissible,
                entry.escape_policy,
            ) {
                return OverlayEscapeOutcome::Dismiss {
                    id: entry.node,
                    kind: meta.layer_kind,
                    priority: meta.priority,
                };
            }
        }
        OverlayEscapeOutcome::PassThrough
    }

    pub fn dismiss_top_on_escape_outcome(
        &mut self,
        filter: OverlayEscapeFilter,
    ) -> OverlayEscapeOutcome {
        match self.peek_escape_outcome(filter) {
            OverlayEscapeOutcome::Dismiss { id, kind, priority } => {
                if self.close(id) {
                    OverlayEscapeOutcome::Dismiss { id, kind, priority }
                } else {
                    OverlayEscapeOutcome::PassThrough
                }
            }
            other => other,
        }
    }

    pub fn dismiss_top_on_escape(&mut self, filter: OverlayEscapeFilter) -> Option<u64> {
        match self.dismiss_top_on_escape_outcome(filter) {
            OverlayEscapeOutcome::Dismiss { id, .. } => Some(id),
            OverlayEscapeOutcome::SwallowedByStrongModal(_) | OverlayEscapeOutcome::PassThrough => {
                None
            }
        }
    }

    #[must_use]
    pub fn top(&self) -> Option<&OverlayEntry> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(idx, entry)| !entry.anchor_clipped && !self.is_escape_only(*idx))
            .max_by_key(|(idx, _)| self.key_of_index(*idx))
            .map(|(_, entry)| entry)
    }

    #[must_use]
    pub fn top_non_tooltip(&self) -> Option<&OverlayEntry> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(idx, entry)| {
                !entry.anchor_clipped
                    && !self.is_escape_only(*idx)
                    && entry.kind != OverlayKind::Tooltip
            })
            .max_by_key(|(idx, _)| self.key_of_index(*idx))
            .map(|(_, entry)| entry)
    }

    #[must_use]
    pub fn top_light_dismiss(&self) -> Option<&OverlayEntry> {
        let mut visible: Vec<(usize, u64)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(idx, entry)| !entry.anchor_clipped && !self.is_escape_only(*idx))
            .map(|(idx, _)| (idx, self.key_of_index(idx)))
            .collect();
        visible.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
        for (idx, _) in visible {
            let entry = &self.entries[idx];
            if entry.kind == OverlayKind::Modal {
                return None;
            }
            if entry.kind != OverlayKind::Tooltip && entry.kind.light_dismiss() {
                return Some(entry);
            }
        }
        None
    }

    pub fn visible_entries(&self) -> impl Iterator<Item = &OverlayEntry> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(idx, entry)| !entry.anchor_clipped && !self.is_escape_only(*idx))
            .map(|(_, entry)| entry)
    }

    pub fn set_anchor_clipped(&mut self, node: u64, clipped: bool) -> bool {
        for entry in &mut self.entries {
            if entry.node == node {
                entry.anchor_clipped = clipped;
                return true;
            }
        }
        false
    }

    pub fn set_bounds(&mut self, node: u64, bounds: Rect) -> bool {
        for entry in &mut self.entries {
            if entry.node == node {
                entry.bounds = bounds;
                return true;
            }
        }
        false
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn entries(&self) -> &[OverlayEntry] {
        &self.entries
    }

    #[must_use]
    pub fn contains(&self, node: u64) -> bool {
        self.entries.iter().any(|entry| entry.node == node)
    }

    pub fn close(&mut self, node: u64) -> bool {
        let before = self.entries.len();
        let mut idx = 0usize;
        while idx < self.entries.len() {
            if self.entries[idx].node == node {
                self.entries.remove(idx);
                if idx < self.entry_orders.len() {
                    self.entry_orders.remove(idx);
                }
                if idx < self.entry_meta.len() {
                    self.entry_meta.remove(idx);
                }
            } else {
                idx += 1;
            }
        }
        before != self.entries.len()
    }

    pub fn close_top(&mut self) -> Option<u64> {
        let node = self.top()?.node;
        self.close(node);
        Some(node)
    }

    pub fn close_on_escape(&mut self) -> Option<u64> {
        let node = self
            .entries
            .iter()
            .enumerate()
            .filter(|(idx, entry)| {
                !entry.anchor_clipped
                    && (entry.kind.escape_closes()
                        || self.meta_for(*idx).consumes_escape(entry.escape_policy))
            })
            .max_by_key(|(idx, _)| self.key_of_index(*idx))?
            .1
            .node;
        self.close(node);
        Some(node)
    }

    pub fn close_outside(&mut self, point: Vec2) -> Option<u64> {
        let mut visible: Vec<(usize, u64)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(idx, entry)| !entry.anchor_clipped && !self.is_escape_only(*idx))
            .map(|(idx, _)| (idx, self.key_of_index(idx)))
            .collect();
        visible.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));

        let mut target_node = None;
        for (idx, _) in visible {
            let entry = &self.entries[idx];
            let point_inside = entry.bounds.contains_point(point);
            if entry.kind.blocks_outside_light_dismiss_cascade(point_inside) {
                return None;
            }
            if !entry.kind.light_dismiss() {
                continue;
            }
            if entry.kind == OverlayKind::Tooltip && point_inside {
                return None;
            }
            target_node = Some(entry.node);
            break;
        }
        let node = target_node?;
        self.close(node);
        Some(node)
    }

    #[must_use]
    pub fn peek_outside_cascade(&self, point: Vec2) -> OutsideCascadeCloseResult {
        let mut visible: Vec<(usize, u64)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(idx, entry)| !entry.anchor_clipped && !self.is_escape_only(*idx))
            .map(|(idx, _)| (idx, self.key_of_index(idx)))
            .collect();
        visible.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));

        let mut result = OutsideCascadeCloseResult::default();
        let mut hit_barrier = false;
        for (idx, _) in visible {
            let entry = &self.entries[idx];
            if entry.kind == OverlayKind::Tooltip {
                result.closed_nodes.push(entry.node);
                continue;
            }
            if hit_barrier {
                continue;
            }
            let point_inside = entry.bounds.contains_point(point);
            if entry.kind.blocks_outside_light_dismiss_cascade(point_inside) {
                hit_barrier = true;
                continue;
            }
            if !entry.kind.light_dismiss() {
                continue;
            }
            result.closed_nodes.push(entry.node);
            result.closed_non_tooltip = true;
            if !entry.pass_through_outside_pointer {
                result.consumes_outside_pointer = true;
            }
        }
        result
    }

    pub fn close_outside_cascade_result(&mut self, point: Vec2) -> OutsideCascadeCloseResult {
        let result = self.peek_outside_cascade(point);
        for &node in &result.closed_nodes {
            let _ = self.close(node);
        }
        result
    }

    pub fn close_outside_cascade(&mut self, point: Vec2) -> Vec<u64> {
        self.close_outside_cascade_result(point).closed_nodes
    }

    pub fn prune_anchors(&mut self, mut valid: impl FnMut(u64) -> bool) -> usize {
        let before = self.entries.len();
        let mut idx = 0usize;
        while idx < self.entries.len() {
            let keep = match self.entries[idx].lifecycle_anchor {
                Some(anchor) => valid(anchor),
                None => true,
            };
            if keep {
                idx += 1;
            } else {
                self.entries.remove(idx);
                if idx < self.entry_orders.len() {
                    self.entry_orders.remove(idx);
                }
                if idx < self.entry_meta.len() {
                    self.entry_meta.remove(idx);
                }
            }
        }
        before - self.entries.len()
    }

    #[must_use]
    pub fn focus_scope(&self) -> Option<ScopeId> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(idx, entry)| entry.kind == OverlayKind::Modal && !self.is_escape_only(*idx))
            .max_by_key(|(idx, _)| self.key_of_index(*idx))
            .map(|(_, entry)| {
                entry
                    .focus_scope
                    .unwrap_or_else(|| ScopeId::from_raw(entry.node))
            })
    }

    #[must_use]
    pub fn top_pass_through_outside_pointer(&self) -> bool {
        self.top_non_tooltip()
            .or_else(|| self.top())
            .is_some_and(|entry| entry.pass_through_outside_pointer)
    }

    #[must_use]
    pub fn sort_key(&self, _index: usize, order: u32) -> u64 {
        (order as u64) << 8
    }

    #[must_use]
    const fn pass_layer_rank(layer: PassLayer) -> u64 {
        match layer {
            PassLayer::Canvas => 0,
            PassLayer::Ui => 1,
            PassLayer::Overlay => 2,
            PassLayer::Modal => 3,
            PassLayer::Debug => 255,
        }
    }

    #[must_use]
    fn effective_order_and_depth(&self, index: usize) -> (u64, u64, u8) {
        const MAX_PARENT_CHAIN: usize = 16;
        let own_order = self
            .entry_orders
            .get(index)
            .copied()
            .unwrap_or(index as u64 + 1);
        let Some(entry) = self.entries.get(index) else {
            return (0, own_order, 0);
        };
        let mut effective_layer = Self::pass_layer_rank(entry.kind.layer());
        let mut chain = [0usize; MAX_PARENT_CHAIN];
        let mut chain_len = 0usize;
        let mut cur_parent = entry.parent_overlay;
        while let Some(parent_node) = cur_parent {
            if chain_len >= MAX_PARENT_CHAIN {
                break;
            }
            let Some(parent_idx) = self.entries.iter().position(|e| e.node == parent_node) else {
                break;
            };
            if parent_idx == index || chain[..chain_len].contains(&parent_idx) {
                break;
            }
            chain[chain_len] = parent_idx;
            chain_len += 1;
            cur_parent = self.entries[parent_idx].parent_overlay;
        }
        let mut effective = 0u64;
        for &anc_idx in chain[..chain_len].iter().rev() {
            let anc_layer = Self::pass_layer_rank(self.entries[anc_idx].kind.layer());
            effective_layer = effective_layer.max(anc_layer);
            let anc_order = self
                .entry_orders
                .get(anc_idx)
                .copied()
                .unwrap_or(anc_idx as u64 + 1);
            effective = anc_order.max(effective.saturating_add(1));
        }
        let final_order = if chain_len == 0 {
            own_order
        } else {
            own_order.max(effective.saturating_add(1))
        };
        let depth = u8::try_from(chain_len).unwrap_or(u8::MAX);
        (effective_layer, final_order, depth)
    }

    #[must_use]
    fn key_of_index(&self, index: usize) -> u64 {
        if self.entries.get(index).is_none() {
            return 0;
        }
        let (effective_layer, effective_order, depth) = self.effective_order_and_depth(index);
        (effective_layer << 56)
            | ((effective_order & 0x0000_FFFF_FFFF_FFFF) << 8)
            | u64::from(depth)
    }

    #[must_use]
    pub fn key_of(&self, entry: &OverlayEntry) -> u64 {
        let index = self
            .entries
            .iter()
            .position(|candidate| core::ptr::eq(candidate, entry))
            .or_else(|| {
                self.entries
                    .iter()
                    .position(|candidate| candidate.node == entry.node)
            })
            .unwrap_or(0);
        self.key_of_index(index)
    }
}

pub const DEFAULT_NESTED_HOVER_GRACE_MS: u64 = 120;

pub const NESTED_HOVER_BRIDGE_TOLERANCE: f32 = 6.0;

#[must_use]
pub fn nested_hover_bridge_rect(trigger_rect: Rect, popover_rect: Rect) -> Rect {
    if trigger_rect.is_empty() || popover_rect.is_empty() {
        return Rect::ZERO;
    }
    let tol = NESTED_HOVER_BRIDGE_TOLERANCE;
    if popover_rect.max().y <= trigger_rect.origin.y {
        let min_x = trigger_rect.origin.x.min(popover_rect.origin.x) - tol;
        let max_x = trigger_rect.max().x.max(popover_rect.max().x) + tol;
        let min_y = popover_rect.max().y - tol;
        let max_y = trigger_rect.origin.y + tol;
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(0.0),
            (max_y - min_y).max(0.0),
        )
    } else if trigger_rect.max().y <= popover_rect.origin.y {
        let min_x = trigger_rect.origin.x.min(popover_rect.origin.x) - tol;
        let max_x = trigger_rect.max().x.max(popover_rect.max().x) + tol;
        let min_y = trigger_rect.max().y - tol;
        let max_y = popover_rect.origin.y + tol;
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(0.0),
            (max_y - min_y).max(0.0),
        )
    } else if popover_rect.max().x <= trigger_rect.origin.x {
        let min_x = popover_rect.max().x - tol;
        let max_x = trigger_rect.origin.x + tol;
        let min_y = trigger_rect.origin.y.min(popover_rect.origin.y) - tol;
        let max_y = trigger_rect.max().y.max(popover_rect.max().y) + tol;
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(0.0),
            (max_y - min_y).max(0.0),
        )
    } else if trigger_rect.max().x <= popover_rect.origin.x {
        let min_x = trigger_rect.max().x - tol;
        let max_x = popover_rect.origin.x + tol;
        let min_y = trigger_rect.origin.y.min(popover_rect.origin.y) - tol;
        let max_y = trigger_rect.max().y.max(popover_rect.max().y) + tol;
        Rect::new(
            min_x,
            min_y,
            (max_x - min_x).max(0.0),
            (max_y - min_y).max(0.0),
        )
    } else {
        Rect::ZERO
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct NestedHoverPopoverState {
    pub open: bool,
    pub trigger_rect: Rect,
    pub popover_rect: Rect,
    pub hover_on_trigger: bool,
    pub hover_on_popover: bool,
    pub close_deadline_ms: Option<u64>,
    pub grace_ms: u64,
}

impl Default for NestedHoverPopoverState {
    fn default() -> Self {
        Self::new()
    }
}

impl NestedHoverPopoverState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            open: false,
            trigger_rect: Rect::ZERO,
            popover_rect: Rect::ZERO,
            hover_on_trigger: false,
            hover_on_popover: false,
            close_deadline_ms: None,
            grace_ms: DEFAULT_NESTED_HOVER_GRACE_MS,
        }
    }

    pub fn set_geometry(&mut self, trigger_rect: Rect, popover_rect: Rect) {
        self.trigger_rect = trigger_rect;
        self.popover_rect = popover_rect;
    }

    #[must_use]
    pub fn contains_point(&self, pos: Vec2) -> bool {
        let in_trigger = !self.trigger_rect.is_empty() && self.trigger_rect.contains_point(pos);
        if !self.open {
            return in_trigger;
        }
        let in_popover = !self.popover_rect.is_empty() && self.popover_rect.contains_point(pos);
        if in_trigger || in_popover {
            return true;
        }
        let bridge = nested_hover_bridge_rect(self.trigger_rect, self.popover_rect);
        !bridge.is_empty() && bridge.contains_point(pos)
    }

    pub fn update_pointer(&mut self, pos: Vec2, now_ms: u64) -> bool {
        let was_open = self.open;
        let in_trigger = !self.trigger_rect.is_empty() && self.trigger_rect.contains_point(pos);
        self.hover_on_trigger = in_trigger;
        if in_trigger {
            self.open = true;
            self.close_deadline_ms = None;
            self.hover_on_popover =
                !self.popover_rect.is_empty() && self.popover_rect.contains_point(pos);
            return self.open != was_open;
        }
        if self.open && self.contains_point(pos) {
            self.hover_on_popover =
                !self.popover_rect.is_empty() && self.popover_rect.contains_point(pos);
            self.close_deadline_ms = None;
            return false;
        }
        self.hover_on_popover = false;
        if self.open {
            if self.grace_ms == 0 {
                self.open = false;
                self.close_deadline_ms = None;
            } else {
                match self.close_deadline_ms {
                    None => {
                        self.close_deadline_ms = Some(now_ms.saturating_add(self.grace_ms));
                    }
                    Some(deadline) if now_ms >= deadline => {
                        self.open = false;
                        self.close_deadline_ms = None;
                    }
                    Some(_) => {}
                }
            }
        }
        self.open != was_open
    }

    pub fn tick(&mut self, now_ms: u64) -> bool {
        if !self.open {
            return false;
        }
        let Some(deadline) = self.close_deadline_ms else {
            return false;
        };
        if now_ms >= deadline {
            self.open = false;
            self.hover_on_trigger = false;
            self.hover_on_popover = false;
            self.close_deadline_ms = None;
            return true;
        }
        false
    }

    pub fn close(&mut self) {
        self.open = false;
        self.hover_on_trigger = false;
        self.hover_on_popover = false;
        self.close_deadline_ms = None;
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverlayLayerKind {
    Modal,
    Popup,
    ContextMenu,
    Transient,
    Persistent,
}

impl OverlayLayerKind {
    #[must_use]
    pub const fn consumes_escape(self) -> bool {
        match self {
            Self::Modal | Self::Popup | Self::ContextMenu | Self::Transient => true,
            Self::Persistent => false,
        }
    }
}

impl From<OverlayKind> for OverlayLayerKind {
    fn from(kind: OverlayKind) -> Self {
        kind.default_layer_kind()
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum OverlayEscapeFilter {
    #[default]
    TransientOnly,
    ModalOnly,
    All,
}

impl OverlayEscapeFilter {
    #[must_use]
    pub const fn allows_kind(self, kind: OverlayLayerKind) -> bool {
        match self {
            Self::TransientOnly => kind.consumes_escape(),
            Self::ModalOnly => matches!(kind, OverlayLayerKind::Modal),
            Self::All => true,
        }
    }

    #[must_use]
    pub const fn matches_meta(
        self,
        kind: OverlayLayerKind,
        escape_dismissible: bool,
        escape_policy: EscapePolicy,
    ) -> bool {
        match self {
            Self::TransientOnly => {
                kind.consumes_escape()
                    && escape_dismissible
                    && matches!(escape_policy, EscapePolicy::Dismiss)
            }
            Self::ModalOnly => matches!(kind, OverlayLayerKind::Modal) && escape_dismissible,
            Self::All => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Rect {
        Rect::new(0.0, 0.0, 1280.0, 720.0)
    }

    fn assert_contained(popup: Rect, viewport: Rect) {
        assert!(
            viewport.contains_rect(&popup),
            "popup {popup:?} escaped viewport {viewport:?}"
        );
    }

    #[test]
    fn a_combo_popup_centers_the_selected_row_on_the_anchor() {
        let anchor = Rect::new(300.0, 200.0, 160.0, 32.0);
        let popup = place_combo_popup(
            anchor,
            Vec2::new(160.0, 3.0 * 37.0),
            37.0,
            0.0,
            Some(1),
            viewport(),
            8.0,
        );
        let selected_center = popup.origin.y + 1.5 * 37.0;
        assert!(
            (selected_center - anchor.center().y).abs() < 0.01,
            "selected row center {selected_center} != anchor center {}",
            anchor.center().y
        );
        assert_contained(popup, viewport());
    }

    #[test]
    fn a_combo_popup_flips_up_when_the_selected_row_would_leave_the_viewport() {
        let anchor = Rect::new(300.0, 20.0, 160.0, 32.0);
        let popup = place_combo_popup(
            anchor,
            Vec2::new(160.0, 4.0 * 37.0),
            37.0,
            0.0,
            Some(3),
            viewport(),
            8.0,
        );
        assert!(popup.origin.y >= 8.0 - 0.01);
        assert_contained(popup, viewport());
    }

    #[test]
    fn a_combo_popup_clamps_horizontally() {
        let anchor = Rect::new(1250.0, 200.0, 160.0, 32.0);
        let popup = place_combo_popup(
            anchor,
            Vec2::new(160.0, 74.0),
            37.0,
            0.0,
            Some(0),
            viewport(),
            8.0,
        );
        assert!(popup.max().x <= viewport().max().x - 8.0 + 0.01);
        assert_contained(popup, viewport());
    }

    #[test]
    fn a_popup_prefers_the_requested_side() {
        let anchor = Rect::new(100.0, 100.0, 120.0, 36.0);
        let size = Vec2::new(200.0, 160.0);
        let popup: Rect =
            place_adaptive_popup(anchor, size, size, viewport(), Placement::BottomStart, 0.0)
                .into();
        assert_eq!(popup.origin.x, 100.0);
        assert_eq!(popup.origin.y, 140.0);
    }

    #[test]
    fn a_popup_flips_up_when_the_bottom_edge_has_no_room() {
        let anchor = Rect::new(100.0, 650.0, 120.0, 36.0);
        let size = Vec2::new(200.0, 160.0);
        let popup: Rect =
            place_adaptive_popup(anchor, size, size, viewport(), Placement::BottomStart, 0.0)
                .into();
        assert!(popup.max().y <= anchor.origin.y, "{popup:?}");
        assert_contained(popup, viewport());
    }

    #[test]
    fn a_popup_flips_left_when_the_right_edge_has_no_room() {
        let anchor = Rect::new(1200.0, 100.0, 60.0, 30.0);
        let size = Vec2::new(200.0, 100.0);
        let popup: Rect =
            place_adaptive_popup(anchor, size, size, viewport(), Placement::RightStart, 0.0).into();
        assert!(popup.max().x <= anchor.origin.x);
        assert_contained(popup, viewport());
    }

    #[test]
    fn every_corner_and_edge_stays_contained() {
        let size = Vec2::new(240.0, 180.0);
        let anchors = [
            Rect::new(0.0, 0.0, 80.0, 30.0),
            Rect::new(1200.0, 0.0, 80.0, 30.0),
            Rect::new(0.0, 690.0, 80.0, 30.0),
            Rect::new(1200.0, 690.0, 80.0, 30.0),
            Rect::new(600.0, 0.0, 80.0, 30.0),
            Rect::new(600.0, 690.0, 80.0, 30.0),
            Rect::new(0.0, 350.0, 80.0, 30.0),
            Rect::new(1200.0, 350.0, 80.0, 30.0),
            Rect::new(-20.0, -10.0, 80.0, 30.0),
            Rect::new(1240.0, 710.0, 80.0, 30.0),
        ];
        let placements = [
            Placement::BottomStart,
            Placement::BottomEnd,
            Placement::Bottom,
            Placement::TopStart,
            Placement::TopEnd,
            Placement::Top,
            Placement::RightStart,
            Placement::RightEnd,
            Placement::Right,
            Placement::LeftStart,
            Placement::LeftEnd,
            Placement::Left,
        ];
        for anchor in anchors {
            for placement in placements {
                let popup: Rect =
                    place_adaptive_popup(anchor, size, size, viewport(), placement, 0.0).into();
                assert_contained(popup, viewport());
                let tip = place_tooltip_in_window(anchor, size, viewport(), placement, 6.0, 8.0);
                assert_contained(tip.rect, viewport());
            }
        }
    }

    #[test]
    fn tooltip_in_window_falls_back_to_cross_axis_when_both_vertical_sides_lack_room() {
        let vp = Rect::new(0.0, 0.0, 800.0, 200.0);
        let anchor = Rect::new(40.0, 20.0, 80.0, 160.0);
        let placed =
            place_tooltip_in_window(anchor, Vec2::new(160.0, 80.0), vp, Placement::Top, 6.0, 8.0);
        assert_eq!(placed.chosen_placement, Placement::Right);
        assert_contained(placed.rect, vp.inflate(-8.0));
    }

    #[test]
    fn the_centred_placements_centre_on_the_anchor() {
        let anchor = Rect::new(400.0, 300.0, 100.0, 40.0);
        let size = Vec2::new(200.0, 100.0);
        let below: PlacedPopup =
            place_adaptive_popup(anchor, size, size, viewport(), Placement::Bottom, 0.0);
        assert_eq!(below.rect.center().x, anchor.center().x);
        assert_eq!(below.rect.origin.y, anchor.max().y + POPUP_GAP);

        let right: PlacedPopup =
            place_adaptive_popup(anchor, size, size, viewport(), Placement::Right, 0.0);
        assert_eq!(right.rect.center().y, anchor.center().y);
        assert_eq!(right.rect.origin.x, anchor.max().x + POPUP_GAP);
    }

    #[test]
    fn a_flipped_popup_reports_the_chosen_side_and_an_arrow_tip_on_its_edge() {
        let anchor = Rect::new(100.0, 650.0, 120.0, 36.0);
        let size = Vec2::new(200.0, 160.0);
        let placed: PlacedPopup =
            place_adaptive_popup(anchor, size, size, viewport(), Placement::Bottom, 0.0);
        assert_eq!(placed.chosen_placement, Placement::Top);
        assert_eq!(placed.arrow_tip.y, placed.rect.max().y);
        assert_eq!(placed.arrow_tip.x, anchor.center().x);
    }

    #[test]
    fn an_oversized_popup_is_shrunk_to_the_viewport() {
        let anchor = Rect::new(0.0, 0.0, 10.0, 10.0);
        let size = Vec2::new(4000.0, 4000.0);
        let popup: Rect =
            place_adaptive_popup(anchor, size, size, viewport(), Placement::BottomStart, 0.0)
                .into();
        assert_eq!(popup, viewport());
    }

    #[test]
    fn the_stack_orders_later_overlays_on_top() {
        let mut stack = OverlayStack::new();
        stack.push(OverlayEntry::popover(
            1,
            OverlayAnchor::Mounted(MountedKey::from_raw(10)),
            Rect::new(0.0, 0.0, 10.0, 10.0),
        ));
        stack.push(OverlayEntry::menu(2, 10, Rect::new(0.0, 0.0, 10.0, 10.0)));
        assert_eq!(stack.top().map(|entry| entry.node), Some(2));
    }

    #[test]
    fn escape_closes_only_the_top_layer() {
        let mut stack = OverlayStack::new();
        stack.push(OverlayEntry::popover(
            1,
            OverlayAnchor::Mounted(MountedKey::from_raw(10)),
            Rect::new(0.0, 0.0, 10.0, 10.0),
        ));
        stack.push(OverlayEntry::menu(2, 10, Rect::new(0.0, 0.0, 10.0, 10.0)));
        assert_eq!(stack.close_on_escape(), Some(2));
        assert!(stack.contains(1));
        assert_eq!(stack.close_on_escape(), Some(1));
        assert!(stack.is_empty());
    }

    #[test]
    fn a_click_outside_dismisses_a_popover_but_not_a_modal() {
        let mut stack = OverlayStack::new();
        stack.push(OverlayEntry::popover(
            1,
            OverlayAnchor::Mounted(MountedKey::from_raw(10)),
            Rect::new(0.0, 0.0, 100.0, 100.0),
        ));
        assert_eq!(stack.close_outside(Vec2::new(500.0, 500.0)), Some(1));
        assert!(stack.is_empty());

        stack.push(OverlayEntry::modal(
            2,
            Rect::new(10.0, 10.0, 100.0, 100.0),
            ScopeId::from_raw(2),
        ));
        assert_eq!(stack.close_outside(Vec2::new(500.0, 500.0)), None);
        assert!(stack.contains(2));
    }

    #[test]
    fn a_click_inside_the_popup_does_not_dismiss_it() {
        let mut stack = OverlayStack::new();
        stack.push(OverlayEntry::popover(
            1,
            OverlayAnchor::Mounted(MountedKey::from_raw(10)),
            Rect::new(0.0, 0.0, 100.0, 100.0),
        ));
        assert_eq!(stack.close_outside(Vec2::new(50.0, 50.0)), None);
        assert!(stack.contains(1));
    }

    #[test]
    fn a_vanished_anchor_takes_its_popup_with_it() {
        let mut stack = OverlayStack::new();
        stack.push(OverlayEntry::popover(
            1,
            OverlayAnchor::Mounted(MountedKey::from_raw(10)),
            Rect::new(0.0, 0.0, 10.0, 10.0),
        ));
        stack.push(OverlayEntry::modal(
            2,
            Rect::new(0.0, 0.0, 10.0, 10.0),
            ScopeId::from_raw(2),
        ));
        assert_eq!(stack.prune_anchors(|anchor| anchor != 10), 1);
        assert!(!stack.contains(1));
        assert!(stack.contains(2), "a modal has no anchor and survives");
    }

    #[test]
    fn a_modal_exposes_its_focus_scope_and_wins_over_a_dialog_popover() {
        let mut stack = OverlayStack::new();
        stack.push(OverlayEntry::modal(
            1,
            Rect::new(0.0, 0.0, 10.0, 10.0),
            ScopeId::from_raw(700),
        ));
        stack.push(OverlayEntry::popover(2, OverlayAnchor::Mounted(MountedKey::from_raw(7)), Rect::new(0.0, 0.0, 10.0, 10.0)));
        assert_eq!(stack.focus_scope(), Some(ScopeId::from_raw(700)));
        assert!(!stack.top_pass_through_outside_pointer());
    }

    #[test]
    fn push_deduplicates_existing_node_in_place() {
        let mut stack = OverlayStack::new();
        let b1 = Rect::new(10.0, 20.0, 200.0, 120.0);
        let b2 = Rect::new(30.0, 40.0, 240.0, 160.0);
        let _ = stack.push(OverlayEntry::modal(42, b1, ScopeId::from_raw(42)));
        for _ in 0..60 {
            let _ = stack.push(OverlayEntry::modal(42, b2, ScopeId::from_raw(42)));
        }
        assert_eq!(stack.len(), 1);
        assert_eq!(stack.entries()[0].node, 42);
        assert_eq!(stack.entries()[0].bounds, b2);
    }

    #[test]
    fn overlay_stack_dismisses_transient_layers_in_deterministic_lifo_order_skipping_persistent() {
        let mut stack = OverlayStack::new();
        stack.register_layer(
            10,
            OverlayLayerKind::Persistent,
            0,
            false,
            EscapePolicy::Dismiss,
        );
        stack.register_layer(20, OverlayLayerKind::Modal, 0, true, EscapePolicy::Dismiss);
        stack.register_layer(30, OverlayLayerKind::Popup, 0, true, EscapePolicy::Dismiss);
        stack.register_layer(
            40,
            OverlayLayerKind::Persistent,
            0,
            false,
            EscapePolicy::Dismiss,
        );
        stack.register_layer(
            50,
            OverlayLayerKind::ContextMenu,
            0,
            true,
            EscapePolicy::Dismiss,
        );
        stack.register_layer(
            60,
            OverlayLayerKind::Transient,
            0,
            true,
            EscapePolicy::Dismiss,
        );

        assert_eq!(
            stack.dismiss_top_on_escape(OverlayEscapeFilter::TransientOnly),
            Some(60)
        );
        assert_eq!(
            stack.dismiss_top_on_escape(OverlayEscapeFilter::TransientOnly),
            Some(50)
        );
        assert_eq!(
            stack.dismiss_top_on_escape(OverlayEscapeFilter::TransientOnly),
            Some(30)
        );
        assert_eq!(
            stack.dismiss_top_on_escape(OverlayEscapeFilter::TransientOnly),
            Some(20)
        );

        assert_eq!(
            stack.dismiss_top_on_escape(OverlayEscapeFilter::TransientOnly),
            None
        );
        assert!(stack.contains(10));
        assert!(stack.contains(40));
        assert!(!stack.has_transient_escape());

        assert_eq!(
            stack.dismiss_top_on_escape(OverlayEscapeFilter::All),
            Some(40)
        );
        assert_eq!(
            stack.dismiss_top_on_escape(OverlayEscapeFilter::All),
            Some(10)
        );
        assert!(stack.is_empty());
    }

    #[test]
    fn overlay_stack_respects_priority_and_modal_only_filter() {
        let mut stack = OverlayStack::new();
        stack.register_layer(1, OverlayLayerKind::Modal, 1, true, EscapePolicy::Dismiss);
        stack.register_layer(2, OverlayLayerKind::Popup, 5, true, EscapePolicy::Dismiss);
        stack.register_layer(3, OverlayLayerKind::Modal, 2, true, EscapePolicy::Dismiss);

        assert_eq!(
            stack.peek_escape_outcome(OverlayEscapeFilter::ModalOnly),
            OverlayEscapeOutcome::Dismiss {
                id: 3,
                kind: OverlayLayerKind::Modal,
                priority: 2,
            }
        );
        assert_eq!(
            stack.dismiss_top_on_escape(OverlayEscapeFilter::ModalOnly),
            Some(3)
        );
        assert_eq!(
            stack.dismiss_top_on_escape(OverlayEscapeFilter::TransientOnly),
            Some(2)
        );
        assert_eq!(
            stack.dismiss_top_on_escape(OverlayEscapeFilter::TransientOnly),
            Some(1)
        );
    }

    #[test]
    fn overlay_stack_escape_passes_through_tooltip_to_close_underlying_popover() {
        let mut stack = OverlayStack::new();
        stack.push(OverlayEntry::popover(
            1,
            OverlayAnchor::Mounted(MountedKey::from_raw(10)),
            Rect::new(0.0, 0.0, 120.0, 80.0),
        ));
        stack.push(OverlayEntry::tooltip(
            2,
            10,
            Rect::new(10.0, 10.0, 80.0, 24.0),
        ));
        assert_eq!(stack.close_on_escape(), Some(1));
        assert!(!stack.contains(1));
        assert!(stack.contains(2));
        assert_eq!(stack.close_on_escape(), None);
    }

    #[test]
    fn anchored_flyout_frame_flips_at_viewport_edge_and_emits_acrylic_popover_surface() {
        let vp = viewport();
        let anchor = Rect::new(40.0, 680.0, 32.0, 28.0);
        let style = AnchoredFlyoutStyle::default();
        assert_eq!(style.padding, OverlayPaddingPreset::Compact);
        assert_eq!(style.elevation, unbound_theme::OverlayElevationTier::Flyout);
        assert_eq!(style.corner_radius(), ACRYLIC_OVERLAY_RADIUS);
        assert_eq!(style.shadow_radius(), 24.0);
        let frame = AnchoredFlyoutFrame::place(
            anchor,
            Vec2::new(336.0, 240.0),
            vp,
            Placement::BottomStart,
            style,
        );

        assert_eq!(frame.placed.chosen_placement, Placement::TopStart);
        assert_contained(frame.popup_rect(), vp);
        assert!((frame.inner_rect.origin.x - (frame.popup_rect().origin.x + 4.0)).abs() < 0.01);
        assert!((frame.inner_rect.width() - (frame.popup_rect().width() - 8.0)).abs() < 0.01);

        let surface = frame.build_popover_surface(0xCAFE);
        assert_eq!(surface.key, 0xCAFE);
        assert_eq!(surface.kind, OverlayKind::Popover);
        assert_eq!(surface.bounds, frame.popup_rect());
        let chrome = surface
            .surface_chrome
            .expect("anchored flyout must attach Overlay SurfaceChrome");
        assert_eq!(chrome.elevation_shadow, 24.0);

        let mut collector = crate::SceneCollector::new(0);
        let mut wrap = crate::WidgetOutput::default();
        wrap.overlays.push(surface);
        collector.push(1, wrap);
        assert_eq!(collector.backdrops.len(), 1);
        assert_eq!(
            collector.backdrops[0].corner_radii,
            [ACRYLIC_OVERLAY_RADIUS; 4]
        );
        assert_eq!(collector.primitives.len(), 1);
        assert_eq!(
            collector.primitives[0].prim_type(),
            unbound_gpu::data::PrimType::RoundedRect
        );
        assert!(collector.primitives[0].shadow_blur > 0);
        assert!(collector.primitives[0].border_width > 0);
    }

    #[test]
    fn fixed_row_virtual_window_computes_bounds_clamps_scroll_and_clips_ephemeral_list() {
        let list_vp = Rect::new(16.0, 100.0, 320.0, 160.0);

        let empty_win = FixedRowVirtualWindow::new(list_vp, 32.0, 0, 50.0);
        assert_eq!(empty_win.visible_range(), 0..0);
        assert!((empty_win.total_content_height - 32.0).abs() < 0.01);
        assert!(empty_win.scroll_y.abs() < 0.01);

        let mid_win = FixedRowVirtualWindow::new(list_vp, 32.0, 100, 64.0);
        assert!((mid_win.max_scroll - 3040.0).abs() < 0.01);
        assert_eq!(mid_win.first_visible, 2);
        assert_eq!(mid_win.end_visible, 8);
        assert!(mid_win.is_row_visible(mid_win.row_rect(2)));
        assert!(!mid_win.is_row_visible(mid_win.row_rect(7)));

        let neg_win = FixedRowVirtualWindow::new(list_vp, 32.0, 100, -120.0);
        assert!(neg_win.scroll_y.abs() < 0.01);
        assert_eq!(neg_win.first_visible, 0);

        let over_win = FixedRowVirtualWindow::new(list_vp, 32.0, 100, 99_999.0);
        assert!((over_win.scroll_y - 3040.0).abs() < 0.01);
        assert_eq!(over_win.visible_range(), 95..100);

        let mut out = crate::WidgetOutput::default();
        mid_win.register_ephemeral_scroll(0x5555, &mut out);
        assert_eq!(out.scroll_areas.len(), 1);
        assert_eq!(
            out.scroll_areas[0].persistence,
            crate::scroll::ScrollPersistence::Ephemeral
        );

        let mut overlay = crate::OverlaySurface::popover(0x5556, list_vp);
        let unclipped = unbound_gpu::GpuPrimitiveInstance {
            clip_idx: unbound_gpu::CLIP_NONE,
            ..Default::default()
        };
        overlay.primitives.push(unclipped);
        let clip_idx = mid_win.push_viewport_clip(&mut overlay);
        let prim_start = overlay.primitives.len();
        overlay.primitives.push(unclipped);
        mid_win.apply_viewport_clip(&mut overlay, prim_start, clip_idx);

        assert_eq!(overlay.primitives[0].clip_idx, unbound_gpu::CLIP_NONE);
        assert_eq!(overlay.primitives[1].clip_idx, clip_idx);
        assert_eq!(
            overlay.clips[clip_idx as usize].aabb_clip,
            [16.0, 100.0, 336.0, 260.0]
        );
    }

    #[test]
    fn adaptive_popup_expands_full_height_on_preferred_side_when_space_allows() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);
        let anchor = Rect::new(100.0, 80.0, 220.0, 32.0);
        let natural = Vec2::new(220.0, 480.0);
        let placed = place_adaptive_popup(
            anchor,
            natural,
            Vec2::new(220.0, 120.0),
            viewport,
            Placement::BottomStart,
            8.0,
        );
        assert_eq!(placed.chosen_placement, Placement::BottomStart);
        assert!((placed.rect.height() - 480.0).abs() < 1e-3);
        assert!((placed.rect.origin.y - (anchor.max().y + POPUP_GAP)).abs() < 1e-3);
        assert!(placed.rect.max().y <= viewport.max().y - 8.0 + 1e-3);
    }

    #[test]
    fn adaptive_popup_flips_to_opposite_side_for_full_height_when_preferred_lacks_space() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);
        let anchor = Rect::new(100.0, 680.0, 220.0, 32.0);
        let natural = Vec2::new(220.0, 420.0);
        let placed = place_adaptive_popup(
            anchor,
            natural,
            Vec2::new(220.0, 120.0),
            viewport,
            Placement::BottomStart,
            8.0,
        );
        assert_eq!(placed.chosen_placement, Placement::TopStart);
        assert!((placed.rect.height() - 420.0).abs() < 1e-3);
        assert!((placed.rect.max().y - (anchor.origin.y - POPUP_GAP)).abs() < 1e-3);
        assert!(placed.rect.origin.y >= 8.0 - 1e-3);
    }

    #[test]
    fn adaptive_popup_picks_larger_side_and_clamps_height_when_both_sides_overflow() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 600.0);
        let anchor = Rect::new(100.0, 200.0, 220.0, 32.0);
        let natural = Vec2::new(220.0, 900.0);
        let placed = place_adaptive_popup(
            anchor,
            natural,
            Vec2::new(220.0, 120.0),
            viewport,
            Placement::BottomStart,
            8.0,
        );
        assert_eq!(placed.chosen_placement, Placement::BottomStart);
        assert!((placed.rect.height() - 356.0).abs() < 1e-3);
        assert!((placed.rect.origin.y - (anchor.max().y + POPUP_GAP)).abs() < 1e-3);
        assert!((placed.rect.max().y - (viewport.max().y - 8.0)).abs() < 1e-3);
    }

    #[test]
    fn adaptive_popup_uses_safe_viewport_height_when_both_sides_narrower_than_min() {
        let viewport = Rect::new(0.0, 0.0, 800.0, 180.0);
        let anchor = Rect::new(100.0, 80.0, 220.0, 32.0);
        let natural = Vec2::new(220.0, 320.0);
        let placed = place_adaptive_popup(
            anchor,
            natural,
            Vec2::new(220.0, 120.0),
            viewport,
            Placement::BottomStart,
            8.0,
        );
        assert!((placed.rect.height() - 164.0).abs() < 1e-3);
        assert!(placed.rect.origin.y >= 8.0 - 1e-3);
        assert!(placed.rect.max().y <= viewport.max().y - 8.0 + 1e-3);
    }

    #[test]
    fn adaptive_popup_horizontal_expands_full_width_on_preferred_side_when_space_allows() {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);
        let anchor_left = Rect::new(80.0, 120.0, 40.0, 32.0);
        let placed_right = place_adaptive_popup(
            anchor_left,
            Vec2::new(320.0, 200.0),
            Vec2::new(140.0, 80.0),
            viewport,
            Placement::RightStart,
            8.0,
        );
        assert_eq!(placed_right.chosen_placement, Placement::RightStart);
        assert!((placed_right.rect.width() - 320.0).abs() < 1e-3);
        assert!((placed_right.rect.origin.x - (anchor_left.max().x + POPUP_GAP)).abs() < 1e-3);
        assert!((placed_right.arrow_tip.x - placed_right.rect.origin.x).abs() < 1e-3);

        let anchor_right = Rect::new(1120.0, 120.0, 40.0, 32.0);
        let placed_left = place_adaptive_popup(
            anchor_right,
            Vec2::new(320.0, 200.0),
            Vec2::new(140.0, 80.0),
            viewport,
            Placement::LeftStart,
            8.0,
        );
        assert_eq!(placed_left.chosen_placement, Placement::LeftStart);
        assert!((placed_left.rect.width() - 320.0).abs() < 1e-3);
        assert!((placed_left.rect.max().x - (anchor_right.origin.x - POPUP_GAP)).abs() < 1e-3);
        assert!((placed_left.arrow_tip.x - placed_left.rect.max().x).abs() < 1e-3);
    }

    #[test]
    fn adaptive_popup_horizontal_flips_to_opposite_side_for_full_width_when_preferred_lacks_space()
    {
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);
        let anchor_near_right = Rect::new(1140.0, 140.0, 40.0, 32.0);
        let placed = place_adaptive_popup(
            anchor_near_right,
            Vec2::new(320.0, 220.0),
            Vec2::new(140.0, 80.0),
            viewport,
            Placement::RightStart,
            8.0,
        );
        assert_eq!(placed.chosen_placement, Placement::LeftStart);
        assert!((placed.rect.width() - 320.0).abs() < 1e-3);
        assert!((placed.rect.max().x - (anchor_near_right.origin.x - POPUP_GAP)).abs() < 1e-3);
        assert!((placed.arrow_tip.x - placed.rect.max().x).abs() < 1e-3);

        let anchor_near_left = Rect::new(80.0, 500.0, 40.0, 32.0);
        let placed_flip_right = place_adaptive_popup(
            anchor_near_left,
            Vec2::new(320.0, 220.0),
            Vec2::new(140.0, 80.0),
            viewport,
            Placement::LeftEnd,
            8.0,
        );
        assert_eq!(placed_flip_right.chosen_placement, Placement::RightEnd);
        assert!((placed_flip_right.rect.width() - 320.0).abs() < 1e-3);
        assert!(
            (placed_flip_right.rect.origin.x - (anchor_near_left.max().x + POPUP_GAP)).abs() < 1e-3
        );
        assert!((placed_flip_right.arrow_tip.x - placed_flip_right.rect.origin.x).abs() < 1e-3);
    }

    #[test]
    fn adaptive_popup_horizontal_picks_larger_side_shrinks_and_clamps_secondary_axis() {
        let viewport = Rect::new(0.0, 0.0, 600.0, 300.0);
        let anchor = Rect::new(180.0, 240.0, 40.0, 32.0);
        let placed = place_adaptive_popup(
            anchor,
            Vec2::new(500.0, 400.0),
            Vec2::new(140.0, 80.0),
            viewport,
            Placement::LeftStart,
            8.0,
        );
        assert_eq!(placed.chosen_placement, Placement::RightStart);
        assert!((placed.rect.width() - 368.0).abs() < 1e-3);
        assert!((placed.rect.origin.x - (anchor.max().x + POPUP_GAP)).abs() < 1e-3);
        assert!((placed.rect.max().x - (viewport.max().x - 8.0)).abs() < 1e-3);
        assert!((placed.rect.height() - 284.0).abs() < 1e-3);
        assert!((placed.rect.origin.y - 8.0).abs() < 1e-3);
        assert!((placed.rect.max().y - 292.0).abs() < 1e-3);
        assert!((placed.arrow_tip.x - placed.rect.origin.x).abs() < 1e-3);
        assert!((placed.arrow_tip.y - anchor.center().y).abs() < 1e-3);

        let sym_anchor = Rect::new(280.0, 120.0, 40.0, 32.0);
        let tie_left = place_adaptive_popup(
            sym_anchor,
            Vec2::new(500.0, 160.0),
            Vec2::new(120.0, 80.0),
            viewport,
            Placement::Left,
            8.0,
        );
        assert_eq!(tie_left.chosen_placement, Placement::Left);
        assert!((tie_left.rect.width() - 268.0).abs() < 1e-3);
        assert!((tie_left.rect.origin.x - 8.0).abs() < 1e-3);

        let tie_right = place_adaptive_popup(
            sym_anchor,
            Vec2::new(500.0, 160.0),
            Vec2::new(120.0, 80.0),
            viewport,
            Placement::Right,
            8.0,
        );
        assert_eq!(tie_right.chosen_placement, Placement::Right);
        assert!((tie_right.rect.width() - 268.0).abs() < 1e-3);
        assert!((tie_right.rect.max().x - 592.0).abs() < 1e-3);
    }

    #[test]
    fn adaptive_popup_horizontal_uses_safe_viewport_width_when_both_sides_narrower_than_min() {
        let viewport = Rect::new(0.0, 0.0, 260.0, 400.0);
        let anchor = Rect::new(110.0, 120.0, 32.0, 32.0);
        let placed = place_adaptive_popup(
            anchor,
            Vec2::new(320.0, 180.0),
            Vec2::new(140.0, 80.0),
            viewport,
            Placement::LeftStart,
            8.0,
        );
        assert_eq!(placed.chosen_placement, Placement::RightStart);
        assert!((placed.rect.width() - 244.0).abs() < 1e-3);
        assert!((placed.rect.origin.x - 8.0).abs() < 1e-3);
        assert!((placed.rect.max().x - 252.0).abs() < 1e-3);
        assert!((placed.arrow_tip.x - placed.rect.origin.x).abs() < 1e-3);
        assert!((placed.arrow_tip.y - anchor.center().y).abs() < 1e-3);
    }

    #[test]
    fn anchored_flyout_frame_narrow_width_clamps_inner_rect_to_zero_without_overflow() {
        let style = AnchoredFlyoutStyle::default();
        let narrow = AnchoredFlyoutFrame::from_rect(Rect::new(10.0, 20.0, 32.0, 24.0), style);
        assert!((narrow.inner_rect.width() - 24.0).abs() < 1e-3);
        assert!((narrow.inner_rect.height() - 16.0).abs() < 1e-3);
        assert!(narrow.inner_rect.max().x <= narrow.popup_rect().max().x + 1e-3);
        assert!(narrow.inner_rect.max().y <= narrow.popup_rect().max().y + 1e-3);

        let ultra_narrow = AnchoredFlyoutFrame::from_rect(Rect::new(10.0, 20.0, 6.0, 6.0), style);
        assert!((ultra_narrow.inner_rect.width() - 0.0).abs() < 1e-3);
        assert!((ultra_narrow.inner_rect.height() - 0.0).abs() < 1e-3);
        assert!(ultra_narrow.inner_rect.origin.x >= ultra_narrow.popup_rect().origin.x - 1e-3);
        assert!(ultra_narrow.inner_rect.max().x <= ultra_narrow.popup_rect().max().x + 1e-3);
        assert!(ultra_narrow.inner_rect.origin.y >= ultra_narrow.popup_rect().origin.y - 1e-3);
        assert!(ultra_narrow.inner_rect.max().y <= ultra_narrow.popup_rect().max().y + 1e-3);

        let comfortable =
            AnchoredFlyoutStyle::default().with_padding_preset(OverlayPaddingPreset::Comfortable);
        let sub_padding =
            AnchoredFlyoutFrame::from_rect(Rect::new(10.0, 20.0, 15.0, 12.0), comfortable);
        assert!((sub_padding.inner_rect.width() - 0.0).abs() < 1e-3);
        assert!((sub_padding.inner_rect.height() - 0.0).abs() < 1e-3);
        assert!((sub_padding.inner_rect.origin.x - 18.0).abs() < 1e-3);
        assert!((sub_padding.inner_rect.origin.y - 26.0).abs() < 1e-3);
        assert!(sub_padding.inner_rect.origin.x >= sub_padding.popup_rect().origin.x - 1e-3);
        assert!(sub_padding.inner_rect.max().x <= sub_padding.popup_rect().max().x + 1e-3);
        assert!(sub_padding.inner_rect.origin.y >= sub_padding.popup_rect().origin.y - 1e-3);
        assert!(sub_padding.inner_rect.max().y <= sub_padding.popup_rect().max().y + 1e-3);
    }

    #[test]
    fn overlay_stack_parent_overlay_strictly_orders_child_above_parent() {
        let mut stack = OverlayStack::new();
        stack.push(
            OverlayEntry::popover(20, OverlayAnchor::Mounted(MountedKey::from_raw(1)), Rect::new(200.0, 100.0, 120.0, 80.0))
                .with_parent_overlay(10),
        );
        stack.push(OverlayEntry::menu(
            10,
            1,
            Rect::new(20.0, 20.0, 240.0, 180.0),
        ));

        let parent_key = stack.key_of(&stack.entries()[1]);
        let child_key = stack.key_of(&stack.entries()[0]);
        assert!(
            child_key > parent_key,
            "child overlay key ({child_key}) must be strictly greater than parent ({parent_key})"
        );
        assert_eq!(stack.top().map(|e| e.node), Some(20));
    }

    #[test]
    fn overlay_stack_close_outside_cascade_handles_nested_layers_tooltip_and_modal() {
        let layer1 = Rect::new(20.0, 20.0, 240.0, 180.0);
        let layer2 = Rect::new(264.0, 120.0, 180.0, 100.0);

        let mut stack = OverlayStack::new();
        stack.push(OverlayEntry::popover(1, OverlayAnchor::Mounted(MountedKey::from_raw(100)), layer1));
        stack.push(OverlayEntry::popover(2, OverlayAnchor::Mounted(MountedKey::from_raw(1)), layer2).with_parent_overlay(1));

        assert!(
            stack
                .close_outside_cascade(Vec2::new(300.0, 150.0))
                .is_empty()
        );
        assert!(stack.contains(1));
        assert!(stack.contains(2));

        assert_eq!(stack.close_outside_cascade(Vec2::new(50.0, 50.0)), vec![2]);
        assert!(stack.contains(1));
        assert!(!stack.contains(2));

        stack.push(OverlayEntry::popover(2, OverlayAnchor::Mounted(MountedKey::from_raw(1)), layer2).with_parent_overlay(1));
        stack.push(OverlayEntry::tooltip(
            3,
            2,
            Rect::new(400.0, 400.0, 100.0, 28.0),
        ));
        assert_eq!(
            stack.close_outside_cascade(Vec2::new(450.0, 410.0)),
            vec![3, 2, 1]
        );
        assert!(stack.is_empty());

        stack.push(OverlayEntry::modal(10, layer1, ScopeId::from_raw(10)));
        stack.push(OverlayEntry::popover(11, OverlayAnchor::Mounted(MountedKey::from_raw(101)), layer2).with_parent_overlay(10));
        assert_eq!(
            stack.close_outside_cascade(Vec2::new(800.0, 600.0)),
            vec![11]
        );
        assert!(stack.contains(10));
        assert!(!stack.contains(11));
    }

    #[test]
    fn nested_hover_popover_state_keeps_open_across_bridge_gap_and_closes_after_grace() {
        let trigger = Rect::new(260.0, 220.0, 28.0, 28.0);
        let popover = Rect::new(120.0, 116.0, 168.0, 100.0);

        let mut hover = NestedHoverPopoverState::new();
        hover.set_geometry(trigger, popover);

        assert!(hover.update_pointer(trigger.center(), 1000));
        assert!(hover.open);
        assert!(hover.hover_on_trigger);

        let gap_point = Vec2::new(trigger.center().x, 218.0);
        assert!(hover.contains_point(gap_point));
        assert!(!hover.update_pointer(gap_point, 1016));
        assert!(hover.open);
        assert_eq!(hover.close_deadline_ms, None);

        assert!(!hover.update_pointer(popover.center(), 1032));
        assert!(hover.open);
        assert!(hover.hover_on_popover);

        let outside = Vec2::new(10.0, 10.0);
        assert!(!hover.update_pointer(outside, 1100));
        assert!(hover.open);
        assert_eq!(hover.close_deadline_ms, Some(1220));
        assert!(!hover.tick(1200));
        assert!(hover.open);
        assert!(hover.tick(1220));
        assert!(!hover.open);
        assert_eq!(hover.close_deadline_ms, None);
    }

    #[test]
    fn window_overlay_entry_is_persistent_and_anchorless() {
        let bounds = Rect::new(10.0, 10.0, 240.0, 36.0);
        let entry = OverlayEntry::window_overlay(42, bounds);
        assert_eq!(entry.node, 42);
        assert_eq!(entry.geometry_anchor, None);
        assert_eq!(entry.lifecycle_anchor, None);
        assert_eq!(entry.exclusive_group, None);
        assert_eq!(entry.kind, OverlayKind::WindowOverlay);
        assert_eq!(entry.bounds, bounds);
        assert!(entry.pass_through_outside_pointer);
        assert!(!entry.kind.light_dismiss());
        assert!(!entry.kind.escape_closes());
    }

    #[test]
    fn overlay_stack_outside_cascade_result_distinguishes_tooltip_only_from_blocking_light_dismiss()
    {
        let click_point = Vec2::new(60.0, 60.0);

        let mut stack = OverlayStack::new();
        stack.push(OverlayEntry::window_overlay(
            1,
            Rect::new(400.0, 20.0, 200.0, 44.0),
        ));
        stack.push(OverlayEntry::tooltip(
            2,
            100,
            Rect::new(80.0, 90.0, 120.0, 28.0),
        ));
        let preview = stack.peek_outside_cascade(click_point);
        let actual = stack.close_outside_cascade_result(click_point);
        assert_eq!(preview, actual);
        assert_eq!(actual.closed_nodes, vec![2]);
        assert!(!actual.closed_non_tooltip);
        assert!(!actual.consumes_outside_pointer);
        assert!(stack.contains(1));
        assert!(!stack.contains(2));

        let mut modal_stack = OverlayStack::new();
        modal_stack.push(OverlayEntry::modal(
            10,
            Rect::new(20.0, 20.0, 400.0, 300.0),
            ScopeId::from_raw(10),
        ));
        modal_stack.push(OverlayEntry::tooltip(
            11,
            101,
            Rect::new(80.0, 90.0, 120.0, 28.0),
        ));
        let preview = modal_stack.peek_outside_cascade(click_point);
        let actual = modal_stack.close_outside_cascade_result(click_point);
        assert_eq!(preview, actual);
        assert_eq!(actual.closed_nodes, vec![11]);
        assert!(!actual.closed_non_tooltip);
        assert!(!actual.consumes_outside_pointer);
        assert!(modal_stack.contains(10));
        assert!(!modal_stack.contains(11));

        let mut popover_stack = OverlayStack::new();
        popover_stack.push(OverlayEntry::popover(
            20,
            OverlayAnchor::Mounted(MountedKey::from_raw(200)),
            Rect::new(300.0, 200.0, 180.0, 120.0),
        ));
        popover_stack.push(OverlayEntry::tooltip(
            21,
            201,
            Rect::new(320.0, 330.0, 100.0, 28.0),
        ));
        let preview = popover_stack.peek_outside_cascade(click_point);
        let actual = popover_stack.close_outside_cascade_result(click_point);
        assert_eq!(preview, actual);
        assert_eq!(actual.closed_nodes, vec![21, 20]);
        assert!(actual.closed_non_tooltip);
        assert!(actual.consumes_outside_pointer);
        assert!(popover_stack.is_empty());

        let mut passthrough_stack = OverlayStack::new();
        passthrough_stack.push(
            OverlayEntry::popover(30, OverlayAnchor::Mounted(MountedKey::from_raw(300)), Rect::new(300.0, 200.0, 180.0, 120.0))
                .with_pass_through_outside_pointer(true),
        );
        passthrough_stack.push(OverlayEntry::tooltip(
            31,
            301,
            Rect::new(320.0, 330.0, 100.0, 28.0),
        ));
        let preview = passthrough_stack.peek_outside_cascade(click_point);
        let actual = passthrough_stack.close_outside_cascade_result(click_point);
        assert_eq!(preview, actual);
        assert_eq!(actual.closed_nodes, vec![31, 30]);
        assert!(actual.closed_non_tooltip);
        assert!(!actual.consumes_outside_pointer);
        assert!(passthrough_stack.is_empty());
    }

    fn collect_overlay_case(
        kind: &str,
        ctx: crate::surface_chrome::SurfaceContext,
        override_opt: Option<unbound_theme::SurfaceOverride>,
    ) -> crate::SceneCollector {
        let vp = viewport();
        let anchor = Rect::new(80.0, 80.0, 120.0, 32.0);
        let mut collector = crate::SceneCollector::new(0);
        collector.set_surface_context(ctx);

        match kind {
            "menu" => {
                let mut desc = crate::menu::MenuDesc::context_menu(
                    Rect::new(40.0, 40.0, 200.0, 80.0),
                    vec![crate::menu::MenuItem::action("Open")],
                );
                desc.surface_override = override_opt;
                let (out, _) = crate::menu::emit_menu(
                    101,
                    1,
                    &desc,
                    &crate::menu::MenuState::new(),
                    crate::ControlState::default(),
                );
                collector.push(101, out);
            }
            "context_menu" => {
                let mut svc = crate::context_menu::ContextMenuService::new();
                svc.set_surface_override(override_opt);
                svc.open(
                    Vec2::new(60.0, 60.0),
                    1,
                    None,
                    vec![crate::menu::MenuItem::action("Copy")],
                );
                let desc = svc
                    .current_desc(180.0, 320.0, vp)
                    .expect("context menu desc");
                let (out, _) = crate::menu::emit_menu(
                    102,
                    1,
                    &desc,
                    &crate::menu::MenuState::new(),
                    crate::ControlState::default(),
                );
                collector.push(102, out);
            }
            "popover" => {
                let mut desc =
                    crate::popover::PopoverDesc::new(anchor, vp, Vec2::new(200.0, 120.0));
                desc.surface_override = override_opt;
                let pop =
                    crate::popover::emit_popover(103, 1, &desc, crate::ControlState::default());
                collector.push(103, pop.output);
            }
            "combobox" => {
                let mut desc = crate::combobox::ComboboxDesc::new(
                    anchor,
                    vec![crate::combobox::ComboItem::new("a", "Alpha")],
                );
                desc.surface_override = override_opt;
                let state = crate::combobox::ComboboxState::new(&desc);
                let out = crate::combobox::emit_combobox_popup(
                    &desc,
                    &state,
                    Rect::new(80.0, 116.0, 180.0, 120.0),
                    None,
                    &mut [],
                );
                collector.push(104, out);
            }
            "input_dropdown" => {
                let mut desc = crate::input_dropdown::InputDropdownDesc::new(anchor, vp)
                    .with_items(vec![crate::input_dropdown::InputDropdownItem::new(
                        "1", "Item 1",
                    )]);
                desc.surface_override = override_opt;
                let mut state = crate::input_dropdown::InputDropdownState {
                    open: true,
                    ..crate::input_dropdown::InputDropdownState::default()
                };
                let out = crate::input_dropdown::emit_input_dropdown(105, &desc, &mut state);
                collector.push(105, out);
            }
            "hover_card" => {
                let mut desc =
                    crate::hover_card::HoverCardDesc::new(anchor, vp, Vec2::new(220.0, 100.0));
                desc.surface_override = override_opt;
                let (out, _) = crate::hover_card::emit_hover_card(
                    106,
                    1,
                    &desc,
                    &[],
                    crate::ControlState::default(),
                );
                collector.push(106, out);
            }
            "address_bar" => {
                let mut desc = crate::address_bar::AddressBarDesc::new(
                    Rect::new(40.0, 24.0, 420.0, 32.0),
                    vec!["Home".to_owned(), "Docs".to_owned()],
                )
                .with_history_paths(vec!["/Home/Docs".to_owned(), "/Home/Work".to_owned()]);
                desc.viewport = Some(vp);
                desc.surface_override = override_opt;
                let mut state = crate::address_bar::AddressBarState::new();
                assert!(state.open_history_dropdown(&desc));
                let out = crate::address_bar::emit_address_bar(
                    107,
                    &desc,
                    &state,
                    crate::ControlState::default(),
                    &[],
                );
                collector.push(107, out);
            }
            "scale_osd" => {
                let mut desc = crate::scale_osd::ScaleOsdDesc::new(vp, 1.25);
                desc.visible = true;
                desc.opacity = 1.0;
                desc.surface_override = override_opt;
                let out = crate::scale_osd::emit_scale_osd(
                    108,
                    &desc,
                    crate::ControlState::default(),
                    &[],
                );
                collector.push(108, out);
            }
            "alert_dialog" => {
                let mut desc = crate::alert_dialog::AlertDialogDesc::new(
                    Rect::new(400.0, 220.0, 380.0, 180.0),
                    "Confirm action",
                );
                desc.surface_override = override_opt;
                let out = crate::alert_dialog::emit_alert_dialog(
                    109,
                    vp,
                    &desc,
                    &[],
                    crate::ControlState::default(),
                );
                collector.push(109, out.output);
            }
            "modal" => {
                let mut desc = crate::modal::ModalDesc::new(Rect::new(360.0, 180.0, 440.0, 260.0));
                desc.surface_override = override_opt;
                let out = crate::modal::emit_modal(
                    110,
                    vp,
                    &desc,
                    ScopeId::from_raw(110),
                    crate::ControlState::default(),
                );
                collector.push(110, out.output);
            }
            "anchored_flyout" => {
                let style = AnchoredFlyoutStyle {
                    surface_override: override_opt,
                    ..AnchoredFlyoutStyle::default()
                };
                let frame = AnchoredFlyoutFrame::place(
                    anchor,
                    Vec2::new(240.0, 140.0),
                    vp,
                    Placement::BottomStart,
                    style,
                );
                let mut wrap = crate::WidgetOutput::default();
                wrap.overlays.push(frame.build_popover_surface(111));
                collector.push(111, wrap);
            }
            other => panic!("unknown overlay case: {other}"),
        }

        collector
    }

    const ALL_OVERLAY_CASES: [&str; 11] = [
        "menu",
        "context_menu",
        "popover",
        "combobox",
        "input_dropdown",
        "hover_card",
        "address_bar",
        "scale_osd",
        "alert_dialog",
        "modal",
        "anchored_flyout",
    ];

    #[test]
    fn all_overlay_primitives_follow_four_surface_styles() {
        use unbound_gpu::data::PrimType;
        use unbound_theme::{SurfaceStyle, ThemeKind, Token};

        for kind in ALL_OVERLAY_CASES {
            let is_dialog = matches!(kind, "alert_dialog" | "modal");
            let acrylic = collect_overlay_case(
                kind,
                crate::surface_chrome::SurfaceContext {
                    theme: ThemeKind::Dark,
                    style: SurfaceStyle::Acrylic,
                    system_transparency_enabled: true,
                    corner: unbound_theme::CornerContext::default(),
                    supports_backdrop: true,
                    resolved_surfaces: None,
                },
                None,
            );
            if is_dialog {
                assert!(
                    acrylic.backdrops.is_empty(),
                    "{kind}: Dialog role must emit 0 BackdropRequests even under Acrylic"
                );
                assert!(
                    acrylic.primitives.iter().any(|p| {
                        p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                            && (p.opacity() - 1.0).abs() < 0.01
                    }),
                    "{kind}: Dialog role must emit opaque ACRYLIC_FALLBACK fill"
                );
            } else {
                assert_eq!(
                    acrylic.backdrops.len(),
                    1,
                    "{kind}: Acrylic must emit exactly 1 BackdropRequest"
                );
                assert_eq!(acrylic.backdrops[0].preset, AcrylicPreset::Transient);
                assert!(
                    acrylic.primitives.iter().any(|p| {
                        p.fill_token_or_uv == u32::from(Token::ACRYLIC_TINT_TRANSIENT.raw())
                            && p.opacity() < 0.5
                    }),
                    "{kind}: Acrylic must emit translucent ACRYLIC_TINT_TRANSIENT fill"
                );
            }

            let solid = collect_overlay_case(
                kind,
                crate::surface_chrome::SurfaceContext {
                    theme: ThemeKind::Dark,
                    style: SurfaceStyle::Solid,
                    system_transparency_enabled: true,
                    corner: unbound_theme::CornerContext::default(),
                    supports_backdrop: true,
                    resolved_surfaces: None,
                },
                None,
            );
            assert!(
                solid.backdrops.is_empty(),
                "{kind}: Solid must emit 0 BackdropRequests"
            );
            assert!(
                solid.primitives.iter().any(|p| {
                    p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                        && (p.opacity() - 1.0).abs() < 0.01
                }),
                "{kind}: Solid must emit opaque ACRYLIC_FALLBACK fill"
            );

            let translucent = collect_overlay_case(
                kind,
                crate::surface_chrome::SurfaceContext {
                    theme: ThemeKind::Dark,
                    style: SurfaceStyle::Translucent,
                    system_transparency_enabled: true,
                    corner: unbound_theme::CornerContext::default(),
                    supports_backdrop: true,
                    resolved_surfaces: None,
                },
                None,
            );
            assert!(
                translucent.backdrops.is_empty(),
                "{kind}: Translucent must emit 0 BackdropRequests"
            );
            if is_dialog {
                assert!(
                    translucent.primitives.iter().any(|p| {
                        p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                            && (p.opacity() - 1.0).abs() < 0.01
                    }),
                    "{kind}: Dialog role must remain opaque under Translucent"
                );
            } else {
                assert!(
                    translucent.primitives.iter().any(|p| {
                        p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                            && p.opacity() > 0.70
                            && p.opacity() < 0.95
                    }),
                    "{kind}: Translucent must emit frosted ACRYLIC_FALLBACK fill"
                );
            }

            let flat = collect_overlay_case(
                kind,
                crate::surface_chrome::SurfaceContext {
                    theme: ThemeKind::Dark,
                    style: SurfaceStyle::Flat,
                    system_transparency_enabled: true,
                    corner: unbound_theme::CornerContext::default(),
                    supports_backdrop: true,
                    resolved_surfaces: None,
                },
                None,
            );
            assert!(
                flat.backdrops.is_empty(),
                "{kind}: Flat must emit 0 BackdropRequests"
            );
            assert!(
                flat.primitives
                    .iter()
                    .all(|p| p.prim_type() != PrimType::Shadow),
                "{kind}: Flat must suppress overlay shadow primitives"
            );
            assert!(
                flat.primitives
                    .iter()
                    .any(|p| p.border_token_or_tex == u32::from(Token::CARD_BORDER.raw())),
                "{kind}: Flat must use CARD_BORDER stroke"
            );
        }
    }

    #[test]
    fn all_overlay_primitives_degrade_under_high_contrast_and_disabled_transparency() {
        use unbound_theme::{SurfaceStyle, ThemeKind, Token};

        let degraded_contexts = [
            (
                "high_contrast",
                crate::surface_chrome::SurfaceContext {
                    theme: ThemeKind::HighContrast,
                    style: SurfaceStyle::Acrylic,
                    system_transparency_enabled: true,
                    corner: unbound_theme::CornerContext::default(),
                    supports_backdrop: true,
                    resolved_surfaces: None,
                },
            ),
            (
                "transparency_disabled",
                crate::surface_chrome::SurfaceContext {
                    theme: ThemeKind::Light,
                    style: SurfaceStyle::Acrylic,
                    system_transparency_enabled: false,
                    corner: unbound_theme::CornerContext::default(),
                    supports_backdrop: true,
                    resolved_surfaces: None,
                },
            ),
        ];

        for (label, ctx) in degraded_contexts {
            for kind in ALL_OVERLAY_CASES {
                let collector = collect_overlay_case(kind, ctx, None);
                assert!(
                    collector.backdrops.is_empty(),
                    "{kind} under {label}: must emit 0 BackdropRequests"
                );
                assert!(
                    collector.primitives.iter().any(|p| {
                        p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                            && (p.opacity() - 1.0).abs() < 0.01
                    }),
                    "{kind} under {label}: must degrade to opaque ACRYLIC_FALLBACK"
                );
            }
        }
    }

    #[test]
    fn all_overlay_primitives_honor_explicit_surface_override() {
        use unbound_theme::{SurfaceOverride, SurfaceStyle, ThemeKind, Token};

        let acrylic_ctx = crate::surface_chrome::SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            corner: unbound_theme::CornerContext::default(),
            supports_backdrop: true,
            resolved_surfaces: None,
        };
        let hc_ctx = crate::surface_chrome::SurfaceContext {
            theme: ThemeKind::HighContrast,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            corner: unbound_theme::CornerContext::default(),
            supports_backdrop: true,
            resolved_surfaces: None,
        };

        for kind in ALL_OVERLAY_CASES {
            let locked_solid = collect_overlay_case(
                kind,
                acrylic_ctx,
                Some(SurfaceOverride::Style(SurfaceStyle::Solid)),
            );
            assert!(
                locked_solid.backdrops.is_empty(),
                "{kind}: SurfaceOverride::Style(Solid) must suppress BackdropRequest"
            );
            assert!(
                locked_solid.primitives.iter().any(|p| {
                    p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                        && (p.opacity() - 1.0).abs() < 0.01
                }),
                "{kind}: SurfaceOverride::Style(Solid) must emit opaque ACRYLIC_FALLBACK"
            );

            let locked_translucent = collect_overlay_case(
                kind,
                acrylic_ctx,
                Some(SurfaceOverride::Style(SurfaceStyle::Translucent)),
            );
            assert!(
                locked_translucent.backdrops.is_empty(),
                "{kind}: SurfaceOverride::Style(Translucent) must emit 0 BackdropRequests"
            );
            let is_dialog = matches!(kind, "alert_dialog" | "modal");
            if is_dialog {
                assert!(
                    locked_translucent.primitives.iter().any(|p| {
                        p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                            && (p.opacity() - 1.0).abs() < 0.01
                    }),
                    "{kind}: Dialog role must stay opaque even with Translucent override"
                );
            } else {
                assert!(
                    locked_translucent.primitives.iter().any(|p| {
                        p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                            && p.opacity() > 0.5
                            && p.opacity() < 1.0
                    }),
                    "{kind}: SurfaceOverride::Style(Translucent) must emit translucent ACRYLIC_FALLBACK"
                );
            }

            let locked_hc = collect_overlay_case(
                kind,
                hc_ctx,
                Some(SurfaceOverride::Style(SurfaceStyle::Acrylic)),
            );
            assert!(
                locked_hc.backdrops.is_empty(),
                "{kind}: HighContrast must override SurfaceOverride::Style(Acrylic) to 0 BackdropRequests"
            );
            assert!(
                locked_hc.primitives.iter().any(|p| {
                    p.fill_token_or_uv == u32::from(Token::ACRYLIC_FALLBACK.raw())
                        && (p.opacity() - 1.0).abs() < 0.01
                }),
                "{kind}: HighContrast must keep opaque ACRYLIC_FALLBACK even with Acrylic override"
            );
        }
    }

    #[test]
    fn overlay_entry_decoupled_anchors_and_exclusive_group_builders() {
        let bounds = Rect::new(40.0, 50.0, 220.0, 140.0);
        let group = OverlayGroupId::new(7);
        let entry = OverlayEntry::popover(100, OverlayAnchor::Mounted(MountedKey::from_raw(10)), bounds)
            .with_geometry_anchor(Some(20))
            .with_lifecycle_anchor(None)
            .with_exclusive_group(group);

        assert_eq!(entry.geometry_anchor, Some(20));
        assert_eq!(entry.lifecycle_anchor, None);
        assert_eq!(entry.exclusive_group, Some(group));

        let mut stack = OverlayStack::new();
        stack.push(entry);
        stack.push(OverlayEntry::popover(101, OverlayAnchor::Mounted(MountedKey::from_raw(10)), bounds));
        let pruned = stack.prune_anchors(|id| id != 10 && id != 20);
        assert_eq!(pruned, 1);
        assert!(stack.contains(100));
        assert!(!stack.contains(101));
    }

    #[test]
    fn fixed_row_virtual_window_ephemeral_scroll_inherits_dynamic_overlay_z() {
        let viewport = Rect::new(10.0, 40.0, 260.0, 180.0);
        let popup_rect = Rect::new(0.0, 0.0, 280.0, 240.0);
        let window = FixedRowVirtualWindow::new(viewport, 32.0, 20, 0.0);

        let mut out_default = crate::WidgetOutput::default();
        window.register_popup_ephemeral_scroll(1, popup_rect, &mut out_default);
        assert_eq!(out_default.scroll_areas.len(), 1);
        assert_eq!(
            out_default.scroll_areas[0].z,
            unbound_abi::LayerTier::TRANSIENT_POPUP_BASE + 100
        );

        let mut out_nested = crate::WidgetOutput::default();
        window.register_popup_ephemeral_scroll_with_z(2, popup_rect, 3000, &mut out_nested);
        assert_eq!(out_nested.scroll_areas.len(), 1);
        assert_eq!(out_nested.scroll_areas[0].z, 3100);
    }

    #[test]
    fn floating_chrome_and_window_overlay_are_non_blocking_kinds() {
        for non_blocking in [
            OverlayKind::FloatingChrome,
            OverlayKind::WindowOverlay,
            OverlayKind::HoverPreview,
            OverlayKind::Tooltip,
            OverlayKind::Toast,
        ] {
            assert!(non_blocking.is_non_blocking());
            assert!(!non_blocking.blocks_tooltips());
            assert!(!non_blocking.blocks_sibling_wheel());
            assert!(!non_blocking.escape_closes());
            assert_eq!(non_blocking.layer(), PassLayer::Overlay);
            assert_eq!(
                OverlayLayerKind::from(non_blocking),
                OverlayLayerKind::Persistent
            );
            assert_eq!(
                OverlayMotionKind::default_for_kind(non_blocking),
                OverlayMotionKind::Fade
            );
        }
        assert!(!OverlayKind::FloatingChrome.light_dismiss());
        assert!(!OverlayKind::WindowOverlay.light_dismiss());
        assert!(!OverlayKind::HoverPreview.light_dismiss());

        for blocking in [OverlayKind::Popover, OverlayKind::Menu, OverlayKind::Modal] {
            assert!(!blocking.is_non_blocking());
            assert!(blocking.blocks_tooltips());
            assert!(blocking.blocks_sibling_wheel());
        }

        let entry = OverlayEntry::floating_chrome(0xFC01, Rect::new(10.0, 20.0, 200.0, 44.0));
        assert_eq!(entry.kind, OverlayKind::FloatingChrome);
        assert_eq!(entry.focus_scope, None);
        assert!(entry.pass_through_outside_pointer);

        let hp = OverlayEntry::hover_preview(0xF001, 0xA001, Rect::new(16.0, 44.0, 260.0, 180.0));
        assert_eq!(hp.kind, OverlayKind::HoverPreview);
        assert_eq!(hp.geometry_anchor, Some(0xA001));
        assert_eq!(hp.lifecycle_anchor, Some(0xA001));
        assert_eq!(hp.focus_scope, None);
        assert!(hp.pass_through_outside_pointer);
    }

    #[test]
    fn peek_outside_cascade_passes_through_hover_preview_without_blocking_popover_dismiss() {
        let mut stack = OverlayStack::new();
        let popover_rect = Rect::new(20.0, 60.0, 180.0, 140.0);
        let preview_rect = Rect::new(300.0, 60.0, 240.0, 160.0);

        stack.push(OverlayEntry::popover(101, OverlayAnchor::Mounted(MountedKey::from_raw(10)), popover_rect));
        stack.push(OverlayEntry::hover_preview(202, 20, preview_rect));

        let outside = Vec2::new(600.0, 400.0);
        let preview = stack.peek_outside_cascade(outside);
        assert_eq!(preview.closed_nodes, vec![101]);
        assert!(preview.closed_non_tooltip);
        assert!(!preview.closed_nodes.contains(&202));

        let inside_preview = Vec2::new(340.0, 100.0);
        let preview_inside = stack.peek_outside_cascade(inside_preview);
        assert_eq!(preview_inside.closed_nodes, vec![101]);
        assert!(!preview_inside.closed_nodes.contains(&202));
    }

    #[test]
    fn outside_dismiss_skips_higher_floating_chrome_window_overlay_and_missed_toast_while_modal_blocks()
    {
        let popover_rect = Rect::new(20.0, 60.0, 180.0, 140.0);
        let menu_rect = Rect::new(220.0, 60.0, 160.0, 120.0);
        let chrome_rect = Rect::new(420.0, 40.0, 200.0, 48.0);
        let win_overlay_rect = Rect::new(420.0, 120.0, 200.0, 64.0);
        let toast_rect = Rect::new(420.0, 220.0, 240.0, 56.0);
        let blank_outside = Vec2::new(760.0, 420.0);

        let mut stack = OverlayStack::new();
        stack.push(OverlayEntry::popover(
            1,
            OverlayAnchor::Mounted(MountedKey::from_raw(10)),
            popover_rect,
        ));
        stack.push(OverlayEntry::menu(2, 20, menu_rect));
        stack.push(OverlayEntry::floating_chrome(3, chrome_rect));
        stack.push(OverlayEntry::window_overlay(4, win_overlay_rect));
        stack.push(OverlayEntry::toast(5, toast_rect));

        assert_eq!(stack.top_light_dismiss().map(|e| e.node), Some(2));

        let preview = stack.peek_outside_cascade(blank_outside);
        assert_eq!(preview.closed_nodes, vec![2, 1]);
        assert!(preview.closed_non_tooltip);
        assert!(preview.consumes_outside_pointer);

        let mut single_stack = stack.clone();
        assert_eq!(single_stack.close_outside(blank_outside), Some(2));
        assert!(!single_stack.contains(2));
        assert!(single_stack.contains(1));
        assert!(single_stack.contains(3));
        assert!(single_stack.contains(4));
        assert!(single_stack.contains(5));

        let inside_chrome = chrome_rect.center();
        let chrome_preview = stack.peek_outside_cascade(inside_chrome);
        assert_eq!(chrome_preview.closed_nodes, vec![2, 1]);
        assert!(chrome_preview.closed_non_tooltip);

        let inside_win_overlay = win_overlay_rect.center();
        let win_preview = stack.peek_outside_cascade(inside_win_overlay);
        assert_eq!(win_preview.closed_nodes, vec![2, 1]);
        assert!(win_preview.closed_non_tooltip);

        let inside_toast = toast_rect.center();
        let toast_preview = stack.peek_outside_cascade(inside_toast);
        assert!(toast_preview.closed_nodes.is_empty());
        assert!(!toast_preview.closed_non_tooltip);
        let mut toast_single = stack.clone();
        assert_eq!(toast_single.close_outside(inside_toast), None);

        let actual = stack.close_outside_cascade_result(inside_chrome);
        assert_eq!(actual.closed_nodes, vec![2, 1]);
        assert!(!stack.contains(1));
        assert!(!stack.contains(2));
        assert!(stack.contains(3));
        assert!(stack.contains(4));
        assert!(stack.contains(5));

        let mut modal_stack = OverlayStack::new();
        modal_stack.push(OverlayEntry::popover(
            11,
            OverlayAnchor::Mounted(MountedKey::from_raw(110)),
            popover_rect,
        ));
        modal_stack.push(OverlayEntry::modal(
            12,
            Rect::new(100.0, 100.0, 300.0, 200.0),
            ScopeId::from_raw(12),
        ));
        assert_eq!(modal_stack.top_light_dismiss(), None);
        assert!(
            modal_stack
                .peek_outside_cascade(blank_outside)
                .closed_nodes
                .is_empty()
        );
        assert_eq!(modal_stack.close_outside(blank_outside), None);
        assert!(modal_stack.contains(11));
        assert!(modal_stack.contains(12));

        for kind in [
            OverlayKind::FloatingChrome,
            OverlayKind::WindowOverlay,
            OverlayKind::Popover,
            OverlayKind::Menu,
            OverlayKind::HoverPreview,
            OverlayKind::Tooltip,
            OverlayKind::Toast,
            OverlayKind::Modal,
        ] {
            assert_eq!(
                kind.occludes_lower_dismiss_targets(),
                !kind.is_non_blocking()
            );
        }
    }

    #[test]
    fn overlay_padding_preset_maps_three_semantic_tiers() {
        assert_eq!(
            OverlayPaddingPreset::default(),
            OverlayPaddingPreset::Comfortable
        );
        assert_eq!(OverlayPaddingPreset::None.to_edges(), Edges::ZERO);
        assert_eq!(OverlayPaddingPreset::Compact.to_edges(), Edges::all(4.0));
        assert_eq!(
            OverlayPaddingPreset::Comfortable.to_edges(),
            Edges::ltrb(16.0, 12.0, 14.0, 12.0)
        );
    }

    #[test]
    fn overlay_motion_kind_defaults_and_reduced_motion_degradation() {
        assert_eq!(
            OverlayMotionKind::default_for_kind(OverlayKind::Popover),
            OverlayMotionKind::PopupSlide
        );
        assert_eq!(
            OverlayMotionKind::default_for_kind(OverlayKind::Modal),
            OverlayMotionKind::ModalScale
        );
        assert_eq!(
            OverlayMotionKind::default_for_kind(OverlayKind::FloatingChrome),
            OverlayMotionKind::Fade
        );

        let normal_popup = OverlayMotionKind::PopupSlide.resolve(false);
        assert_eq!(normal_popup.effective_kind, OverlayMotionKind::PopupSlide);
        assert!(normal_popup.allow_spatial_motion);
        assert!(normal_popup.enter_duration_ms > 0);
        assert!(normal_popup.exit_duration_ms > 0);

        let normal_fade = OverlayMotionKind::Fade.resolve(false);
        assert!(!normal_fade.allow_spatial_motion);
        assert!(normal_fade.enter_duration_ms > 0);

        for kind in [
            OverlayMotionKind::None,
            OverlayMotionKind::Fade,
            OverlayMotionKind::PopupSlide,
            OverlayMotionKind::ModalScale,
            OverlayMotionKind::DrawerSlide,
        ] {
            let degraded = kind.resolve(true);
            assert_eq!(degraded.effective_kind, OverlayMotionKind::None);
            assert!(!degraded.allow_spatial_motion);
            assert_eq!(degraded.enter_duration_ms, 0);
            assert_eq!(degraded.exit_duration_ms, 0);
        }
    }

    #[test]
    fn official_overlay_widgets_follow_five_tier_elevation_contract() {
        use unbound_theme::OverlayElevationTier;

        let vp = viewport();
        let anchor = Rect::new(120.0, 120.0, 120.0, 32.0);

        let tip = crate::tooltip::TooltipDesc::labeled(anchor, vp, "Hint");
        let (tip_out, _) = crate::tooltip::emit_tooltip(1, 0, &tip, crate::ControlState::default());
        assert_eq!(
            tip_out.surfaces[0].elevation_shadow,
            OverlayElevationTier::Tooltip.shadow_radius()
        );

        let menu_desc = crate::menu::MenuDesc::context_menu(
            Rect::new(40.0, 40.0, 180.0, 80.0),
            vec![crate::menu::MenuItem::action("Open")],
        );
        let (menu_out, _) = crate::menu::emit_menu(
            2,
            1,
            &menu_desc,
            &crate::menu::MenuState::new(),
            crate::ControlState::default(),
        );
        assert_eq!(
            menu_out.surfaces[0].elevation_shadow,
            OverlayElevationTier::Menu.shadow_radius()
        );

        let cbf_desc = crate::command_bar_flyout::CommandBarFlyoutDesc::new(Rect::new(
            40.0, 40.0, 160.0, 40.0,
        ));
        let cbf_out = crate::command_bar_flyout::emit_command_bar_flyout(
            3,
            &cbf_desc,
            crate::ControlState::default(),
            &mut [],
        );
        assert_eq!(
            cbf_out.surfaces[0].elevation_shadow,
            OverlayElevationTier::Menu.shadow_radius()
        );

        let notice = crate::notice::NoticeEntry::standard_card(1, "Saved", "All changes saved.");
        let notice_out = crate::notice::emit_notice(
            4,
            &notice,
            Rect::new(900.0, 600.0, 320.0, 72.0),
            &crate::notice::NoticeGlyphSet::default(),
            crate::ControlState::default(),
            crate::notice::NoticeRenderOptions::default(),
        );
        assert_eq!(
            notice_out.output.overlays[0]
                .surface_chrome
                .expect("notice chrome")
                .elevation_shadow,
            OverlayElevationTier::Menu.shadow_radius()
        );

        let task_desc =
            crate::task_hud::TaskHudDesc::new(Rect::new(20.0, 20.0, 280.0, 72.0), Vec::new());
        let task_out =
            crate::task_hud::emit_task_hud(5, &task_desc, crate::ControlState::default(), &[]);
        assert_eq!(
            task_out.surfaces[0].elevation_shadow,
            OverlayElevationTier::Island.shadow_radius()
        );

        let mut osd_desc = crate::scale_osd::ScaleOsdDesc::new(vp, 1.0);
        osd_desc.visible = true;
        osd_desc.opacity = 1.0;
        let osd_out =
            crate::scale_osd::emit_scale_osd(6, &osd_desc, crate::ControlState::default(), &[]);
        assert_eq!(
            osd_out.overlays[0]
                .surface_chrome
                .expect("scale osd chrome")
                .elevation_shadow,
            OverlayElevationTier::Island.shadow_radius()
        );

        let pop_desc = crate::popover::PopoverDesc::new(anchor, vp, Vec2::new(200.0, 100.0));
        let pop_out = crate::popover::emit_popover(7, 1, &pop_desc, crate::ControlState::default());
        assert_eq!(
            pop_out.output.surfaces[0].elevation_shadow,
            OverlayElevationTier::Flyout.shadow_radius()
        );

        let popconfirm_desc =
            crate::popconfirm::PopconfirmDesc::new(Rect::new(40.0, 40.0, 240.0, 110.0), "Delete?");
        let popconfirm_out = crate::popconfirm::emit_popconfirm(
            8,
            &popconfirm_desc,
            crate::ControlState::default(),
            &[],
        );
        assert_eq!(
            popconfirm_out.surfaces[0].elevation_shadow,
            OverlayElevationTier::Flyout.shadow_radius()
        );

        let tip_desc = crate::teaching_tip::TeachingTipDesc::new(
            Rect::new(40.0, 40.0, 280.0, 120.0),
            "Tip",
            "Body",
        );
        let tip_widget_out = crate::teaching_tip::emit_teaching_tip(
            9,
            &tip_desc,
            crate::ControlState::default(),
            &mut [],
        );
        assert_eq!(
            tip_widget_out.surfaces[0].elevation_shadow,
            OverlayElevationTier::Flyout.shadow_radius()
        );

        let tour_desc = crate::tour::TourDesc::new(vp, anchor, "Step 1");
        let tour_out = crate::tour::emit_tour(10, &tour_desc, crate::ControlState::default(), &[]);
        assert_eq!(
            tour_out.surfaces[0].elevation_shadow,
            OverlayElevationTier::Flyout.shadow_radius()
        );

        let palette_desc =
            crate::command_palette::CommandPaletteDesc::new(Rect::new(300.0, 80.0, 560.0, 320.0));
        let palette_state = crate::command_palette::CommandPaletteState::new(Vec::new());
        let palette_out = crate::command_palette::emit_command_palette(
            &palette_desc,
            &palette_state,
            crate::command_palette::CommandPaletteTokens::standard(),
        );
        assert_eq!(
            palette_out.surfaces[0].elevation_shadow,
            OverlayElevationTier::Flyout.shadow_radius()
        );

        let modal_out = crate::modal::emit_modal(
            11,
            vp,
            &crate::modal::ModalDesc::new(Rect::new(360.0, 180.0, 440.0, 260.0)),
            unbound_input::ScopeId::from_raw(11),
            crate::ControlState::default(),
        );
        assert_eq!(
            modal_out.output.surfaces[0].role,
            crate::SurfaceRole::Dialog
        );
        assert_eq!(
            modal_out.output.surfaces[0].elevation_shadow,
            OverlayElevationTier::Modal.shadow_radius()
        );

        let alert_out = crate::alert_dialog::emit_alert_dialog(
            12,
            vp,
            &crate::alert_dialog::AlertDialogDesc::new(
                Rect::new(380.0, 200.0, 400.0, 180.0),
                "Confirm",
            ),
            &[],
            crate::ControlState::default(),
        );
        let alert_chrome = alert_out.output.overlays[0]
            .surface_chrome
            .expect("alert dialog chrome");
        assert_eq!(alert_chrome.role, crate::SurfaceRole::Dialog);
        assert_eq!(
            alert_chrome.elevation_shadow,
            OverlayElevationTier::Modal.shadow_radius()
        );

        let drawer_out = crate::drawer::emit_drawer(
            13,
            &crate::drawer::DrawerDesc::new(vp, crate::drawer::DrawerSide::Right, 320.0),
            &crate::drawer::DrawerState::new(true),
            unbound_input::ScopeId::from_raw(13),
            &[],
            crate::ControlState::default(),
        );
        assert_eq!(
            drawer_out.output.surfaces[0].role,
            crate::SurfaceRole::Overlay
        );
        assert_eq!(
            drawer_out.output.surfaces[0].elevation_shadow,
            OverlayElevationTier::Modal.shadow_radius()
        );
    }

    #[test]
    fn overlay_anchor_and_layer_tier_contract() {
        let bounds = Rect::new(10.0, 20.0, 120.0, 80.0);
        let self_pop = OverlayEntry::popover(100, OverlayAnchor::SelfKey, bounds);
        assert_eq!(self_pop.geometry_anchor, None);
        assert_eq!(self_pop.lifecycle_anchor, None);
        assert!(self_pop.blur_on_dismiss);
        assert_eq!(self_pop.layer_tier(), LayerTier::TransientPopup);

        let mounted = MountedKey::from_raw(42);
        let anchored = OverlayEntry::popover(101, OverlayAnchor::Mounted(mounted), bounds)
            .with_blur_on_dismiss(false);
        assert_eq!(anchored.geometry_anchor, Some(42));
        assert_eq!(anchored.lifecycle_anchor, Some(42));
        assert!(!anchored.blur_on_dismiss);
        assert_eq!(
            OverlayEntry::modal(200, bounds, ScopeId::from_raw(200)).layer_tier(),
            LayerTier::ModalStack
        );
        assert_eq!(
            OverlayEntry::window_overlay(201, bounds).layer_tier(),
            LayerTier::GlobalIsland
        );
        assert_eq!(
            OverlayEntry::toast(202, bounds).layer_tier(),
            LayerTier::GlobalNotice
        );
        assert_eq!(
            OverlayEntry::tooltip(203, 42, bounds).layer_tier(),
            LayerTier::TopMost
        );
    }
}
