#![forbid(unsafe_op_in_unsafe_fn)]

use std::fmt;
use std::sync::{Arc, Mutex};

use rustc_hash::FxHashMap;
use unbound_math::{Rect, Vec2};
use unbound_widgets::reorder::DropPlacement;
use unbound_widgets::{
    ChevronPlacement, ChevronVisibility, ContextMenuService, DragHandleVisibility,
    HeaderTrailingVisibility, MenuItem, PANEL_STACK_DEFAULT_FLEX_WEIGHT, PanelHeaderTitleStyle,
    PanelSizing, PanelStackDensity, PanelStackItem, PanelStackLabels, PanelStackMenuContext,
    PanelStackState, PanelStackVariant, REORDER_GHOST_BAR_HEIGHT, REORDER_INSERTION_LINE_HEIGHT,
    ScrollPersistence, stable_reorder_item_id,
};

use crate::persistence::PersistedPanelStackState;
use crate::ui_state_scope::{PanelStackStore, UiStateScope};
use crate::{ViewBuilder, mix_key};

pub const PANEL_STACK_EDGE_AUTOSCROLL_MARGIN_DP: f32 = 24.0;

pub const PANEL_STACK_SIDEBAR_GAP: f32 = 4.0;

pub(crate) const PANEL_STACK_SPLITTER_Z: u16 = 800;

pub(crate) const PANEL_STACK_SPLITTER_HIT_Z: u32 = 801;

const MASK_SCROLL: u64 = 0x5053_5F53_4352_0001;
const MASK_ITEM: u64 = 0x5053_5F49_5445_0002;
const MASK_HEADER_ROW: u64 = 0x5053_5F48_524F_0003;
const MASK_HEADER_MAIN: u64 = 0x5053_5F48_4D41_0004;
const MASK_HEADER_TRAILING: u64 = 0x5053_5F48_5452_0005;
const MASK_BODY_SLOT: u64 = 0x5053_5F42_534C_0006;
const MASK_BODY_INNER: u64 = 0x5053_5F42_494E_0007;
const MASK_CONTEXT_MENU: u64 = 0x5053_5F43_4D4E_0008;
const MASK_INSERTION_LINE: u64 = 0x5053_5F49_4E53_0009;
const MASK_GHOST_OVERLAY: u64 = 0x5053_5F47_4853_000A;
const MASK_LIVE_REGION: u64 = 0x5053_5F4C_4956_000B;
const MASK_SPLITTER: u64 = 0x5053_5F53_504C_000C;
const MASK_HEADER_CHEVRON: u64 = 0x5053_5F48_4348_000D;

#[must_use]
pub fn panel_stack_splitter_key(stack_key: u64, upper_id: &str, lower_id: &str) -> u64 {
    let pair = mix_key(
        stable_reorder_item_id(upper_id),
        stable_reorder_item_id(lower_id),
    );
    mix_key(mix_key(stack_key, MASK_SPLITTER), pair)
}

#[derive(Clone, Debug)]
pub enum PanelStackResizeOp {
    DragStart {
        upper_id: String,
        lower_id: String,
        pointer_y: f32,
    },
    DragMove {
        upper_id: String,
        lower_id: String,
        pointer_y: f32,
    },
    DragEnd {
        upper_id: String,
        lower_id: String,
        pointer_y: f32,
    },
    ResetPair {
        upper_id: String,
        lower_id: String,
    },
    Nudge {
        upper_id: String,
        lower_id: String,
        delta_y: f32,
    },
}

#[derive(Clone, Debug)]
pub struct PanelStackResizeDrag {
    pub upper_id: String,
    pub lower_id: String,
    pub start_pointer_y: f32,
    pub start_upper_height: f32,
    pub start_lower_height: f32,
    pub upper_min: f32,
    pub lower_min: f32,
    pub upper_max: Option<f32>,
    pub lower_max: Option<f32>,
    pub default_upper_weight: f32,
    pub default_lower_weight: f32,
}

#[must_use]
pub fn compute_effective_resize_min_bounds(
    pair_total: f32,
    upper_min: f32,
    lower_min: f32,
    overflow_policy: PanelStackOverflowPolicy,
) -> (f32, f32) {
    let safe_total = if pair_total.is_finite() && pair_total > 0.0 {
        pair_total
    } else {
        0.0
    };
    let safe_upper = if upper_min.is_finite() && upper_min >= 0.0 {
        upper_min
    } else {
        0.0
    };
    let safe_lower = if lower_min.is_finite() && lower_min >= 0.0 {
        lower_min
    } else {
        0.0
    };
    let min_sum = safe_upper + safe_lower;
    if safe_total <= 1e-4 {
        return (0.0, 0.0);
    }
    if min_sum <= safe_total {
        return (safe_upper, safe_lower);
    }
    match overflow_policy {
        PanelStackOverflowPolicy::ScrollOuter => (safe_upper, safe_lower),
        PanelStackOverflowPolicy::CompressToViewport => {
            let scale = (safe_total / min_sum).clamp(0.0, 1.0);
            let floor_upper = (safe_upper * scale * 0.5).clamp(0.0, safe_total * 0.45);
            let floor_lower = (safe_lower * scale * 0.5).clamp(0.0, safe_total * 0.45);
            (floor_upper, floor_lower)
        }
    }
}

#[must_use]
pub const fn panel_stack_scroll_key(stack_key: u64) -> u64 {
    mix_key(stack_key, MASK_SCROLL)
}

#[must_use]
pub fn panel_stack_item_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_ITEM),
        stable_reorder_item_id(panel_id),
    )
}

#[must_use]
pub fn panel_stack_header_row_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_HEADER_ROW),
        stable_reorder_item_id(panel_id),
    )
}

#[must_use]
pub fn panel_stack_header_main_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_HEADER_MAIN),
        stable_reorder_item_id(panel_id),
    )
}

#[must_use]
pub fn panel_stack_header_trailing_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_HEADER_TRAILING),
        stable_reorder_item_id(panel_id),
    )
}

#[must_use]
pub fn panel_stack_header_chevron_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_HEADER_CHEVRON),
        stable_reorder_item_id(panel_id),
    )
}

