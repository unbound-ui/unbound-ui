use unbound_anim::{LayoutItemTransform, LayoutTransitionAxis, MotionPolicy};
use unbound_math::Rect;
use unbound_widgets::layout_transition::{
    WidgetLayoutTransition, stable_layout_item_key, stable_layout_item_key_pair,
    stable_layout_item_key_u64,
};

use crate::vram_emit::{VramVisibleRow, vram_category_stable_key};
use crate::{
    DevToolsPanel, DevToolsSnapshot, DevToolsState, DevToolsTab, EventTraceEntry,
    GpuVramInventorySnapshot, VramViewMode,
};

#[derive(Clone, Debug)]
pub(crate) struct DevToolsListTransitions {
    pub(crate) console: WidgetLayoutTransition,
    pub(crate) elements_styles: WidgetLayoutTransition,
    pub(crate) elements_events: WidgetLayoutTransition,
    pub(crate) vram_list: WidgetLayoutTransition,
    pub(crate) pending_dt_secs: f32,
    pub(crate) motion_policy: MotionPolicy,
    pub(crate) last_host_time_secs: Option<f64>,
}

impl Default for DevToolsListTransitions {
    fn default() -> Self {
        Self::new()
    }
}

impl DevToolsListTransitions {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            console: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            elements_styles: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            elements_events: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            vram_list: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            pending_dt_secs: 0.0,
            motion_policy: MotionPolicy::normal(),
            last_host_time_secs: None,
        }
    }

    #[must_use]
    pub(crate) fn is_animating(&self) -> bool {
        self.console.is_animating()
            || self.elements_styles.is_animating()
            || self.elements_events.is_animating()
            || self.vram_list.is_animating()
    }
}

#[must_use]
pub(crate) fn console_row_stable_key(seq: u64) -> u64 {
    stable_layout_item_key_u64("devtools.console.entry", seq)
}

#[must_use]
pub(crate) fn style_group_stable_key(group_title: &str) -> u64 {
    stable_layout_item_key("devtools.elements.style_group", group_title)
}

#[must_use]
pub(crate) fn style_prop_stable_key(group_title: &str, prop_name: &str) -> u64 {
    stable_layout_item_key_pair("devtools.elements.style_prop", group_title, prop_name)
}

#[must_use]
pub(crate) fn event_entry_stable_key(orig_idx: usize, entry: &EventTraceEntry) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let prime: u64 = 0x0100_0000_01b3;
    for b in (orig_idx as u64).to_le_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(prime);
    }
    hash ^= 0xFF;
    hash = hash.wrapping_mul(prime);
    for &b in entry.event_kind.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(prime);
    }
    hash ^= 0xFE;
    hash = hash.wrapping_mul(prime);
    for b in entry.target_key.to_le_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(prime);
    }
    stable_layout_item_key_u64("devtools.elements.event", hash)
}

#[must_use]
pub(crate) fn vram_row_stable_key(row: &VramVisibleRow, inv: &GpuVramInventorySnapshot) -> u64 {
    match *row {
        VramVisibleRow::Category { category, .. } => {
            stable_layout_item_key("devtools.vram.category", vram_category_stable_key(category))
        }
        VramVisibleRow::Resource { resource_index, .. } => {
            let res_id = inv
                .resources
                .get(resource_index)
                .map_or(resource_index as u64, |r| r.id);
            vram_resource_stable_key(res_id)
        }
        VramVisibleRow::SubItem {
            resource_id,
            sub_item_index,
            ..
        } => {
            let combined = resource_id
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(u64::from(sub_item_index));
            stable_layout_item_key_u64("devtools.vram.sub_item", combined)
        }
        VramVisibleRow::SubItemShowAll { resource_id, .. } => {
            stable_layout_item_key_u64("devtools.vram.sub_show_all", resource_id)
        }
        VramVisibleRow::EmptyCategory { depth } => {
            stable_layout_item_key_u64("devtools.vram.empty_category", u64::from(depth))
        }
    }
}

#[must_use]
pub(crate) fn vram_resource_stable_key(resource_id: u64) -> u64 {
    stable_layout_item_key_u64("devtools.vram.resource", resource_id)
}

#[must_use]
pub(crate) fn apply_flip_rect_offset(rect: Rect, transform: Option<LayoutItemTransform>) -> Rect {
    let Some(tr) = transform.filter(|t| !t.is_spatial_identity()) else {
        return rect;
    };
    Rect::new(
        rect.origin.x + tr.offset_x,
        rect.origin.y + tr.offset_y,
        rect.size.x,
        rect.size.y,
    )
}

