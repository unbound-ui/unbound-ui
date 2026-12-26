use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use unbound_widgets::ScrollPersistence;
pub use unbound_widgets::floating_panel_frame::{
    DEFAULT_FLOATING_MARGIN, DEFAULT_FLOATING_PANEL_HEIGHT, DEFAULT_FLOATING_PANEL_WIDTH,
    FloatingOffset, FloatingPanelContentLayout, FloatingPanelEvent, FloatingPanelFrameDesc,
    FloatingPanelFrameState, FloatingPanelLayoutMode, FloatingPlacementConfig, SafeInsets,
    ViewportSize, clamp_floating_offset,
};

use super::model::{HistoryNodeId, HistoryTreeSnapshot};

pub const DEFAULT_HISTORY_ROW_HEIGHT: f32 = 28.0;
pub const DEFAULT_HISTORY_OVERSCAN_ROWS: usize = 4;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HistoryPanelMode {
    #[default]
    Embedded,
    Floating,
}

#[must_use]
fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[must_use]
fn safe_row_offset_px(row_count: usize, row_height: f32) -> f32 {
    if !row_height.is_finite() || row_height <= 0.0 {
        return 0.0;
    }
    let product = (row_count as f64) * f64::from(row_height);
    if product.is_finite() {
        product.clamp(0.0, f64::from(f32::MAX)) as f32
    } else {
        f32::MAX
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VirtualScrollConfig {
    pub row_height: f32,
    pub overscan_rows: usize,
}

impl Default for VirtualScrollConfig {
    fn default() -> Self {
        Self {
            row_height: DEFAULT_HISTORY_ROW_HEIGHT,
            overscan_rows: DEFAULT_HISTORY_OVERSCAN_ROWS,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VirtualWindow {
    pub start_index: usize,
    pub end_index: usize,
    pub total_rows: usize,
    pub top_spacer_px: f32,
    pub bottom_spacer_px: f32,
    pub dataset_epoch: u64,
    pub animate_transitions: bool,
}

impl VirtualWindow {
    #[must_use]
    pub const fn rendered_len(&self) -> usize {
        self.end_index.saturating_sub(self.start_index)
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.rendered_len() == 0
    }
}

#[must_use]
pub fn compute_virtual_window(
    total_rows: usize,
    scroll_offset_y: f32,
    viewport_height: f32,
    config: &VirtualScrollConfig,
    dataset_epoch: u64,
    last_dataset_epoch: Option<u64>,
) -> VirtualWindow {
    let animate_transitions = last_dataset_epoch == Some(dataset_epoch);
    let row_height = if config.row_height.is_finite() && config.row_height > 0.0 {
        config.row_height
    } else {
        DEFAULT_HISTORY_ROW_HEIGHT
    };

    if total_rows == 0 {
        return VirtualWindow {
            start_index: 0,
            end_index: 0,
            total_rows: 0,
            top_spacer_px: 0.0,
            bottom_spacer_px: 0.0,
            dataset_epoch,
            animate_transitions,
        };
    }

    let safe_scroll = sanitize_non_negative(scroll_offset_y);
    let safe_viewport = sanitize_non_negative(viewport_height);

    let first_ratio = (safe_scroll / row_height).floor();
    let first_visible = if first_ratio.is_finite() && first_ratio > 0.0 {
        first_ratio as usize
    } else {
        0
    };
    let visible_count = if safe_viewport > 0.0 {
        let count_ratio = (safe_viewport / row_height).ceil();
        if count_ratio.is_finite() && count_ratio > 0.0 {
            count_ratio as usize
        } else {
            total_rows
        }
    } else {
        0
    };

    let start_index = first_visible
        .saturating_sub(config.overscan_rows)
        .min(total_rows);
    let end_index = first_visible
        .saturating_add(visible_count)
        .saturating_add(config.overscan_rows)
        .min(total_rows)
        .max(start_index);

    let top_spacer_px = safe_row_offset_px(start_index, row_height);
    let bottom_spacer_px = safe_row_offset_px(total_rows.saturating_sub(end_index), row_height);

    VirtualWindow {
        start_index,
        end_index,
        total_rows,
        top_spacer_px,
        bottom_spacer_px,
        dataset_epoch,
        animate_transitions,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HistoryPanelViewState {
    pub mode: HistoryPanelMode,
    pub expanded_ids: BTreeSet<HistoryNodeId>,
    pub floating_offset: FloatingOffset,
    pub scroll_offset_y: f32,
    pub scroll_persistence: ScrollPersistence,
    pub last_dataset_epoch: Option<u64>,
    pub virtual_config: VirtualScrollConfig,
    pub floating_config: FloatingPlacementConfig,
    pub floating_frame: FloatingPanelFrameState,
    pub search_query: String,
    pub selected_node_id: Option<HistoryNodeId>,
}

impl Default for HistoryPanelViewState {
    fn default() -> Self {
        Self {
            mode: HistoryPanelMode::Embedded,
            expanded_ids: BTreeSet::new(),
            floating_offset: FloatingOffset::default(),
            scroll_offset_y: 0.0,
            scroll_persistence: ScrollPersistence::Ephemeral,
            last_dataset_epoch: None,
            virtual_config: VirtualScrollConfig::default(),
            floating_config: FloatingPlacementConfig::default(),
            floating_frame: FloatingPanelFrameState::new(),
            search_query: String::new(),
            selected_node_id: None,
        }
    }
}

impl HistoryPanelViewState {
    #[must_use]
    pub fn new(mode: HistoryPanelMode) -> Self {
        let mut floating_frame = FloatingPanelFrameState::new();
        if mode == HistoryPanelMode::Floating {
            floating_frame.open(None);
        }
        Self {
            mode,
            floating_frame,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn embedded() -> Self {
        Self::new(HistoryPanelMode::Embedded)
    }

    #[must_use]
    pub fn floating() -> Self {
        Self::new(HistoryPanelMode::Floating)
    }

    #[must_use]
    pub fn with_scroll_persistence(mut self, persistence: ScrollPersistence) -> Self {
        self.scroll_persistence = persistence;
        self
    }

    #[must_use]
    pub fn with_virtual_config(mut self, config: VirtualScrollConfig) -> Self {
        self.virtual_config = config;
        self
    }

    #[must_use]
    pub fn with_floating_config(mut self, config: FloatingPlacementConfig) -> Self {
        self.floating_config = config;
        self
    }

    #[must_use]
    pub fn is_expanded(&self, node_id: &HistoryNodeId) -> bool {
        self.expanded_ids.contains(node_id)
    }

    pub fn toggle_group(&mut self, node_id: &HistoryNodeId) -> bool {
        if self.expanded_ids.remove(node_id) {
            false
        } else {
            self.expanded_ids.insert(node_id.clone());
            true
        }
    }

    pub fn expand_all(&mut self, snapshot: &HistoryTreeSnapshot) -> bool {
        let all_groups = snapshot.collect_group_ids();
        if self.expanded_ids == all_groups {
            false
        } else {
            self.expanded_ids = all_groups;
            true
        }
    }

    pub fn collapse_all(&mut self) -> bool {
        if self.expanded_ids.is_empty() {
            false
        } else {
            self.expanded_ids.clear();
            true
        }
    }

    pub fn set_floating_offset_clamped(
        &mut self,
        offset: FloatingOffset,
        viewport: ViewportSize,
    ) -> bool {
        let clamped = clamp_floating_offset(offset, viewport, &self.floating_config);
        self.floating_frame.offset = clamped;
        if self.floating_offset == clamped {
            false
        } else {
            self.floating_offset = clamped;
            true
        }
    }

    pub fn open_floating(&mut self, previous_focus: Option<u64>) {
        self.mode = HistoryPanelMode::Floating;
        self.floating_frame.offset = self.floating_offset;
        self.floating_frame.open(previous_focus);
    }

    pub fn close_floating(&mut self) -> Option<FloatingPanelEvent> {
        self.floating_frame.close()
    }

    #[must_use]
    pub fn floating_layout_mode(&self, available_width: f32) -> FloatingPanelLayoutMode {
        FloatingPanelFrameDesc::new("").resolve_layout_mode(sanitize_non_negative(available_width))
    }

    pub fn sync_dataset_epoch(&mut self, dataset_epoch: u64) -> bool {
        let changed = self.last_dataset_epoch != Some(dataset_epoch);
        if changed {
            self.scroll_offset_y = 0.0;
            self.last_dataset_epoch = Some(dataset_epoch);
        }
        changed
    }

    #[must_use]
    pub fn virtual_window(
        &self,
        total_rows: usize,
        viewport_height: f32,
        dataset_epoch: u64,
    ) -> VirtualWindow {
        compute_virtual_window(
            total_rows,
            self.scroll_offset_y,
            viewport_height,
            &self.virtual_config,
            dataset_epoch,
            self.last_dataset_epoch,
        )
    }

    #[must_use]
    pub const fn scroll_persistence(&self) -> &ScrollPersistence {
        &self.scroll_persistence
    }

    #[must_use]
    pub fn are_all_groups_expanded(&self, snapshot: &HistoryTreeSnapshot) -> bool {
        snapshot.group_expansion_summary(&self.expanded_ids).1
    }

    #[must_use]
    pub fn are_all_groups_collapsed(&self, snapshot: &HistoryTreeSnapshot) -> bool {
        snapshot.group_expansion_summary(&self.expanded_ids).2
    }

    #[must_use]
    pub fn filter_rows(
        &self,
        rows: Vec<super::model::HistoryFlatRow>,
    ) -> Vec<super::model::HistoryFlatRow> {
        let trimmed = self.search_query.trim();
        if trimmed.is_empty() {
            return rows;
        }
        if trimmed.is_ascii() {
            let needle = trimmed.as_bytes();
            return rows
                .into_iter()
                .filter(|row| {
                    contains_ascii_ignore_case(&row.label, needle)
                        || row
                            .detail
                            .as_deref()
                            .is_some_and(|d| contains_ascii_ignore_case(d, needle))
                        || row
                            .scope_tag
                            .as_deref()
                            .is_some_and(|t| contains_ascii_ignore_case(t, needle))
                })
                .collect();
        }
        let needle = trimmed.to_lowercase();
        rows.into_iter()
            .filter(|row| {
                contains_unicode_ignore_case(&row.label, &needle)
                    || row
                        .detail
                        .as_deref()
                        .is_some_and(|d| contains_unicode_ignore_case(d, &needle))
                    || row
                        .scope_tag
                        .as_deref()
                        .is_some_and(|t| contains_unicode_ignore_case(t, &needle))
            })
            .collect()
    }

    pub fn toggle_mode(&mut self) -> HistoryPanelMode {
        self.mode = match self.mode {
            HistoryPanelMode::Embedded => HistoryPanelMode::Floating,
            HistoryPanelMode::Floating => HistoryPanelMode::Embedded,
        };
        self.mode
    }

    pub fn locate_current(
        &mut self,
        snapshot: &HistoryTreeSnapshot,
        rows: &[super::model::HistoryFlatRow],
    ) -> Option<HistoryNodeId> {
        let active_id = snapshot.active_id.as_ref()?;
        let row_idx = rows.iter().position(|r| &r.node_id == active_id)?;
        self.apply_located_row(active_id, row_idx);
        Some(active_id.clone())
    }

    pub(crate) fn locate_current_in_snapshot(
        &mut self,
        snapshot: &HistoryTreeSnapshot,
    ) -> Option<HistoryNodeId> {
        let active_id = snapshot.active_id.as_ref()?;
        let row_idx = snapshot.visible_index_of(active_id, &self.expanded_ids)?;
        self.apply_located_row(active_id, row_idx);
        Some(active_id.clone())
    }

    fn apply_located_row(&mut self, active_id: &HistoryNodeId, row_idx: usize) {
        let row_h =
            if self.virtual_config.row_height.is_finite() && self.virtual_config.row_height > 0.0 {
                self.virtual_config.row_height
            } else {
                DEFAULT_HISTORY_ROW_HEIGHT
            };
        self.scroll_offset_y = safe_row_offset_px(row_idx, row_h);
        self.selected_node_id = Some(active_id.clone());
    }
}

#[must_use]
fn contains_ascii_ignore_case(haystack: &str, needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    let bytes = haystack.as_bytes();
    if bytes.len() < needle.len() {
        return false;
    }
    bytes
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

#[must_use]
fn contains_unicode_ignore_case(haystack: &str, lowered_needle: &str) -> bool {
    haystack.contains(lowered_needle) || haystack.to_lowercase().contains(lowered_needle)
}