#[must_use]
pub fn panel_stack_body_slot_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_BODY_SLOT),
        stable_reorder_item_id(panel_id),
    )
}

#[must_use]
pub fn panel_stack_body_inner_key(stack_key: u64, panel_id: &str) -> u64 {
    mix_key(
        mix_key(stack_key, MASK_BODY_INNER),
        stable_reorder_item_id(panel_id),
    )
}

#[must_use]
pub const fn panel_stack_context_menu_key(stack_key: u64) -> u64 {
    mix_key(stack_key, MASK_CONTEXT_MENU)
}

#[must_use]
pub const fn panel_stack_insertion_line_key(stack_key: u64) -> u64 {
    mix_key(stack_key, MASK_INSERTION_LINE)
}

#[must_use]
pub const fn panel_stack_ghost_overlay_key(stack_key: u64) -> u64 {
    mix_key(stack_key, MASK_GHOST_OVERLAY)
}

#[must_use]
pub const fn panel_stack_live_region_key(stack_key: u64) -> u64 {
    mix_key(stack_key, MASK_LIVE_REGION)
}

pub type PanelStackContextMenuCallback =
    Arc<dyn Fn(&PanelStackMenuContext) -> Vec<MenuItem> + Send + Sync>;

pub type PanelStackHostMenuActionCallback = Arc<dyn Fn(&str, &str) + Send + Sync>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PanelStackOverflowPolicy {
    #[default]
    ScrollOuter,
    CompressToViewport,
}

#[derive(Clone)]
pub struct PanelStackConfig {
    pub scope: UiStateScope,
    pub scroll_persistence: ScrollPersistence,
    pub variant: PanelStackVariant,
    pub title_style: PanelHeaderTitleStyle,
    pub show_dividers: bool,
    pub density: PanelStackDensity,
    pub drag_handle_visibility: DragHandleVisibility,
    pub chevron_visibility: ChevronVisibility,
    pub chevron_placement: ChevronPlacement,
    pub header_trailing_visibility: HeaderTrailingVisibility,
    pub allow_reorder: bool,
    pub resizable_panels: bool,
    pub overflow_policy: PanelStackOverflowPolicy,
    pub labels: Option<PanelStackLabels>,
    pub on_context_menu_items: Option<PanelStackContextMenuCallback>,
    pub on_context_menu_action: Option<PanelStackHostMenuActionCallback>,
}

impl fmt::Debug for PanelStackConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PanelStackConfig")
            .field("scope", &self.scope)
            .field("scroll_persistence", &self.scroll_persistence)
            .field("variant", &self.variant)
            .field("title_style", &self.title_style)
            .field("show_dividers", &self.show_dividers)
            .field("density", &self.density)
            .field("drag_handle_visibility", &self.drag_handle_visibility)
            .field("chevron_visibility", &self.chevron_visibility)
            .field("chevron_placement", &self.chevron_placement)
            .field(
                "header_trailing_visibility",
                &self.header_trailing_visibility,
            )
            .field("allow_reorder", &self.allow_reorder)
            .field("resizable_panels", &self.resizable_panels)
            .field("overflow_policy", &self.overflow_policy)
            .field("labels", &self.labels)
            .field(
                "has_context_menu_hook",
                &self.on_context_menu_items.is_some(),
            )
            .field(
                "has_context_menu_action_cb",
                &self.on_context_menu_action.is_some(),
            )
            .finish()
    }
}

impl PanelStackConfig {
    #[must_use]
    pub fn new(scope: UiStateScope, scroll_persistence: ScrollPersistence) -> Self {
        Self {
            scope,
            scroll_persistence,
            variant: PanelStackVariant::Sidebar,
            title_style: PanelHeaderTitleStyle::Prominent,
            show_dividers: true,
            density: PanelStackDensity::Balanced,
            drag_handle_visibility: DragHandleVisibility::OnHover,
            chevron_visibility: ChevronVisibility::Always,
            chevron_placement: ChevronPlacement::Leading,
            header_trailing_visibility: HeaderTrailingVisibility::Always,
            allow_reorder: true,
            resizable_panels: false,
            overflow_policy: PanelStackOverflowPolicy::ScrollOuter,
            labels: None,
            on_context_menu_items: None,
            on_context_menu_action: None,
        }
    }

    #[must_use]
    pub const fn with_variant(mut self, variant: PanelStackVariant) -> Self {
        self.variant = variant;
        self
    }

    #[must_use]
    pub const fn with_title_style(mut self, style: PanelHeaderTitleStyle) -> Self {
        self.title_style = style;
        self
    }

    #[must_use]
    pub const fn with_dividers(mut self, show_dividers: bool) -> Self {
        self.show_dividers = show_dividers;
        self
    }

    #[must_use]
    pub const fn with_overflow_policy(mut self, overflow_policy: PanelStackOverflowPolicy) -> Self {
        self.overflow_policy = overflow_policy;
        self
    }

    #[must_use]
    pub const fn effective_panel_gap(&self) -> f32 {
        match self.variant {
            PanelStackVariant::Card => unbound_widgets::PANEL_STACK_CARD_GAP,
            PanelStackVariant::Sidebar => 0.0,
        }
    }

    #[must_use]
    pub const fn with_density(mut self, density: PanelStackDensity) -> Self {
        self.density = density;
        self
    }

    #[must_use]
    pub const fn with_drag_handle_visibility(
        mut self,
        drag_handle_visibility: DragHandleVisibility,
    ) -> Self {
        self.drag_handle_visibility = drag_handle_visibility;
        self
    }

    #[must_use]
    pub const fn with_chevron_visibility(mut self, chevron_visibility: ChevronVisibility) -> Self {
        self.chevron_visibility = chevron_visibility;
        self
    }

    #[must_use]
    pub const fn with_chevron_placement(mut self, chevron_placement: ChevronPlacement) -> Self {
        self.chevron_placement = chevron_placement;
        self
    }

    #[must_use]
    pub const fn with_header_trailing_visibility(
        mut self,
        header_trailing_visibility: HeaderTrailingVisibility,
    ) -> Self {
        self.header_trailing_visibility = header_trailing_visibility;
        self
    }

