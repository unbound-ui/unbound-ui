//! DevTools Direct-Rect 动态过滤与排序列表的 ADR-0129 FLIP 过渡桥接。
//!
//! 职责：
//! - 复用 `unbound-widgets` 提供的统一 [`WidgetLayoutTransition`] 状态机（零第二套状态机），
//!   覆盖 Console 日志过滤、Elements 样式过滤、Elements 事件过滤与 VRAM 资源过滤/排序列表；
//! - 所有条目均使用跨帧稳定的业务键（日志 `seq`、样式分组与属性名、事件原始序号与目标键、VRAM 资源 ID），
//!   严禁使用过滤后的视觉循环下标；
//! - 由 `unbound-app` 的 DevTools 宿主每帧透传 `dt_secs` 与 [`MotionPolicy`] 驱动步进，
//!   在策略关闭或开启 `reduced_motion` 时严格 0ms 瞬切。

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

/// DevTools 内置四组动态过滤/排序列表共享的 FLIP 控制器集合。
#[derive(Clone, Debug)]
pub(crate) struct DevToolsListTransitions {
    /// Console 过滤日志列表 FLIP 控制器。
    pub(crate) console: WidgetLayoutTransition,
    /// Elements 样式属性过滤列表 FLIP 控制器。
    pub(crate) elements_styles: WidgetLayoutTransition,
    /// Elements 事件追踪过滤列表 FLIP 控制器。
    pub(crate) elements_events: WidgetLayoutTransition,
    /// VRAM 列表视图过滤与排序 FLIP 控制器。
    pub(crate) vram_list: WidgetLayoutTransition,
    /// 由宿主透传的本帧时间步长（秒），在 `prepare_trees_for_frame` 消费后清零。
    pub(crate) pending_dt_secs: f32,
    /// 由宿主透传的当前动效策略。
    pub(crate) motion_policy: MotionPolicy,
    /// 上一次从宿主同步的时间戳（秒），用于计算跨帧增量步长。
    pub(crate) last_host_time_secs: Option<f64>,
}

impl Default for DevToolsListTransitions {
    fn default() -> Self {
        Self::new()
    }
}

impl DevToolsListTransitions {
    /// 构造默认纵向主轴的四组 DevTools FLIP 控制器。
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

    /// 当前是否存在尚未收敛的活跃 FLIP 过渡或退场项。
    #[must_use]
    pub(crate) fn is_animating(&self) -> bool {
        self.console.is_animating()
            || self.elements_styles.is_animating()
            || self.elements_events.is_animating()
            || self.vram_list.is_animating()
    }
}

/// 派生 Console 单条日志的稳定业务键（基于单调 `seq`，严禁使用过滤后视觉下标）。
#[must_use]
pub(crate) fn console_row_stable_key(seq: u64) -> u64 {
    stable_layout_item_key_u64("devtools.console.entry", seq)
}

/// 派生 Elements 样式分组标题的稳定业务键。
#[must_use]
pub(crate) fn style_group_stable_key(group_title: &str) -> u64 {
    stable_layout_item_key("devtools.elements.style_group", group_title)
}

/// 派生 Elements 样式属性行的稳定业务键（分组标题 + 属性名双段哈希）。
#[must_use]
pub(crate) fn style_prop_stable_key(group_title: &str, prop_name: &str) -> u64 {
    stable_layout_item_key_pair("devtools.elements.style_prop", group_title, prop_name)
}

/// 派生 Elements 事件追踪条目的稳定业务键（原始序号 + 事件类型 + 目标节点键，严禁使用过滤下标）。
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

/// 派生 VRAM 列表可见行的稳定业务键（资源行基于 `resource.id`，分类行基于稳定分类键）。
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

/// 派生单个 VRAM 资源的稳定业务键。
#[must_use]
pub(crate) fn vram_resource_stable_key(resource_id: u64) -> u64 {
    stable_layout_item_key_u64("devtools.vram.resource", resource_id)
}

/// 将 [`LayoutItemTransform`] 的视觉位移应用至 Direct-Rect 行矩形（恒等态零改动）。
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
    /// 根据宿主单调时钟计算本帧增量步长（秒，上限钳制至 `0.25s` 防切屏跳帧）。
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

    /// 注入本帧时间步长与动效策略，供随后的 `prepare_trees_for_frame` 统一驱动 FLIP 步进。
    pub fn set_frame_motion_context(&mut self, dt_secs: f32, policy: MotionPolicy) {
        self.list_transitions.pending_dt_secs = if dt_secs.is_finite() {
            dt_secs.clamp(0.0, 0.25)
        } else {
            0.0
        };
        self.list_transitions.motion_policy = policy;
    }

    /// 对当前激活面板的动态过滤/排序列表执行一次 FLIP 对账与步进，返回是否存在未收敛过渡。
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

    /// 返回当前是否存在尚未收敛的 DevTools 列表 FLIP 过渡。
    #[must_use]
    pub fn has_active_layout_transitions(&self) -> bool {
        self.list_transitions.is_animating()
    }

    /// 查询指定 Console 日志序列号在当前帧的 FLIP 视觉变换。
    #[must_use]
    pub fn console_row_transform(&self, seq: u64) -> Option<LayoutItemTransform> {
        self.list_transitions
            .console
            .item_transform(console_row_stable_key(seq))
    }

    /// 查询指定 Elements 样式属性行在当前帧的 FLIP 视觉变换。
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

    /// 查询指定 Elements 事件追踪条目在当前帧的 FLIP 视觉变换。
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

    /// 查询指定 VRAM 资源 ID 在当前帧的 FLIP 视觉变换。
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

        // 首帧建立基线，不应触发动画。
        assert!(!state.step_layout_transitions(&snap, 0.0, policy));

        // 过滤仅保留 seq=103 的错误日志，该行上移应触发正向 Y 轴 FLIP 偏移。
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

        // 连续步进直至完全收敛。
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

        // 同一节点内过滤样式属性：padding 上移触发 FLIP。
        state.style_filter_edit.set_text("padding");
        assert!(state.step_layout_transitions(&snap_a, 1.0 / 60.0, policy));
        let tr = state
            .style_prop_transform("Layout", "padding")
            .expect("filtered style property should carry FLIP transform");
        assert!(tr.offset_y > 1.0);

        // 切换选中节点（dataset_epoch 变化）必须 0ms 瞬切，不跨节点误播 FLIP。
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

        // 切换为按字节升序后，资源 20 与资源 10 互换位置应触发 FLIP。
        state.vram.sort_order = VramSortOrder::Asc;
        assert!(state.step_layout_transitions(&snap, 1.0 / 60.0, policy));
        let tr = state
            .vram_resource_transform(20)
            .expect("reordered VRAM resource should carry FLIP transform");
        assert!(tr.offset_y > 1.0);

        // 开启 reduced_motion 后再次切回降序应 0ms 瞬切。
        state.vram.sort_order = VramSortOrder::Desc;
        assert!(!state.step_layout_transitions(&snap, 1.0 / 60.0, MotionPolicy::reduced()));
        assert!(!state.has_active_layout_transitions());
    }
}