impl DevToolsState {
    pub fn take_host_frame_dt(&mut self, now_secs: f64) -> f32 {
        if !now_secs.is_finite() {
            return 0.0;
        }
        let dt = match self.list_transitions.last_host_time_secs {
            Some(prev) if prev.is_finite() && now_secs >= prev => (now_secs - prev) as f32,
            _ => 0.0,
        };
        self.list_transitions.last_host_time_secs = Some(now_secs);
        if dt.is_finite() {
            dt.clamp(0.0, 0.25)
        } else {
            0.0
        }
    }

    pub fn set_frame_motion_context(&mut self, dt_secs: f32, policy: MotionPolicy) {
        self.list_transitions.pending_dt_secs = if dt_secs.is_finite() {
            dt_secs.clamp(0.0, 0.25)
        } else {
            0.0
        };
        self.list_transitions.motion_policy = policy;
    }

    pub fn step_layout_transitions(
        &mut self,
        snapshot: &DevToolsSnapshot,
        dt_secs: f32,
        policy: MotionPolicy,
    ) -> bool {
        let safe_dt = if dt_secs.is_finite() {
            dt_secs.clamp(0.0, 0.25)
        } else {
            0.0
        };
        self.list_transitions.motion_policy = policy;
        self.list_transitions.pending_dt_secs = 0.0;

        if !self.open {
            return false;
        }

        let layout = crate::compute_panel_layout(self, snapshot.viewport);
        match self.active_panel {
            DevToolsPanel::Console => {
                if let Some(snap) = crate::console_emit::build_console_layout_snapshot(
                    layout.panel_rect,
                    snapshot,
                    self,
                ) {
                    self.list_transitions
                        .console
                        .reconcile(&snap, 0, false, policy);
                    let _ = self.list_transitions.console.step(safe_dt, policy);
                }
            }
            DevToolsPanel::Elements => match self.active_tab {
                DevToolsTab::StylesAndLayout => {
                    if let Some((epoch, snap)) = crate::emit::build_elements_styles_layout_snapshot(
                        layout.detail_rect,
                        snapshot,
                        self,
                    ) {
                        self.list_transitions
                            .elements_styles
                            .reconcile_auto_main_axis(&snap, epoch, false, policy);
                        let _ = self.list_transitions.elements_styles.step(safe_dt, policy);
                    }
                }
                DevToolsTab::EventsAndHealth => {
                    if let Some(snap) = crate::emit::build_elements_events_layout_snapshot(
                        layout.detail_rect,
                        snapshot,
                        self,
                    ) {
                        self.list_transitions
                            .elements_events
                            .reconcile_auto_main_axis(&snap, 0, false, policy);
                        let _ = self.list_transitions.elements_events.step(safe_dt, policy);
                    }
                }
                DevToolsTab::A11y => {}
            },
            DevToolsPanel::Vram => {
                if self.vram.view_mode == VramViewMode::List
                    && let Some((epoch, snap)) = crate::vram_emit::build_vram_list_layout_snapshot(
                        layout.tree_rect,
                        snapshot,
                        self,
                    )
                {
                    self.list_transitions
                        .vram_list
                        .reconcile(&snap, epoch, false, policy);
                    let _ = self.list_transitions.vram_list.step(safe_dt, policy);
                }
            }
            DevToolsPanel::Performance | DevToolsPanel::Frame => {}
        }

        self.list_transitions.is_animating()
    }

    #[must_use]
    pub fn has_active_layout_transitions(&self) -> bool {
        self.list_transitions.is_animating()
    }

    #[must_use]
    pub fn console_row_transform(&self, seq: u64) -> Option<LayoutItemTransform> {
        self.list_transitions
            .console
            .item_transform(console_row_stable_key(seq))
    }

    #[must_use]
    pub fn style_prop_transform(
        &self,
        group_title: &str,
        prop_name: &str,
    ) -> Option<LayoutItemTransform> {
        self.list_transitions
            .elements_styles
            .item_transform(style_prop_stable_key(group_title, prop_name))
    }

    #[must_use]
    pub fn event_trace_transform(
        &self,
        orig_idx: usize,
        entry: &EventTraceEntry,
    ) -> Option<LayoutItemTransform> {
        self.list_transitions
            .elements_events
            .item_transform(event_entry_stable_key(orig_idx, entry))
    }