    #[must_use]
    pub const fn with_allow_reorder(mut self, allow_reorder: bool) -> Self {
        self.allow_reorder = allow_reorder;
        self
    }

    #[must_use]
    pub const fn with_resizable_panels(mut self, resizable_panels: bool) -> Self {
        self.resizable_panels = resizable_panels;
        self
    }

    #[must_use]
    pub fn with_labels(mut self, labels: PanelStackLabels) -> Self {
        self.labels = Some(labels);
        self
    }

    #[must_use]
    pub fn with_on_context_menu_items(
        mut self,
        hook: impl Fn(&PanelStackMenuContext) -> Vec<MenuItem> + Send + Sync + 'static,
    ) -> Self {
        self.on_context_menu_items = Some(Arc::new(hook));
        self
    }

    #[must_use]
    pub fn with_on_context_menu_action(
        mut self,
        cb: impl Fn(&str, &str) + Send + Sync + 'static,
    ) -> Self {
        self.on_context_menu_action = Some(Arc::new(cb));
        self
    }

    #[must_use]
    pub fn resolved_labels(&self) -> PanelStackLabels {
        self.labels
            .clone()
            .unwrap_or_else(PanelStackLabels::current)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelLayoutInput {
    pub id: String,
    pub sizing: PanelSizing,
    pub progress: f32,
    pub should_build_body: bool,
    pub measured_body_height: Option<f32>,
    pub max_body_height: Option<f32>,
    pub hide_header: bool,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PanelBodySlotHeight {
    Skipped,
    Auto {
        min_height: Option<f32>,
        max_height: Option<f32>,
    },
    Fixed {
        slot_height: f32,
        target_height: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelStackLayoutPlan {
    pub body_heights: Vec<PanelBodySlotHeight>,
    pub overflows_viewport: bool,
}

#[must_use]
pub fn compute_panel_stack_layout(
    viewport_height: f32,
    header_height: f32,
    gap: f32,
    panels: &[PanelLayoutInput],
) -> PanelStackLayoutPlan {
    compute_panel_stack_layout_with_policy(
        viewport_height,
        header_height,
        gap,
        PanelStackOverflowPolicy::ScrollOuter,
        panels,
    )
}

#[must_use]
pub fn compute_panel_stack_layout_with_policy(
    viewport_height: f32,
    header_height: f32,
    gap: f32,
    overflow_policy: PanelStackOverflowPolicy,
    panels: &[PanelLayoutInput],
) -> PanelStackLayoutPlan {
    let count = panels.len();
    if count == 0 {
        return PanelStackLayoutPlan {
            body_heights: Vec::new(),
            overflows_viewport: false,
        };
    }

    let safe_viewport = if viewport_height.is_finite() && viewport_height > 0.0 {
        viewport_height
    } else {
        0.0
    };
    let safe_header = header_height.max(0.0);
    let safe_gap = gap.max(0.0);
    let visible_header_count = panels.iter().filter(|p| !p.hide_header).count();
    let total_headers_and_gaps =
        safe_header * (visible_header_count as f32) + safe_gap * (count.saturating_sub(1) as f32);

    let mut fixed_body_sum = 0.0_f32;
    let mut flex_indices: Vec<(usize, f32, f32, Option<f32>, f32)> = Vec::new();

    for (idx, panel) in panels.iter().enumerate() {
        if !panel.should_build_body {
            continue;
        }
        let p = panel.progress.clamp(0.0, 1.0);
        match panel.sizing {
            PanelSizing::Intrinsic {
                min_height,
                max_height,
            } => {
                let est =
                    estimate_intrinsic_height(panel.measured_body_height, min_height, max_height);
                fixed_body_sum += est * p;
            }
            PanelSizing::Flex { weight, min_height } => {
                let w = if weight.is_finite() && weight > 0.0 {
                    weight
                } else {
                    PANEL_STACK_DEFAULT_FLEX_WEIGHT
                };
                let max_h = panel.max_body_height.filter(|h| h.is_finite() && *h >= 0.0);
                let raw_min = if min_height.is_finite() && min_height >= 0.0 {
                    min_height
                } else {
                    0.0
                };
                let eff_min = match max_h {
                    Some(cap) => raw_min.min(cap),
                    None => raw_min,
                };
                flex_indices.push((idx, w, eff_min, max_h, p));
            }
        }
    }

    let flex_min_sum: f32 = flex_indices
        .iter()
        .map(|&(_, _, min_h, _, p)| min_h * p)
        .sum();
    let total_min_required = total_headers_and_gaps + fixed_body_sum + flex_min_sum;
    let overflows_viewport = safe_viewport > 0.0 && total_min_required > safe_viewport + 0.5;

    let mut flex_resolved: Vec<Option<(f32, f32)>> = vec![None; count];
    if !flex_indices.is_empty() {
        if overflows_viewport && safe_viewport > 0.0 {
            match overflow_policy {
                PanelStackOverflowPolicy::ScrollOuter => {
                    for &(idx, _, min_h, _, p) in &flex_indices {
                        let safe_min = min_h.max(0.0);
                        flex_resolved[idx] = Some(((safe_min * p).max(0.0), safe_min));
                    }
                }
                PanelStackOverflowPolicy::CompressToViewport => {
                    let mut remaining =
                        (safe_viewport - total_headers_and_gaps - fixed_body_sum).max(0.0);
                    let mut unresolved = flex_indices.clone();
                    loop {
                        let weight_sum: f32 = unresolved.iter().map(|&(_, w, _, _, p)| w * p).sum();
                        if weight_sum <= f32::EPSILON || remaining <= 0.0 || unresolved.is_empty() {
                            for &(idx, _, _, _, _) in &unresolved {
                                flex_resolved[idx] = Some((0.0, 0.0));
                            }
                            break;
                        }
                        let mut clamped_any = false;
                        let mut next_unresolved = Vec::with_capacity(unresolved.len());
                        for &(idx, w, min_h, max_h, p) in &unresolved {
                            let share = (remaining * (w * p / weight_sum)).max(0.0);
                            if let Some(cap) = max_h {
                                let cap_h = cap * p;
                                if share > cap_h {
                                    flex_resolved[idx] = Some((cap_h.max(0.0), cap.max(0.0)));
                                    remaining = (remaining - cap_h).max(0.0);
                                    clamped_any = true;
                                    continue;
                                }
                            }
                            next_unresolved.push((idx, w, min_h, max_h, p));
                        }
                        if !clamped_any {
                            for &(idx, w, _, _, p) in &next_unresolved {
                                let share = (remaining * (w * p / weight_sum)).max(0.0);
                                let target_h = if p > 1e-4 { (share / p).max(0.0) } else { 0.0 };
                                flex_resolved[idx] = Some((share, target_h));
                            }
                            break;
                        }
                        unresolved = next_unresolved;
                    }
                }
            }
        } else if safe_viewport <= 0.0 {
            for &(idx, _, min_h, _, p) in &flex_indices {
                flex_resolved[idx] = Some(((min_h * p).max(0.0), min_h.max(0.0)));
            }
        } else {
            let flex_fill_factor = flex_indices
                .iter()
                .map(|&(_, _, _, _, p)| p)
                .sum::<f32>()
                .clamp(0.0, 1.0);
            let mut remaining = ((safe_viewport - total_headers_and_gaps - fixed_body_sum)
                .max(0.0))
                * flex_fill_factor;
            let mut unresolved = flex_indices.clone();

            loop {
                let weight_sum: f32 = unresolved.iter().map(|&(_, w, _, _, p)| w * p).sum();
                if weight_sum <= f32::EPSILON || unresolved.is_empty() {
                    for &(idx, _, min_h, _, p) in &unresolved {
                        flex_resolved[idx] = Some(((min_h * p).max(0.0), min_h.max(0.0)));
                    }
                    break;
                }
                let mut clamped_any = false;
                let mut next_unresolved = Vec::with_capacity(unresolved.len());
                for &(idx, w, min_h, max_h, p) in &unresolved {
                    let share = remaining * (w * p / weight_sum);
                    let floor_h = min_h * p;
                    if let Some(cap) = max_h {
                        let cap_h = cap * p;
                        if share > cap_h {
                            flex_resolved[idx] = Some((cap_h.max(0.0), cap.max(0.0)));
                            remaining = (remaining - cap_h).max(0.0);
                            clamped_any = true;
                            continue;
                        }
                    }
                    if share < floor_h {
                        flex_resolved[idx] = Some((floor_h.max(0.0), min_h.max(0.0)));
                        remaining = (remaining - floor_h).max(0.0);
                        clamped_any = true;
                    } else {
                        next_unresolved.push((idx, w, min_h, max_h, p));
                    }
                }
                if !clamped_any {
                    for &(idx, w, min_h, _, p) in &next_unresolved {
                        let share = remaining * (w * p / weight_sum);
                        let target_h = if p > 1e-4 {
                            (share / p).max(min_h)
                        } else {
                            min_h
                        };
                        flex_resolved[idx] = Some((share.max(0.0), target_h.max(0.0)));
                    }
                    break;
                }
                unresolved = next_unresolved;
            }
        }
    }

    let mut body_heights = Vec::with_capacity(count);
    for (idx, panel) in panels.iter().enumerate() {
        if !panel.should_build_body {
            body_heights.push(PanelBodySlotHeight::Skipped);
            continue;
        }
        let p = panel.progress.clamp(0.0, 1.0);
        match panel.sizing {
            PanelSizing::Intrinsic {
                min_height,
                max_height,
            } => {
                if p >= 1.0 - 1e-4 {
                    body_heights.push(PanelBodySlotHeight::Auto {
                        min_height,
                        max_height,
                    });
                } else {
                    let target_h = estimate_intrinsic_height(
                        panel.measured_body_height,
                        min_height,
                        max_height,
                    )
                    .max(1.0);
                    body_heights.push(PanelBodySlotHeight::Fixed {
                        slot_height: (target_h * p).max(0.0),
                        target_height: target_h,
                    });
                }
            }
            PanelSizing::Flex { min_height, .. } => {
                let (slot_h, target_h) = flex_resolved[idx].unwrap_or((min_height * p, min_height));
                body_heights.push(PanelBodySlotHeight::Fixed {
                    slot_height: slot_h,
                    target_height: target_h,
                });
            }
        }
    }

    PanelStackLayoutPlan {
        body_heights,
        overflows_viewport,
    }
}

fn estimate_intrinsic_height(
    measured: Option<f32>,
    min_height: Option<f32>,
    max_height: Option<f32>,
) -> f32 {
    let mut h = measured
        .filter(|v| v.is_finite() && *v > 0.0)
        .or_else(|| min_height.filter(|v| v.is_finite() && *v > 0.0))
        .unwrap_or(0.0);
    if let Some(min_h) = min_height.filter(|v| v.is_finite() && *v >= 0.0) {
        h = h.max(min_h);
    }
    if let Some(max_h) = max_height.filter(|v| v.is_finite() && *v >= 0.0) {
        h = h.min(max_h);
    }
    h
}

#[must_use]
pub fn compute_panel_stack_insertion_line_rect(
    stack_rect: Rect,
    target_rect: Rect,
    placement: DropPlacement,
) -> Rect {
    let y = match placement {
        DropPlacement::Before | DropPlacement::IntoGroup => {
            target_rect.origin.y - REORDER_INSERTION_LINE_HEIGHT * 0.5
        }
        DropPlacement::After => target_rect.max().y - REORDER_INSERTION_LINE_HEIGHT * 0.5,
    };
    Rect::new(
        stack_rect.origin.x,
        y.max(0.0),
        stack_rect.width().max(40.0),
        REORDER_INSERTION_LINE_HEIGHT,
    )
}

#[must_use]
pub fn compute_panel_stack_ghost_bar_rect(pointer: Vec2, stack_width: f32) -> Rect {
    let width = stack_width.clamp(160.0, 320.0);
    let height = REORDER_GHOST_BAR_HEIGHT;
    Rect::new(
        (pointer.x - width * 0.5).max(0.0),
        (pointer.y - height * 0.5).max(0.0),
        width,
        height,
    )
}

pub struct PanelStackRuntimeState {
    pub state: PanelStackState,
    pub scope: UiStateScope,
    pub allow_reorder: bool,
    pub resizable_panels: bool,
    pub density: PanelStackDensity,
    pub variant: PanelStackVariant,
    pub labels: PanelStackLabels,
    pub items: Vec<PanelStackItem>,
    pub scroll_key: u64,
    pub last_layout_viewport_height: f32,
    pub last_layout_stack_width: f32,
    pub context_menu: ContextMenuService,
    pub context_menu_owner_key: u64,
    pub context_menu_target_panel: Option<String>,
    pub on_context_menu_items: Option<PanelStackContextMenuCallback>,
    pub on_context_menu_action: Option<PanelStackHostMenuActionCallback>,
    pub last_measured_body_heights: FxHashMap<String, f32>,
    pub header_main_keys: FxHashMap<u64, String>,
    pub header_row_keys: FxHashMap<u64, String>,
    pub hidden_header_body_keys: FxHashMap<u64, String>,
    pub ordered_item_keys: Vec<(String, u64)>,
    pub pending_resize_ops: Arc<Mutex<Vec<PanelStackResizeOp>>>,
    pub active_resize_drag: Option<PanelStackResizeDrag>,
    hydrated_generation: Option<u64>,
    hydrated_scope: Option<UiStateScope>,
    pub pending_host_menu_action: Option<(String, String)>,
}

impl Default for PanelStackRuntimeState {
    fn default() -> Self {
        Self {
            state: PanelStackState::new(),
            scope: UiStateScope::Ephemeral,
            allow_reorder: true,
            resizable_panels: false,
            density: PanelStackDensity::Balanced,
            variant: PanelStackVariant::Sidebar,
            labels: PanelStackLabels::default(),
            items: Vec::new(),
            scroll_key: 0,
            last_layout_viewport_height: 0.0,
            last_layout_stack_width: 0.0,
            context_menu: ContextMenuService::new(),
            context_menu_owner_key: 0,
            context_menu_target_panel: None,
            on_context_menu_items: None,
            on_context_menu_action: None,
            last_measured_body_heights: FxHashMap::default(),
            header_main_keys: FxHashMap::default(),
            header_row_keys: FxHashMap::default(),
            hidden_header_body_keys: FxHashMap::default(),
            ordered_item_keys: Vec::new(),
            pending_resize_ops: Arc::new(Mutex::new(Vec::new())),
            active_resize_drag: None,
            hydrated_generation: None,
            hydrated_scope: None,
            pending_host_menu_action: None,
        }
    }
}

impl fmt::Debug for PanelStackRuntimeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PanelStackRuntimeState")
            .field("scope", &self.scope)
            .field("allow_reorder", &self.allow_reorder)
            .field("resizable_panels", &self.resizable_panels)
            .field("items_len", &self.items.len())
            .field("context_menu_open", &self.context_menu.is_open())
            .field("context_menu_target_panel", &self.context_menu_target_panel)
            .finish()
    }
}

impl PanelStackRuntimeState {
    pub fn ensure_hydrated(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        store: &PanelStackStore,
    ) {
        let persisted = store.get(widget_key, scope);
        self.ensure_hydrated_from(store.hydration_generation(), scope, persisted);
    }

    pub fn ensure_hydrated_from(
        &mut self,
        hydration_generation: u64,
        scope: &UiStateScope,
        persisted: Option<&PersistedPanelStackState>,
    ) {
        let needs_hydrate = self.hydrated_generation != Some(hydration_generation)
            || self.hydrated_scope.as_ref() != Some(scope);
        if !needs_hydrate {
            return;
        }
        if let Some(persisted) = persisted {
            self.state = PanelStackState::from_persisted_with_weights(
                persisted.order.clone(),
                persisted.expanded.clone(),
                persisted.exclusive_mode,
                &persisted.flex_weights,
            );
        }
        self.hydrated_generation = Some(hydration_generation);
        self.hydrated_scope = Some(scope.clone());
    }

    pub fn take_dirty_persisted(&mut self) -> Option<(UiStateScope, PersistedPanelStackState)> {
        if !self.state.is_dirty() {
            return None;
        }
        let snapshot = PersistedPanelStackState {
            order: self.state.order.clone(),
            expanded: self.state.expanded.clone(),
            flex_weights: unbound_widgets::sanitize_flex_weights(&self.state.flex_weights),
            exclusive_mode: self.state.exclusive_mode,
        };
        self.state.clear_dirty();
        Some((self.scope.clone(), snapshot))
    }

    pub fn sync_committed_to_store(
        &mut self,
        widget_key: u64,
        store: &mut PanelStackStore,
    ) -> bool {
        let Some((scope, snapshot)) = self.take_dirty_persisted() else {
            return false;
        };
        store.set(widget_key, &scope, snapshot)
    }

    #[must_use]
    pub fn is_any_animating(&self) -> bool {
        self.items.iter().any(|item| {
            if !item.collapsible {
                return false;
            }
            let target = if self.state.is_expanded(item) {
                1.0
            } else {
                0.0
            };
            (self.state.progress(item) - target).abs() > 0.005
        })
    }
}

pub(crate) type PanelSlotBuilder<'a> = Box<dyn FnOnce(&mut ViewBuilder<'_>) + 'a>;

pub(crate) struct PanelStackEntry<'a> {
    pub(crate) item: PanelStackItem,
    pub(crate) header_trailing: Option<PanelSlotBuilder<'a>>,
    pub(crate) body: PanelSlotBuilder<'a>,
}

pub struct PanelStackBuilder<'a> {
    pub(crate) entries: Vec<PanelStackEntry<'a>>,
}

