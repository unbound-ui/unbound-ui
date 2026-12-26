use serde::{Deserialize, Serialize};

pub const DEFAULT_VERTICAL_STRIP_WIDTH_DP: f32 = 240.0;

pub const MIN_VERTICAL_STRIP_WIDTH_DP: f32 = 160.0;

pub const MAX_VERTICAL_STRIP_WIDTH_DP: f32 = 360.0;

pub const COLLAPSED_VERTICAL_STRIP_WIDTH_DP: f32 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LastTabPolicy {
    PreventClose,
    ReplaceWithDefault,
    CloseWindow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CloseActivationOrder {
    #[default]
    PreviousSibling,
    NextSibling,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DragPolicy {
    pub drag_start_threshold: f64,
    pub tab_tear_out_threshold: f64,
    #[serde(default = "default_tab_reattach_margin")]
    pub tab_reattach_margin: f64,
    #[serde(default = "default_true")]
    pub browser_live_tab_drag: bool,
    #[serde(default = "default_live_dock_dwell_ms")]
    pub live_dock_dwell_ms: u64,
    pub file_hover_activate_tab_ms: u64,
    pub level_reset_distance_dp: f64,
}

impl Default for DragPolicy {
    fn default() -> Self {
        Self {
            drag_start_threshold: 5.0,
            tab_tear_out_threshold: 36.0,
            tab_reattach_margin: 8.0,
            browser_live_tab_drag: true,
            live_dock_dwell_ms: default_live_dock_dwell_ms(),
            file_hover_activate_tab_ms: 500,
            level_reset_distance_dp: 72.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspacePolicy {
    pub min_split_ratio: f64,
    pub max_split_ratio: f64,
    pub min_pane_extent: f64,
    pub max_nesting_depth: usize,
    pub auto_unwrap_single_nested: bool,
    pub shell_fusion: bool,
    pub allow_nested_workbench: bool,
    pub allow_chrome_collapse: bool,
    pub closed_history_limit: usize,
    pub main_window_last_tab_policy: LastTabPolicy,
    pub secondary_window_last_tab_policy: LastTabPolicy,
    pub close_activation_order: CloseActivationOrder,
    pub drag: DragPolicy,
    #[serde(default)]
    pub vertical_tabs: bool,
    #[serde(default = "default_true")]
    pub vertical_strip_pinned: bool,
    #[serde(default = "default_vertical_strip_width_dp")]
    pub vertical_strip_width_dp: f32,
}

impl Default for WorkspacePolicy {
    fn default() -> Self {
        Self {
            min_split_ratio: 0.20,
            max_split_ratio: 0.80,
            min_pane_extent: 180.0,
            max_nesting_depth: 3,
            auto_unwrap_single_nested: true,
            shell_fusion: true,
            allow_nested_workbench: true,
            allow_chrome_collapse: true,
            closed_history_limit: 50,
            main_window_last_tab_policy: LastTabPolicy::PreventClose,
            secondary_window_last_tab_policy: LastTabPolicy::CloseWindow,
            close_activation_order: CloseActivationOrder::PreviousSibling,
            drag: DragPolicy::default(),
            vertical_tabs: false,
            vertical_strip_pinned: true,
            vertical_strip_width_dp: DEFAULT_VERTICAL_STRIP_WIDTH_DP,
        }
    }
}

impl WorkspacePolicy {
    pub const fn last_tab_policy(&self, is_main_window: bool) -> LastTabPolicy {
        if is_main_window {
            self.main_window_last_tab_policy
        } else {
            self.secondary_window_last_tab_policy
        }
    }

    #[must_use]
    pub fn clamped_vertical_strip_width_dp(&self) -> f32 {
        if self.vertical_strip_width_dp.is_finite() {
            self.vertical_strip_width_dp
                .clamp(MIN_VERTICAL_STRIP_WIDTH_DP, MAX_VERTICAL_STRIP_WIDTH_DP)
        } else {
            DEFAULT_VERTICAL_STRIP_WIDTH_DP
        }
    }

    pub fn set_vertical_strip_width_dp(&mut self, width_dp: f32) {
        self.vertical_strip_width_dp = if width_dp.is_finite() {
            width_dp.clamp(MIN_VERTICAL_STRIP_WIDTH_DP, MAX_VERTICAL_STRIP_WIDTH_DP)
        } else {
            DEFAULT_VERTICAL_STRIP_WIDTH_DP
        };
    }

    #[must_use]
    pub fn effective_vertical_strip_width_dp(&self) -> f32 {
        if !self.vertical_tabs {
            0.0
        } else if !self.vertical_strip_pinned {
            COLLAPSED_VERTICAL_STRIP_WIDTH_DP
        } else {
            self.clamped_vertical_strip_width_dp()
        }
    }
}

const fn default_tab_reattach_margin() -> f64 {
    8.0
}

const fn default_live_dock_dwell_ms() -> u64 {
    crate::live_tab_drag::DEFAULT_LIVE_DOCK_DWELL_MS
}

const fn default_true() -> bool {
    true
}

const fn default_vertical_strip_width_dp() -> f32 {
    DEFAULT_VERTICAL_STRIP_WIDTH_DP
}
