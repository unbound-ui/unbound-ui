#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_abi::NodeCursorIcon;
use unbound_input::CursorKind;
use unbound_math::{Rect, Vec2};
use unbound_widgets::Placement;

use crate::mix_key;
use crate::persistence::AxisDesiredSize;
use crate::ui_state_scope::{PopupSizeStore, UiStateScope};

pub const DEFAULT_RESIZE_EDGE_THICKNESS_DP: f32 = 6.0;

pub const DEFAULT_RESIZE_CORNER_SIZE_DP: f32 = 12.0;

pub const DEFAULT_RESIZABLE_MIN_SIZE: Vec2 = Vec2::new(200.0, 120.0);

pub const DEFAULT_RESIZABLE_BREATHING_ROOM: Vec2 = Vec2::new(64.0, 48.0);

const RESIZE_HANDLE_KEY_SALT: u64 = 0x5253_5A48_0000_0000;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ResizeHandle {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl ResizeHandle {
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
        Self::Top,
        Self::Bottom,
        Self::Left,
        Self::Right,
    ];

    #[must_use]
    pub const fn bit(self) -> u8 {
        match self {
            Self::Top => 1 << 0,
            Self::Bottom => 1 << 1,
            Self::Left => 1 << 2,
            Self::Right => 1 << 3,
            Self::TopLeft => 1 << 4,
            Self::TopRight => 1 << 5,
            Self::BottomLeft => 1 << 6,
            Self::BottomRight => 1 << 7,
        }
    }

    #[must_use]
    pub const fn discriminant_u64(self) -> u64 {
        match self {
            Self::Top => 1,
            Self::Bottom => 2,
            Self::Left => 3,
            Self::Right => 4,
            Self::TopLeft => 5,
            Self::TopRight => 6,
            Self::BottomLeft => 7,
            Self::BottomRight => 8,
        }
    }

    #[must_use]
    pub const fn is_corner(self) -> bool {
        matches!(
            self,
            Self::TopLeft | Self::TopRight | Self::BottomLeft | Self::BottomRight
        )
    }

    #[must_use]
    pub const fn horizontal_sign(self) -> f32 {
        match self {
            Self::Left | Self::TopLeft | Self::BottomLeft => -1.0,
            Self::Right | Self::TopRight | Self::BottomRight => 1.0,
            Self::Top | Self::Bottom => 0.0,
        }
    }

    #[must_use]
    pub const fn vertical_sign(self) -> f32 {
        match self {
            Self::Top | Self::TopLeft | Self::TopRight => -1.0,
            Self::Bottom | Self::BottomLeft | Self::BottomRight => 1.0,
            Self::Left | Self::Right => 0.0,
        }
    }

    #[must_use]
    pub const fn affects_width(self) -> bool {
        !matches!(self, Self::Top | Self::Bottom)
    }

    #[must_use]
    pub const fn affects_height(self) -> bool {
        !matches!(self, Self::Left | Self::Right)
    }

    #[must_use]
    pub const fn cursor(self) -> CursorKind {
        match self {
            Self::Top | Self::Bottom => CursorKind::ResizeNorthSouth,
            Self::Left | Self::Right => CursorKind::ResizeEastWest,
            Self::TopLeft | Self::BottomRight => CursorKind::ResizeNorthWestSouthEast,
            Self::TopRight | Self::BottomLeft => CursorKind::ResizeNorthEastSouthWest,
        }
    }

    #[must_use]
    pub const fn node_cursor(self) -> NodeCursorIcon {
        match self {
            Self::Top | Self::Bottom => NodeCursorIcon::NsResize,
            Self::Left | Self::Right => NodeCursorIcon::EwResize,
            Self::TopLeft | Self::BottomRight => NodeCursorIcon::NwseResize,
            Self::TopRight | Self::BottomLeft => NodeCursorIcon::NeswResize,
        }
    }

    #[must_use]
    pub const fn handle_node_key(self, popup_key: u64) -> u64 {
        mix_key(popup_key, RESIZE_HANDLE_KEY_SALT | self.discriminant_u64())
    }

    #[must_use]
    pub const fn decode_handle_node_key(popup_key: u64, node_key: u64) -> Option<Self> {
        let mut idx = 0;
        while idx < Self::ALL.len() {
            let candidate = Self::ALL[idx];
            if candidate.handle_node_key(popup_key) == node_key {
                return Some(candidate);
            }
            idx += 1;
        }
        None
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResizeEdges {
    #[default]
    AutoFromPlacement,
    Mask(u8),
}

impl ResizeEdges {
    pub const NONE: Self = Self::Mask(0);
    pub const TOP: Self = Self::Mask(ResizeHandle::Top.bit());
    pub const BOTTOM: Self = Self::Mask(ResizeHandle::Bottom.bit());
    pub const LEFT: Self = Self::Mask(ResizeHandle::Left.bit());
    pub const RIGHT: Self = Self::Mask(ResizeHandle::Right.bit());
    pub const TOP_LEFT: Self = Self::Mask(ResizeHandle::TopLeft.bit());
    pub const TOP_RIGHT: Self = Self::Mask(ResizeHandle::TopRight.bit());
    pub const BOTTOM_LEFT: Self = Self::Mask(ResizeHandle::BottomLeft.bit());
    pub const BOTTOM_RIGHT: Self = Self::Mask(ResizeHandle::BottomRight.bit());
    pub const ALL: Self = Self::Mask(0xFF);

    #[must_use]
    pub const fn from_mask(bits: u8) -> Self {
        Self::Mask(bits)
    }

    #[must_use]
    pub fn from_handles(handles: &[ResizeHandle]) -> Self {
        let mut bits = 0u8;
        for &handle in handles {
            bits |= handle.bit();
        }
        Self::Mask(bits)
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        match (self, other) {
            (Self::Mask(a), Self::Mask(b)) => Self::Mask(a | b),
            (Self::AutoFromPlacement, Self::Mask(b)) => Self::Mask(b),
            (Self::Mask(a), Self::AutoFromPlacement) => Self::Mask(a),
            (Self::AutoFromPlacement, Self::AutoFromPlacement) => Self::AutoFromPlacement,
        }
    }

    #[must_use]
    pub const fn with_handle(self, handle: ResizeHandle) -> Self {
        match self {
            Self::Mask(bits) => Self::Mask(bits | handle.bit()),
            Self::AutoFromPlacement => Self::Mask(handle.bit()),
        }
    }

    #[must_use]
    pub const fn contains(self, handle: ResizeHandle) -> bool {
        match self {
            Self::Mask(bits) => (bits & handle.bit()) != 0,
            Self::AutoFromPlacement => false,
        }
    }

    #[must_use]
    pub const fn anchored_free_mask(placement: Placement) -> u8 {
        match placement {
            Placement::TopEnd => {
                ResizeHandle::Left.bit() | ResizeHandle::Top.bit() | ResizeHandle::TopLeft.bit()
            }
            Placement::TopStart => {
                ResizeHandle::Right.bit() | ResizeHandle::Top.bit() | ResizeHandle::TopRight.bit()
            }
            Placement::Top => {
                ResizeHandle::Top.bit()
                    | ResizeHandle::Left.bit()
                    | ResizeHandle::Right.bit()
                    | ResizeHandle::TopLeft.bit()
                    | ResizeHandle::TopRight.bit()
            }
            Placement::BottomStart => {
                ResizeHandle::Right.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::BottomRight.bit()
            }
            Placement::BottomEnd => {
                ResizeHandle::Left.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::BottomLeft.bit()
            }
            Placement::Bottom => {
                ResizeHandle::Bottom.bit()
                    | ResizeHandle::Left.bit()
                    | ResizeHandle::Right.bit()
                    | ResizeHandle::BottomLeft.bit()
                    | ResizeHandle::BottomRight.bit()
            }
            Placement::LeftStart => {
                ResizeHandle::Left.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::BottomLeft.bit()
            }
            Placement::LeftEnd => {
                ResizeHandle::Left.bit() | ResizeHandle::Top.bit() | ResizeHandle::TopLeft.bit()
            }
            Placement::Left => {
                ResizeHandle::Left.bit()
                    | ResizeHandle::Top.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::TopLeft.bit()
                    | ResizeHandle::BottomLeft.bit()
            }
            Placement::RightStart => {
                ResizeHandle::Right.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::BottomRight.bit()
            }
            Placement::RightEnd => {
                ResizeHandle::Right.bit() | ResizeHandle::Top.bit() | ResizeHandle::TopRight.bit()
            }
            Placement::Right => {
                ResizeHandle::Right.bit()
                    | ResizeHandle::Top.bit()
                    | ResizeHandle::Bottom.bit()
                    | ResizeHandle::TopRight.bit()
                    | ResizeHandle::BottomRight.bit()
            }
        }
    }

    #[must_use]
    pub const fn resolve_mask_for_anchored(self, placement: Placement) -> u8 {
        match self {
            Self::AutoFromPlacement => Self::anchored_free_mask(placement),
            Self::Mask(bits) => bits,
        }
    }

    #[must_use]
    pub const fn resolve_mask_for_floating(self) -> u8 {
        match self {
            Self::AutoFromPlacement => 0xFF,
            Self::Mask(bits) => bits,
        }
    }

    #[must_use]
    pub const fn resolve_mask_for_centered_modal(self) -> u8 {
        match self {
            Self::AutoFromPlacement => 0xFF,
            Self::Mask(bits) => bits,
        }
    }

    #[must_use]
    pub fn handles_from_mask(mask: u8) -> Vec<ResizeHandle> {
        ResizeHandle::ALL
            .into_iter()
            .filter(|handle| (mask & handle.bit()) != 0)
            .collect()
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResizeBehaviorMode {
    #[default]
    SingleEdge,
    SymmetricCenter,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PopupMaxSizePolicy {
    ContentFit { breathing_room: Vec2 },
    SafeArea,
    Fixed(Vec2),
}

impl Default for PopupMaxSizePolicy {
    fn default() -> Self {
        Self::ContentFit {
            breathing_room: DEFAULT_RESIZABLE_BREATHING_ROOM,
        }
    }
}

impl PopupMaxSizePolicy {
    #[must_use]
    pub fn resolve_max(self, content_fit: Vec2, safe_area_max: Vec2) -> Vec2 {
        let safe_w = sanitize_upper_limit(safe_area_max.x);
        let safe_h = sanitize_upper_limit(safe_area_max.y);
        let policy_max = match self {
            Self::ContentFit { breathing_room } => {
                let bw = if breathing_room.x.is_finite() {
                    breathing_room.x.max(0.0)
                } else {
                    0.0
                };
                let bh = if breathing_room.y.is_finite() {
                    breathing_room.y.max(0.0)
                } else {
                    0.0
                };
                let cw = if content_fit.x.is_finite() && content_fit.x > 0.0 {
                    content_fit.x + bw
                } else {
                    safe_w
                };
                let ch = if content_fit.y.is_finite() && content_fit.y > 0.0 {
                    content_fit.y + bh
                } else {
                    safe_h
                };
                Vec2::new(cw, ch)
            }
            Self::SafeArea => Vec2::new(safe_w, safe_h),
            Self::Fixed(limit) => {
                Vec2::new(sanitize_upper_limit(limit.x), sanitize_upper_limit(limit.y))
            }
        };
        Vec2::new(
            policy_max.x.min(safe_w).max(1.0),
            policy_max.y.min(safe_h).max(1.0),
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ResolvedResizeBounds {
    pub min: Vec2,
    pub max: Vec2,
    pub default_size: Vec2,
}

impl ResolvedResizeBounds {
    #[must_use]
    pub fn resolve(
        spec: &ResizableSpec,
        content_fit: Vec2,
        default_rendered_size: Vec2,
        safe_area_max: Vec2,
    ) -> Self {
        let effective_max = spec.max_size_policy.resolve_max(content_fit, safe_area_max);
        let spec_min_w = sanitize_min_extent(spec.min_size.x);
        let spec_min_h = sanitize_min_extent(spec.min_size.y);
        let default_w = if default_rendered_size.x.is_finite() && default_rendered_size.x > 0.0 {
            default_rendered_size.x.max(1.0).min(effective_max.x)
        } else {
            spec_min_w.min(effective_max.x)
        };
        let default_h = if default_rendered_size.y.is_finite() && default_rendered_size.y > 0.0 {
            default_rendered_size.y.max(1.0).min(effective_max.y)
        } else {
            spec_min_h.min(effective_max.y)
        };
        let effective_min = Vec2::new(
            spec_min_w.min(default_w).min(effective_max.x).max(1.0),
            spec_min_h.min(default_h).min(effective_max.y).max(1.0),
        );
        Self {
            min: effective_min,
            max: effective_max,
            default_size: Vec2::new(default_w, default_h),
        }
    }

    #[must_use]
    pub fn from_viewport(
        spec: &ResizableSpec,
        default_size: Vec2,
        viewport_size: Vec2,
        safe_margin: f32,
    ) -> Self {
        let margin = if safe_margin.is_finite() {
            safe_margin.max(0.0)
        } else {
            0.0
        };
        let safe_w = if viewport_size.x.is_finite() && viewport_size.x > 0.0 {
            (viewport_size.x - margin * 2.0).max(1.0)
        } else {
            f32::INFINITY
        };
        let safe_h = if viewport_size.y.is_finite() && viewport_size.y > 0.0 {
            (viewport_size.y - margin * 2.0).max(1.0)
        } else {
            f32::INFINITY
        };
        Self::resolve(spec, default_size, default_size, Vec2::new(safe_w, safe_h))
    }

    #[must_use]
    pub fn clamp_size(&self, size: Vec2) -> Vec2 {
        let min_w = sanitize_min_extent(self.min.x);
        let min_h = sanitize_min_extent(self.min.y);
        let max_w = sanitize_max_extent(self.max.x, min_w);
        let max_h = sanitize_max_extent(self.max.y, min_h);
        let w = if size.x.is_finite() {
            size.x.clamp(min_w, max_w)
        } else {
            self.default_size.x.clamp(min_w, max_w)
        };
        let h = if size.y.is_finite() {
            size.y.clamp(min_h, max_h)
        } else {
            self.default_size.y.clamp(min_h, max_h)
        };
        Vec2::new(w, h)
    }

    #[must_use]
    pub fn clamp_axis_desired(&self, desired: AxisDesiredSize) -> AxisDesiredSize {
        let min_w = sanitize_min_extent(self.min.x);
        let min_h = sanitize_min_extent(self.min.y);
        let max_w = sanitize_max_extent(self.max.x, min_w);
        let max_h = sanitize_max_extent(self.max.y, min_h);
        AxisDesiredSize {
            width: desired
                .width
                .filter(|w| w.is_finite() && *w > 0.0)
                .map(|w| w.clamp(min_w, max_w)),
            height: desired
                .height
                .filter(|h| h.is_finite() && *h > 0.0)
                .map(|h| h.clamp(min_h, max_h)),
        }
    }

    #[must_use]
    pub fn resolve_effective_size(&self, desired: AxisDesiredSize) -> Vec2 {
        let merged = desired.resolve_with_fallback(self.default_size);
        self.clamp_size(merged)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResizableSpec {
    pub scope: UiStateScope,
    pub edges: ResizeEdges,
    pub min_size: Vec2,
    pub max_size_policy: PopupMaxSizePolicy,
    pub double_click_reset: bool,
}

impl ResizableSpec {
    #[must_use]
    pub const fn new(scope: UiStateScope) -> Self {
        Self {
            scope,
            edges: ResizeEdges::AutoFromPlacement,
            min_size: DEFAULT_RESIZABLE_MIN_SIZE,
            max_size_policy: PopupMaxSizePolicy::ContentFit {
                breathing_room: DEFAULT_RESIZABLE_BREATHING_ROOM,
            },
            double_click_reset: true,
        }
    }

    #[must_use]
    pub const fn with_edges(mut self, edges: ResizeEdges) -> Self {
        self.edges = edges;
        self
    }

    #[must_use]
    pub const fn with_min_size(mut self, min_size: Vec2) -> Self {
        self.min_size = min_size;
        self
    }

    #[must_use]
    pub const fn with_max_size_policy(mut self, policy: PopupMaxSizePolicy) -> Self {
        self.max_size_policy = policy;
        self
    }

    #[must_use]
    pub const fn with_breathing_room(mut self, breathing_room: Vec2) -> Self {
        self.max_size_policy = PopupMaxSizePolicy::ContentFit { breathing_room };
        self
    }

    #[must_use]
    pub const fn with_double_click_reset(mut self, enabled: bool) -> Self {
        self.double_click_reset = enabled;
        self
    }

    #[must_use]
    pub fn resolve_bounds(
        &self,
        content_fit: Vec2,
        default_rendered_size: Vec2,
        safe_area_max: Vec2,
    ) -> ResolvedResizeBounds {
        ResolvedResizeBounds::resolve(self, content_fit, default_rendered_size, safe_area_max)
    }

    #[must_use]
    pub fn resolve_effective_size(
        &self,
        desired: AxisDesiredSize,
        bounds: ResolvedResizeBounds,
    ) -> AxisDesiredSize {
        bounds.clamp_axis_desired(desired)
    }
}

#[must_use]
pub fn compute_resized_size(
    start_size: Vec2,
    handle: ResizeHandle,
    pointer_delta: Vec2,
    mode: ResizeBehaviorMode,
    min_size: Vec2,
    max_size: Vec2,
) -> Vec2 {
    let safe_start = Vec2::new(
        if start_size.x.is_finite() {
            start_size.x.max(1.0)
        } else {
            DEFAULT_RESIZABLE_MIN_SIZE.x
        },
        if start_size.y.is_finite() {
            start_size.y.max(1.0)
        } else {
            DEFAULT_RESIZABLE_MIN_SIZE.y
        },
    );
    let dx = if pointer_delta.x.is_finite() {
        pointer_delta.x
    } else {
        0.0
    };
    let dy = if pointer_delta.y.is_finite() {
        pointer_delta.y
    } else {
        0.0
    };
    let factor = match mode {
        ResizeBehaviorMode::SingleEdge => 1.0,
        ResizeBehaviorMode::SymmetricCenter => 2.0,
    };
    let raw_w = safe_start.x + handle.horizontal_sign() * dx * factor;
    let raw_h = safe_start.y + handle.vertical_sign() * dy * factor;

    let min_w = sanitize_min_extent(min_size.x);
    let min_h = sanitize_min_extent(min_size.y);
    let max_w = sanitize_max_extent(max_size.x, min_w);
    let max_h = sanitize_max_extent(max_size.y, min_h);

    Vec2::new(raw_w.clamp(min_w, max_w), raw_h.clamp(min_h, max_h))
}

#[must_use]
pub fn compute_handle_rects(
    popup_rect: Rect,
    mask: u8,
    edge_thickness: f32,
    corner_size: f32,
) -> Vec<(ResizeHandle, Rect)> {
    let w = popup_rect.width().max(0.0);
    let h = popup_rect.height().max(0.0);
    if w <= 0.0 || h <= 0.0 || mask == 0 {
        return Vec::new();
    }

    let edge_t = edge_thickness.max(1.0).min(w * 0.5).min(h * 0.5);
    let corner_w = corner_size.max(edge_t).min(w * 0.5);
    let corner_h = corner_size.max(edge_t).min(h * 0.5);
    let x0 = popup_rect.origin.x;
    let y0 = popup_rect.origin.y;
    let x1 = x0 + w;
    let y1 = y0 + h;

    let mut rects = Vec::new();
    for handle in ResizeEdges::handles_from_mask(mask) {
        let rect = match handle {
            ResizeHandle::TopLeft => Rect::new(x0, y0, corner_w, corner_h),
            ResizeHandle::TopRight => Rect::new(x1 - corner_w, y0, corner_w, corner_h),
            ResizeHandle::BottomLeft => Rect::new(x0, y1 - corner_h, corner_w, corner_h),
            ResizeHandle::BottomRight => {
                Rect::new(x1 - corner_w, y1 - corner_h, corner_w, corner_h)
            }
            ResizeHandle::Top => {
                let left_inset = if (mask & ResizeHandle::TopLeft.bit()) != 0 {
                    corner_w
                } else {
                    0.0
                };
                let right_inset = if (mask & ResizeHandle::TopRight.bit()) != 0 {
                    corner_w
                } else {
                    0.0
                };
                Rect::new(
                    x0 + left_inset,
                    y0,
                    (w - left_inset - right_inset).max(0.0),
                    edge_t,
                )
            }
            ResizeHandle::Bottom => {
                let left_inset = if (mask & ResizeHandle::BottomLeft.bit()) != 0 {
                    corner_w
                } else {
                    0.0
                };
                let right_inset = if (mask & ResizeHandle::BottomRight.bit()) != 0 {
                    corner_w
                } else {
                    0.0
                };
                Rect::new(
                    x0 + left_inset,
                    y1 - edge_t,
                    (w - left_inset - right_inset).max(0.0),
                    edge_t,
                )
            }
            ResizeHandle::Left => {
                let top_inset = if (mask & ResizeHandle::TopLeft.bit()) != 0 {
                    corner_h
                } else {
                    0.0
                };
                let bottom_inset = if (mask & ResizeHandle::BottomLeft.bit()) != 0 {
                    corner_h
                } else {
                    0.0
                };
                Rect::new(
                    x0,
                    y0 + top_inset,
                    edge_t,
                    (h - top_inset - bottom_inset).max(0.0),
                )
            }
            ResizeHandle::Right => {
                let top_inset = if (mask & ResizeHandle::TopRight.bit()) != 0 {
                    corner_h
                } else {
                    0.0
                };
                let bottom_inset = if (mask & ResizeHandle::BottomRight.bit()) != 0 {
                    corner_h
                } else {
                    0.0
                };
                Rect::new(
                    x1 - edge_t,
                    y0 + top_inset,
                    edge_t,
                    (h - top_inset - bottom_inset).max(0.0),
                )
            }
        };
        if rect.width() > 0.0 && rect.height() > 0.0 {
            rects.push((handle, rect));
        }
    }
    rects
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActivePopupResizeDrag {
    pub popup_key: u64,
    pub scope: UiStateScope,
    pub handle: ResizeHandle,
    pub mode: ResizeBehaviorMode,
    pub start_pointer: Vec2,
    pub start_size: Vec2,
    pub preview_size: Vec2,
    pub bounds: ResolvedResizeBounds,
}

impl ActivePopupResizeDrag {
    #[must_use]
    pub const fn preview_axes(&self) -> AxisDesiredSize {
        AxisDesiredSize {
            width: if self.handle.affects_width() {
                Some(self.preview_size.x)
            } else {
                None
            },
            height: if self.handle.affects_height() {
                Some(self.preview_size.y)
            } else {
                None
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PopupResizeCommit {
    pub popup_key: u64,
    pub scope: UiStateScope,
    pub committed_size: AxisDesiredSize,
    pub marked_persistent_dirty: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PopupResizeReset {
    pub popup_key: u64,
    pub scope: UiStateScope,
    pub removed_existing: bool,
    pub marked_persistent_dirty: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopupResizeSession {
    active: Option<ActivePopupResizeDrag>,
}

impl PopupResizeSession {
    #[must_use]
    pub const fn new() -> Self {
        Self { active: None }
    }

    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.active.is_some()
    }

    #[must_use]
    pub const fn is_dragging_popup(&self, popup_key: u64) -> bool {
        match &self.active {
            Some(drag) => drag.popup_key == popup_key,
            None => false,
        }
    }

    #[must_use]
    pub const fn active(&self) -> Option<&ActivePopupResizeDrag> {
        self.active.as_ref()
    }

    #[must_use]
    pub const fn active_cursor(&self) -> Option<CursorKind> {
        match &self.active {
            Some(drag) => Some(drag.handle.cursor()),
            None => None,
        }
    }

    #[must_use]
    pub const fn suppresses_native_popup_sync(&self) -> bool {
        self.active.is_some()
    }

    #[must_use]
    pub const fn preview_size_for(&self, popup_key: u64) -> Option<Vec2> {
        match &self.active {
            Some(drag) if drag.popup_key == popup_key => Some(drag.preview_size),
            _ => None,
        }
    }

    #[must_use]
    pub const fn preview_axes_for(&self, popup_key: u64) -> Option<AxisDesiredSize> {
        match &self.active {
            Some(drag) if drag.popup_key == popup_key => Some(drag.preview_axes()),
            _ => None,
        }
    }

    pub fn update_bounds(&mut self, popup_key: u64, bounds: ResolvedResizeBounds) {
        if let Some(drag) = self.active.as_mut()
            && drag.popup_key == popup_key
        {
            drag.bounds = bounds;
        }
    }

    #[expect(clippy::too_many_arguments)]
    pub fn begin_drag(
        &mut self,
        popup_key: u64,
        spec: &ResizableSpec,
        handle: ResizeHandle,
        mode: ResizeBehaviorMode,
        start_pointer: Vec2,
        start_size: Vec2,
        bounds: ResolvedResizeBounds,
    ) -> CursorKind {
        let safe_start = Vec2::new(
            if start_size.x.is_finite() && start_size.x > 0.0 {
                start_size.x.max(1.0)
            } else {
                sanitize_min_extent(bounds.default_size.x)
            },
            if start_size.y.is_finite() && start_size.y > 0.0 {
                start_size.y.max(1.0)
            } else {
                sanitize_min_extent(bounds.default_size.y)
            },
        );
        let min_w = sanitize_min_extent(bounds.min.x).min(safe_start.x);
        let min_h = sanitize_min_extent(bounds.min.y).min(safe_start.y);
        let max_w = sanitize_max_extent(bounds.max.x, min_w);
        let max_h = sanitize_max_extent(bounds.max.y, min_h);
        let effective_bounds = ResolvedResizeBounds {
            min: Vec2::new(min_w, min_h),
            max: Vec2::new(max_w, max_h),
            default_size: bounds.default_size,
        };
        let cursor = handle.cursor();
        self.active = Some(ActivePopupResizeDrag {
            popup_key,
            scope: spec.scope.clone(),
            handle,
            mode,
            start_pointer,
            start_size: safe_start,
            preview_size: safe_start,
            bounds: effective_bounds,
        });
        cursor
    }

    pub fn drag_to_preview(&mut self, current_pointer: Vec2) -> Option<Vec2> {
        let drag = self.active.as_mut()?;
        let delta = current_pointer - drag.start_pointer;
        let resized = compute_resized_size(
            drag.start_size,
            drag.handle,
            delta,
            drag.mode,
            drag.bounds.min,
            drag.bounds.max,
        );
        let next_size = Vec2::new(
            if drag.handle.affects_width() {
                resized.x
            } else {
                drag.start_size.x
            },
            if drag.handle.affects_height() {
                resized.y
            } else {
                drag.start_size.y
            },
        );
        drag.preview_size = next_size;
        Some(next_size)
    }

    pub fn commit_drag(&mut self, store: &mut PopupSizeStore) -> Option<PopupResizeCommit> {
        let drag = self.active.take()?;
        let existing = store
            .get(drag.popup_key, &drag.scope)
            .unwrap_or(AxisDesiredSize::NONE);
        let clamped_preview = drag.bounds.clamp_axis_desired(drag.preview_axes());
        let committed_size = existing.merge_with(clamped_preview);
        let rev_before = store.persistent_revision();
        let _ = store.set(drag.popup_key, &drag.scope, committed_size);
        let marked_persistent_dirty =
            drag.scope.is_persistent() && store.persistent_revision() > rev_before;
        Some(PopupResizeCommit {
            popup_key: drag.popup_key,
            scope: drag.scope,
            committed_size,
            marked_persistent_dirty,
        })
    }

    pub fn cancel_drag(&mut self) -> Option<ActivePopupResizeDrag> {
        self.active.take()
    }

    pub fn double_click_reset(
        &mut self,
        popup_key: u64,
        spec: &ResizableSpec,
        store: &mut PopupSizeStore,
    ) -> Option<PopupResizeReset> {
        if !spec.double_click_reset {
            return None;
        }
        if self.is_dragging_popup(popup_key) {
            self.active = None;
        }
        let rev_before = store.persistent_revision();
        let removed_existing = store.remove(popup_key, &spec.scope);
        let marked_persistent_dirty =
            spec.scope.is_persistent() && store.persistent_revision() > rev_before;
        Some(PopupResizeReset {
            popup_key,
            scope: spec.scope.clone(),
            removed_existing,
            marked_persistent_dirty,
        })
    }

    #[must_use]
    pub fn resolve_desired_size(
        &self,
        popup_key: u64,
        spec: &ResizableSpec,
        store: &PopupSizeStore,
    ) -> Option<AxisDesiredSize> {
        let stored = store.get(popup_key, &spec.scope);
        if let Some(preview_axes) = self.preview_axes_for(popup_key) {
            return stored
                .unwrap_or(AxisDesiredSize::NONE)
                .merge_with(preview_axes)
                .validated();
        }
        stored
    }
}

#[inline]
#[must_use]
fn sanitize_min_extent(value: f32) -> f32 {
    if value.is_finite() {
        value.max(1.0)
    } else {
        1.0
    }
}

#[inline]
#[must_use]
fn sanitize_max_extent(value: f32, min_extent: f32) -> f32 {
    if value.is_nan() {
        f32::INFINITY
    } else if value.is_infinite() {
        if value.is_sign_positive() {
            f32::INFINITY
        } else {
            min_extent
        }
    } else {
        value.max(min_extent)
    }
}

#[inline]
#[must_use]
fn sanitize_upper_limit(value: f32) -> f32 {
    if value.is_nan() {
        f32::INFINITY
    } else if value.is_infinite() {
        if value.is_sign_positive() {
            f32::INFINITY
        } else {
            1.0
        }
    } else {
        value.max(1.0)
    }
}