impl<'a> PanelStackBuilder<'a> {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn panel(
        &mut self,
        item: PanelStackItem,
        body: impl FnOnce(&mut ViewBuilder<'_>) + 'a,
    ) -> &mut Self {
        self.entries.push(PanelStackEntry {
            item,
            header_trailing: None,
            body: Box::new(body),
        });
        self
    }

    pub fn panel_with_trailing(
        &mut self,
        item: PanelStackItem,
        header_trailing: impl FnOnce(&mut ViewBuilder<'_>) + 'a,
        body: impl FnOnce(&mut ViewBuilder<'_>) + 'a,
    ) -> &mut Self {
        self.entries.push(PanelStackEntry {
            item,
            header_trailing: Some(Box::new(header_trailing)),
            body: Box::new(body),
        });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_layout_fills_viewport_with_weighted_flex_without_overflow() {
        let panels = vec![
            PanelLayoutInput {
                id: "form".to_owned(),
                sizing: PanelSizing::intrinsic(),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: Some(100.0),
                max_body_height: None,
                hide_header: false,
            },
            PanelLayoutInput {
                id: "outline".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 80.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
            PanelLayoutInput {
                id: "inspector".to_owned(),
                sizing: PanelSizing::flex_weighted(2.0, 80.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
        ];
        let plan = compute_panel_stack_layout(600.0, 32.0, 0.0, &panels);
        assert!(!plan.overflows_viewport);
        assert_eq!(
            plan.body_heights[0],
            PanelBodySlotHeight::Auto {
                min_height: None,
                max_height: None,
            }
        );
        match (plan.body_heights[1], plan.body_heights[2]) {
            (
                PanelBodySlotHeight::Fixed {
                    slot_height: h1, ..
                },
                PanelBodySlotHeight::Fixed {
                    slot_height: h2, ..
                },
            ) => {
                assert!((h1 + h2 - 404.0).abs() < 0.1);
                assert!((h2 / h1 - 2.0).abs() < 0.01);
            }
            other => panic!("expected Fixed heights for flex panels, got {other:?}"),
        }
    }

    #[test]
    fn hybrid_layout_overflows_to_outer_scroll_and_respects_flex_min_heights() {
        let panels = vec![
            PanelLayoutInput {
                id: "form".to_owned(),
                sizing: PanelSizing::intrinsic_clamped(Some(100.0), None),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: Some(100.0),
                max_body_height: None,
                hide_header: false,
            },
            PanelLayoutInput {
                id: "outline".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 120.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
            PanelLayoutInput {
                id: "layers".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 120.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
        ];
        let plan = compute_panel_stack_layout(300.0, 32.0, 0.0, &panels);
        assert!(plan.overflows_viewport);
        assert_eq!(
            plan.body_heights[1],
            PanelBodySlotHeight::Fixed {
                slot_height: 120.0,
                target_height: 120.0,
            }
        );
        assert_eq!(
            plan.body_heights[2],
            PanelBodySlotHeight::Fixed {
                slot_height: 120.0,
                target_height: 120.0,
            }
        );
    }

    #[test]
    fn hybrid_layout_overflow_does_not_inflate_unequal_flex_weights_above_min_height() {
        let panels = vec![
            PanelLayoutInput {
                id: "outline".to_owned(),
                sizing: PanelSizing::flex_weighted(2.0, 120.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
            PanelLayoutInput {
                id: "layers".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 120.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
        ];
        let plan = compute_panel_stack_layout(220.0, 32.0, 0.0, &panels);
        assert!(plan.overflows_viewport);
        assert_eq!(
            plan.body_heights[0],
            PanelBodySlotHeight::Fixed {
                slot_height: 120.0,
                target_height: 120.0,
            }
        );
        assert_eq!(
            plan.body_heights[1],
            PanelBodySlotHeight::Fixed {
                slot_height: 120.0,
                target_height: 120.0,
            }
        );

        let compressed = compute_panel_stack_layout_with_policy(
            220.0,
            32.0,
            0.0,
            PanelStackOverflowPolicy::CompressToViewport,
            &panels,
        );
        let available = 220.0 - 64.0;
        assert_eq!(
            compressed.body_heights[0],
            PanelBodySlotHeight::Fixed {
                slot_height: available * (2.0 / 3.0),
                target_height: available * (2.0 / 3.0),
            }
        );
        assert_eq!(
            compressed.body_heights[1],
            PanelBodySlotHeight::Fixed {
                slot_height: available * (1.0 / 3.0),
                target_height: available * (1.0 / 3.0),
            }
        );

        let tiny = compute_panel_stack_layout_with_policy(
            40.0,
            32.0,
            0.0,
            PanelStackOverflowPolicy::CompressToViewport,
            &panels,
        );
        assert_eq!(
            tiny.body_heights[0],
            PanelBodySlotHeight::Fixed {
                slot_height: 0.0,
                target_height: 0.0,
            }
        );
        assert_eq!(
            tiny.body_heights[1],
            PanelBodySlotHeight::Fixed {
                slot_height: 0.0,
                target_height: 0.0,
            }
        );
    }

    #[test]
    fn collapsed_panel_skips_body_and_transition_clips_proportionally() {
        let panels = vec![
            PanelLayoutInput {
                id: "collapsed".to_owned(),
                sizing: PanelSizing::intrinsic(),
                progress: 0.0,
                should_build_body: false,
                measured_body_height: Some(120.0),
                max_body_height: None,
                hide_header: false,
            },
            PanelLayoutInput {
                id: "animating".to_owned(),
                sizing: PanelSizing::intrinsic(),
                progress: 0.5,
                should_build_body: true,
                measured_body_height: Some(120.0),
                max_body_height: None,
                hide_header: false,
            },
        ];
        let plan = compute_panel_stack_layout(500.0, 32.0, 0.0, &panels);
        assert_eq!(plan.body_heights[0], PanelBodySlotHeight::Skipped);
        assert_eq!(
            plan.body_heights[1],
            PanelBodySlotHeight::Fixed {
                slot_height: 60.0,
                target_height: 120.0,
            }
        );
    }

    #[test]
    fn panel_stack_config_show_dividers_defaults_true_and_maps_sidebar_gap_to_4px() {
        let default_cfg =
            PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral);
        assert!(default_cfg.show_dividers);
        assert_eq!(default_cfg.effective_panel_gap(), 0.0);

        let no_div_cfg = default_cfg.with_dividers(false);
        assert!(!no_div_cfg.show_dividers);
        assert_eq!(no_div_cfg.effective_panel_gap(), 0.0);

        let card_cfg = PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral)
            .with_variant(PanelStackVariant::Card)
            .with_dividers(false);
        assert_eq!(
            card_cfg.effective_panel_gap(),
            unbound_widgets::PANEL_STACK_CARD_GAP
        );
    }

    #[test]
    fn panel_stack_config_chevron_visibility_defaults_always() {
        let default_cfg =
            PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral);
        assert_eq!(default_cfg.chevron_visibility, ChevronVisibility::Always);
        assert_eq!(default_cfg.chevron_placement, ChevronPlacement::Leading);
        assert_eq!(
            default_cfg.header_trailing_visibility,
            HeaderTrailingVisibility::Always
        );

        let on_hover_cfg =
            default_cfg.with_chevron_visibility(ChevronVisibility::OnHoverWhenExpanded);
        assert_eq!(
            on_hover_cfg.chevron_visibility,
            ChevronVisibility::OnHoverWhenExpanded
        );

        let trailing_hover_cfg =
            PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral)
                .with_chevron_placement(ChevronPlacement::Trailing)
                .with_chevron_visibility(ChevronVisibility::OnHover)
                .with_header_trailing_visibility(HeaderTrailingVisibility::OnHover);
        assert_eq!(
            trailing_hover_cfg.chevron_placement,
            ChevronPlacement::Trailing
        );
        assert_eq!(
            trailing_hover_cfg.chevron_visibility,
            ChevronVisibility::OnHover
        );
        assert_eq!(
            trailing_hover_cfg.header_trailing_visibility,
            HeaderTrailingVisibility::OnHover
        );
    }

    #[test]
    fn sidebar_without_dividers_accounts_for_4px_group_gaps_in_height_solver() {
        let panels = vec![
            PanelLayoutInput {
                id: "nav".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 80.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
            PanelLayoutInput {
                id: "smart".to_owned(),
                sizing: PanelSizing::intrinsic(),
                progress: 0.0,
                should_build_body: false,
                measured_body_height: Some(60.0),
                max_body_height: None,
                hide_header: false,
            },
            PanelLayoutInput {
                id: "fav".to_owned(),
                sizing: PanelSizing::intrinsic(),
                progress: 0.0,
                should_build_body: false,
                measured_body_height: Some(60.0),
                max_body_height: None,
                hide_header: false,
            },
        ];

        let plan_no_div = compute_panel_stack_layout(400.0, 32.0, PANEL_STACK_SIDEBAR_GAP, &panels);
        assert!(!plan_no_div.overflows_viewport);
        assert_eq!(
            plan_no_div.body_heights[0],
            PanelBodySlotHeight::Fixed {
                slot_height: 296.0,
                target_height: 296.0,
            }
        );

        let plan_with_div = compute_panel_stack_layout(400.0, 32.0, 0.0, &panels);
        assert_eq!(
            plan_with_div.body_heights[0],
            PanelBodySlotHeight::Fixed {
                slot_height: 304.0,
                target_height: 304.0,
            }
        );
    }

    #[test]
    fn resizable_panels_default_false_and_persisted_flex_weights_roundtrip() {
        let default_cfg =
            PanelStackConfig::new(UiStateScope::Ephemeral, ScrollPersistence::Ephemeral);
        assert!(!default_cfg.resizable_panels);
        assert!(default_cfg.with_resizable_panels(true).resizable_panels);

        let legacy: PersistedPanelStackState =
            serde_json::from_str(r#"{"expanded":{"nav":true}}"#).expect("legacy json");
        assert!(legacy.flex_weights.is_empty());

        let mut dirty = legacy;
        dirty.flex_weights.insert("nav".to_owned(), 2.25);
        dirty.flex_weights.insert("zero".to_owned(), 0.0);
        dirty.flex_weights.insert("neg".to_owned(), -0.5);
        dirty.flex_weights.insert("nan".to_owned(), f32::NAN);

        let sanitized = crate::persistence::sanitize_persisted_panel_stack_state(&dirty);
        assert_eq!(sanitized.flex_weights.len(), 1);
        assert_eq!(sanitized.flex_weights.get("nav").copied(), Some(2.25));

        let mut rt = PanelStackRuntimeState::default();
        rt.ensure_hydrated_from(1, &UiStateScope::Ephemeral, Some(&dirty));
        assert!(!rt.state.is_dirty());
        assert_eq!(rt.state.flex_weights.len(), 1);
        assert_eq!(rt.state.effective_flex_weight("nav", 1.0), 2.25);

        assert!(rt.state.set_flex_weight("fav", 1.75));
        let (_, exported) = rt.take_dirty_persisted().expect("dirty snapshot");
        assert_eq!(exported.flex_weights.get("fav").copied(), Some(1.75));
    }

    #[test]
    fn keep_open_menu_and_patch_items_preserves_open_session() {
        let mut menu = ContextMenuService::new();
        let items = vec![
            MenuItem::action("Show All")
                .with_id("toggle_all")
                .keep_open(true),
            MenuItem::action("Item A")
                .with_id("toggle_a")
                .checked(true)
                .keep_open(true),
        ];
        let token = menu
            .open(Vec2::new(10.0, 10.0), 1, None, items)
            .expect("open menu");

        let interaction = menu
            .activate_by_path(&[1], token)
            .expect("activate keep_open item");
        assert!(matches!(
            interaction,
            unbound_widgets::MenuInteraction::Toggled { .. }
        ));
        assert!(menu.is_open());
        assert_eq!(menu.session_token(), token);

        let rebuilt = vec![
            MenuItem::action("Hide All")
                .with_id("toggle_all")
                .checked(false)
                .keep_open(true),
            MenuItem::action("Item A")
                .with_id("toggle_a")
                .checked(false)
                .keep_open(true),
        ];
        assert!(menu.patch_items(token, rebuilt));
        assert!(menu.is_open());
        assert_eq!(menu.session_token(), token);
    }

    #[test]
    fn single_flex_panel_open_and_close_animates_proportionally_without_snap() {
        for progress in [0.15_f32, 0.5_f32, 0.85_f32] {
            let panels = vec![
                PanelLayoutInput {
                    id: "a".to_owned(),
                    sizing: PanelSizing::flex_weighted(1.0, 48.0),
                    progress,
                    should_build_body: true,
                    measured_body_height: None,
                    max_body_height: None,
                    hide_header: false,
                },
                PanelLayoutInput {
                    id: "b".to_owned(),
                    sizing: PanelSizing::flex_weighted(2.0, 96.0),
                    progress: 0.0,
                    should_build_body: false,
                    measured_body_height: None,
                    max_body_height: None,
                    hide_header: false,
                },
                PanelLayoutInput {
                    id: "c".to_owned(),
                    sizing: PanelSizing::flex_weighted(1.0, 48.0),
                    progress: 0.0,
                    should_build_body: false,
                    measured_body_height: None,
                    max_body_height: None,
                    hide_header: false,
                },
            ];
            let plan = compute_panel_stack_layout(500.0, 32.0, 0.0, &panels);
            assert!(!plan.overflows_viewport);
            match plan.body_heights[0] {
                PanelBodySlotHeight::Fixed { slot_height, .. } => {
                    let expected = 404.0 * progress;
                    assert!(
                        (slot_height - expected).abs() < 0.5,
                        "progress={progress}: expected slot_height≈{expected}, got {slot_height}"
                    );
                }
                other => panic!("expected Fixed height, got {other:?}"),
            }
        }
    }

    #[test]
    fn second_flex_panel_opening_keeps_total_viewport_filled_smoothly() {
        let panels = vec![
            PanelLayoutInput {
                id: "a".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 48.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
            PanelLayoutInput {
                id: "b".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 48.0),
                progress: 0.5,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
        ];
        let plan = compute_panel_stack_layout(464.0, 32.0, 0.0, &panels);
        assert!(!plan.overflows_viewport);
        match (plan.body_heights[0], plan.body_heights[1]) {
            (
                PanelBodySlotHeight::Fixed {
                    slot_height: ha, ..
                },
                PanelBodySlotHeight::Fixed {
                    slot_height: hb, ..
                },
            ) => {
                assert!((ha + hb - 400.0).abs() < 0.5);
                assert!((ha / hb - 2.0).abs() < 0.05);
            }
            other => panic!("expected Fixed heights, got {other:?}"),
        }
    }

    #[test]
    fn hide_header_panel_excludes_header_height_from_budget() {
        let panels = vec![
            PanelLayoutInput {
                id: "volumes".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 48.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: true,
            },
            PanelLayoutInput {
                id: "nav".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 48.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
        ];
        let plan = compute_panel_stack_layout(432.0, 32.0, 0.0, &panels);
        assert!(!plan.overflows_viewport);
        match (plan.body_heights[0], plan.body_heights[1]) {
            (
                PanelBodySlotHeight::Fixed {
                    slot_height: h0, ..
                },
                PanelBodySlotHeight::Fixed {
                    slot_height: h1, ..
                },
            ) => {
                assert!((h0 - 200.0).abs() < 0.5);
                assert!((h1 - 200.0).abs() < 0.5);
            }
            other => panic!("expected Fixed heights, got {other:?}"),
        }
    }

    #[test]
    fn flex_max_body_height_caps_few_items_and_redistributes_surplus() {
        let panels = vec![
            PanelLayoutInput {
                id: "volumes".to_owned(),
                sizing: PanelSizing::flex_weighted(2.0, 48.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: Some(112.0),
                max_body_height: Some(112.0),
                hide_header: true,
            },
            PanelLayoutInput {
                id: "nav".to_owned(),
                sizing: PanelSizing::flex_weighted(2.0, 96.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
            PanelLayoutInput {
                id: "favorites".to_owned(),
                sizing: PanelSizing::flex_weighted(1.0, 48.0),
                progress: 1.0,
                should_build_body: true,
                measured_body_height: None,
                max_body_height: None,
                hide_header: false,
            },
        ];
        let plan = compute_panel_stack_layout_with_policy(
            600.0,
            32.0,
            0.0,
            PanelStackOverflowPolicy::CompressToViewport,
            &panels,
        );
        assert!(!plan.overflows_viewport);
        match (
            plan.body_heights[0],
            plan.body_heights[1],
            plan.body_heights[2],
        ) {
            (
                PanelBodySlotHeight::Fixed {
                    slot_height: h0, ..
                },
                PanelBodySlotHeight::Fixed {
                    slot_height: h1, ..
                },
                PanelBodySlotHeight::Fixed {
                    slot_height: h2, ..
                },
            ) => {
                assert!(
                    (h0 - 112.0).abs() < 0.5,
                    "expected volumes capped at 112, got {h0}"
                );
                let remaining = 600.0 - 64.0 - 112.0;
                assert!(((h1 + h2) - remaining).abs() < 1.0);
                assert!((h1 / h2 - 2.0).abs() < 0.05);
            }
            other => panic!("expected Fixed heights, got {other:?}"),
        }
    }

    #[test]
    fn effective_resize_min_bounds_preserves_non_zero_anti_occlusion_floor_when_compressed() {
        let (u_normal, l_normal) = compute_effective_resize_min_bounds(
            300.0,
            48.0,
            96.0,
            PanelStackOverflowPolicy::CompressToViewport,
        );
        assert_eq!((u_normal, l_normal), (48.0, 96.0));

        let (u_comp, l_comp) = compute_effective_resize_min_bounds(
            100.0,
            80.0,
            120.0,
            PanelStackOverflowPolicy::CompressToViewport,
        );
        assert!(
            u_comp > 0.0,
            "expected non-zero upper anti-occlusion floor, got {u_comp}"
        );
        assert!(
            l_comp > 0.0,
            "expected non-zero lower anti-occlusion floor, got {l_comp}"
        );
        assert!(u_comp + l_comp < 100.0, "expected drag slack to remain");
    }
}