    #[must_use]
    pub fn vram_resource_transform(&self, resource_id: u64) -> Option<LayoutItemTransform> {
        self.list_transitions
            .vram_list
            .item_transform(vram_resource_stable_key(resource_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BoxModelMetrics, ConsoleLevel, ConsoleSource, DevToolsConsoleEntry, DevToolsEventFilter,
        DevToolsSelectedDetail, ExplodedZBand, StyleProperty, StylePropertyGroup, VramCategory,
        VramSortBy, VramSortOrder,
    };
    use std::sync::Arc;
    use unbound_gpu::{
        GpuMemoryLedger, TransientRingInventoryInfo, VramBudgetAvailability, VramBudgetSummary,
        VramResourceKind, VramResourceSummary, VramStagingBreakdown,
    };
    use unbound_math::Vec2;

    fn make_console_entry(
        seq: u64,
        level: ConsoleLevel,
        target: &str,
        text: &str,
    ) -> Arc<DevToolsConsoleEntry> {
        Arc::new(DevToolsConsoleEntry {
            seq,
            timestamp_ms: seq * 100,
            source: ConsoleSource::Log,
            level,
            target: target.to_owned(),
            raw_text: text.to_owned(),
            plain_text: text.to_owned(),
            spans: Vec::new(),
        })
    }

    fn make_console_snapshot() -> DevToolsSnapshot {
        DevToolsSnapshot {
            viewport: Vec2::new(1280.0, 800.0),
            console_entries: vec![
                make_console_entry(101, ConsoleLevel::Info, "app::boot", "alpha boot ready"),
                make_console_entry(
                    102,
                    ConsoleLevel::Warn,
                    "app::layout",
                    "beta layout overflow",
                ),
                make_console_entry(
                    103,
                    ConsoleLevel::Error,
                    "app::render",
                    "gamma shader error",
                ),
            ],
            ..DevToolsSnapshot::default()
        }
    }

    fn make_styles_snapshot(node_key: u64) -> DevToolsSnapshot {
        DevToolsSnapshot {
            viewport: Vec2::new(1280.0, 800.0),
            selected: Some(DevToolsSelectedDetail {
                key: node_key,
                tag: "Box".to_owned(),
                label: "Container".to_owned(),
                semantic_id: None,
                i18n_key: None,
                display_name: None,
                tree_path: "Root > Box".to_owned(),
                source_loc: "test.rs:1:1".to_owned(),
                box_model: BoxModelMetrics::default(),
                clip_rect: None,
                style_groups: vec![StylePropertyGroup {
                    title: "Layout".to_owned(),
                    properties: vec![
                        StyleProperty {
                            name: "display".to_owned(),
                            value: "Flex".to_owned(),
                            swatch_rgba: None,
                        },
                        StyleProperty {
                            name: "gap".to_owned(),
                            value: "8dp".to_owned(),
                            swatch_rgba: None,
                        },
                        StyleProperty {
                            name: "padding".to_owned(),
                            value: "12dp".to_owned(),
                            swatch_rgba: None,
                        },
                    ],
                }],
                a11y: None,
                missing_a11y_reason: None,
                primitive_count: 1,
                exploded_layer: 0,
                z_band: ExplodedZBand::default(),
            }),
            ..DevToolsSnapshot::default()
        }
    }

    fn make_events_snapshot() -> DevToolsSnapshot {
        DevToolsSnapshot {
            viewport: Vec2::new(1280.0, 800.0),
            event_trace: vec![
                EventTraceEntry {
                    event_kind: "PointerMove".to_owned(),
                    target_key: 10,
                    path: vec![10, 1],
                    stopped_at: None,
                },
                EventTraceEntry {
                    event_kind: "Click".to_owned(),
                    target_key: 20,
                    path: vec![20, 1],
                    stopped_at: Some(20),
                },
                EventTraceEntry {
                    event_kind: "KeyDown".to_owned(),
                    target_key: 30,
                    path: vec![30, 1],
                    stopped_at: None,
                },
            ],
            ..DevToolsSnapshot::default()
        }
    }

    fn make_vram_snapshot() -> DevToolsSnapshot {
        let mut category_bytes = [0u64; 12];
        category_bytes[VramCategory::ImageAtlas.index()] = 20 * 1024 * 1024;
        DevToolsSnapshot {
            viewport: Vec2::new(1280.0, 800.0),
            vram_inventory: Some(GpuVramInventorySnapshot {
                ledger: GpuMemoryLedger::default(),
                category_bytes,
                pipeline_internal_bytes: 0,
                staging_breakdown: VramStagingBreakdown::default(),
                budget: VramBudgetSummary {
                    tracked_total_bytes: 20 * 1024 * 1024,
                    pipeline_internal_bytes: 0,
                    suballocator_slack_bytes: 0,
                    driver_usage_bytes: None,
                    driver_budget_bytes: None,
                    uncategorized_delta_bytes: None,
                    is_software_rasterizer: false,
                    availability: VramBudgetAvailability::Available,
                },
                transient_ring: TransientRingInventoryInfo::default(),
                resources: vec![
                    VramResourceSummary {
                        id: 10,
                        kind: VramResourceKind::ImageAtlasPage,
                        category: VramCategory::ImageAtlas,
                        debug_label: Some("Atlas Zeta".to_owned()),
                        format: "R8G8B8A8_SRGB".to_owned(),
                        width: 2048,
                        height: 2048,
                        allocation_bytes: 16 * 1024 * 1024,
                        estimated_bytes: 16 * 1024 * 1024,
                        is_estimated_only: false,
                        bindless_slot: Some(1),
                        layer_index: Some(0),
                        occupancy_ratio: Some(0.8),
                        sub_item_count: 0,
                        previewable: true,
                        unsampleable_reason: None,
                        generation: 1,
                    },
                    VramResourceSummary {
                        id: 20,
                        kind: VramResourceKind::ImageAtlasPage,
                        category: VramCategory::ImageAtlas,
                        debug_label: Some("Atlas Alpha".to_owned()),
                        format: "R8G8B8A8_SRGB".to_owned(),
                        width: 1024,
                        height: 1024,
                        allocation_bytes: 4 * 1024 * 1024,
                        estimated_bytes: 4 * 1024 * 1024,
                        is_estimated_only: false,
                        bindless_slot: Some(2),
                        layer_index: Some(0),
                        occupancy_ratio: Some(0.5),
                        sub_item_count: 0,
                        previewable: true,
                        unsampleable_reason: None,
                        generation: 1,
                    },
                ],
            }),
            ..DevToolsSnapshot::default()
        }
    }

    #[test]
    fn console_filter_triggers_flip_and_converges() {
        let mut state = DevToolsState::new();
        state.open = true;
        state.active_panel = DevToolsPanel::Console;
        let snap = make_console_snapshot();
        let policy = MotionPolicy::normal();

        assert!(!state.step_layout_transitions(&snap, 0.0, policy));

        state.console_search_edit.set_text("gamma");
        assert!(state.step_layout_transitions(&snap, 1.0 / 60.0, policy));
        let tr = state
            .console_row_transform(103)
            .expect("filtered console row should have FLIP transform");
        assert!(
            tr.offset_y > 1.0,
            "expected positive downward-to-upward FLIP delta, got {}",
            tr.offset_y
        );

        for _ in 0..120 {
            if !state.step_layout_transitions(&snap, 1.0 / 60.0, policy) {
                break;
            }
        }
        assert!(!state.has_active_layout_transitions());
    }

    #[test]
    fn elements_style_filter_flips_and_node_switch_snaps_instantly() {
        let mut state = DevToolsState::new();
        state.open = true;
        state.active_panel = DevToolsPanel::Elements;
        state.active_tab = DevToolsTab::StylesAndLayout;
        let snap_a = make_styles_snapshot(1001);
        let policy = MotionPolicy::normal();

        assert!(!state.step_layout_transitions(&snap_a, 0.0, policy));

        state.style_filter_edit.set_text("padding");
        assert!(state.step_layout_transitions(&snap_a, 1.0 / 60.0, policy));
        let tr = state
            .style_prop_transform("Layout", "padding")
            .expect("filtered style property should carry FLIP transform");
        assert!(tr.offset_y > 1.0);

        let snap_b = make_styles_snapshot(2002);
        state.style_filter_edit.set_text("");
        assert!(!state.step_layout_transitions(&snap_b, 1.0 / 60.0, policy));
        assert!(!state.has_active_layout_transitions());
    }

    #[test]
    fn elements_event_filter_triggers_flip() {
        let mut state = DevToolsState::new();
        state.open = true;
        state.active_panel = DevToolsPanel::Elements;
        state.active_tab = DevToolsTab::EventsAndHealth;
        let snap = make_events_snapshot();
        let policy = MotionPolicy::normal();

        assert!(!state.step_layout_transitions(&snap, 0.0, policy));

        state.event_filter = DevToolsEventFilter::Key;
        assert!(state.step_layout_transitions(&snap, 1.0 / 60.0, policy));
        let tr = state
            .event_trace_transform(2, &snap.event_trace[2])
            .expect("filtered event row should carry FLIP transform");
        assert!(tr.offset_y > 1.0);
    }

    #[test]
    fn vram_sort_triggers_flip_and_reduced_motion_snaps() {
        let mut state = DevToolsState::new();
        state.open = true;
        state.active_panel = DevToolsPanel::Vram;
        state.vram.view_mode = VramViewMode::List;
        state.vram.sort_by = VramSortBy::Bytes;
        state.vram.sort_order = VramSortOrder::Desc;
        let snap = make_vram_snapshot();
        let policy = MotionPolicy::normal();

        assert!(!state.step_layout_transitions(&snap, 0.0, policy));

        state.vram.sort_order = VramSortOrder::Asc;
        assert!(state.step_layout_transitions(&snap, 1.0 / 60.0, policy));
        let tr = state
            .vram_resource_transform(20)
            .expect("reordered VRAM resource should carry FLIP transform");
        assert!(tr.offset_y > 1.0);

        state.vram.sort_order = VramSortOrder::Desc;
        assert!(!state.step_layout_transitions(&snap, 1.0 / 60.0, MotionPolicy::reduced()));
        assert!(!state.has_active_layout_transitions());
    }
}
