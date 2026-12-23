//! Non-invasive Showcase integration demo for `unbound_ui::surfaces`.
//!
//! Demonstrates how a host application can mount the four carrier-agnostic
//! built-in surfaces and the direct shortcuts navigation entry without
//! modifying `WorkspaceWindowShell` or occupying the default tab strip:
//! - `TaskCenter` sharing the single source of truth `TaskHudState`;
//! - `HistoryPanel` toggling between `Embedded` and `Floating` modes;
//! - `PerformanceCenter` with extension KPI and in-memory experiment flags;
//! - `CommandPaletteHost` overlay with focus restoration;
//! - `SettingsController::open_shortcuts_page` direct navigation helper.

use unbound_app::performance::TelemetryConsumers;
use unbound_app::{Locale, PlatformKey, ViewBuilder};
use unbound_ui::settings::SettingsController;
use unbound_ui::surfaces::command_palette::{
    CommandPaletteHost, CommandPaletteHostEvent, render_command_palette_overlay,
};
use unbound_ui::surfaces::history_panel::{
    HistoryPanelMode, HistoryPanelViewConfig, HistoryPanelViewState, render_history_panel_view,
    topology_undo_to_history_snapshot,
};
use unbound_ui::surfaces::perf_center::{
    NoopPerformanceCenterHooks, PerfCenterSnapshot, PerfExperimentFlag, PerfExtensionKpi,
    PerformanceCenterViewConfig, PerformanceCenterViewState, render_performance_center_view,
};
use unbound_ui::surfaces::task_center::{
    TaskCenterViewConfig, TaskCenterViewState, render_task_center_view,
};
use unbound_ui::surfaces::{BuiltinSurfaceDescriptor, BuiltinSurfaceId};
use unbound_widgets::performance_monitor::telemetry_types::TelemetryMode;
use unbound_widgets::{Command, PerformanceSnapshot, TaskHudState};
use unbound_workspace::undo::{DEFAULT_TOPOLOGY_UNDO_LIMIT, TopologyUndoStack};

/// Default history panel root key for the Showcase demo.
pub const SURFACES_DEMO_HISTORY_KEY: u64 = 0x5348_5355_5246_0100;
/// History domain identifier for the topology undo projection demo.
pub const SURFACES_DEMO_HISTORY_DOMAIN: &str = "showcase.topology";

/// Combined in-memory state for the non-invasive built-in surfaces demo.
#[derive(Clone, Debug)]
pub struct SurfacesDemoState {
    /// Shared single source of truth used by both `TaskHud` and `TaskCenter`.
    pub task_hud: TaskHudState,
    /// Transient view state for `TaskCenter`.
    pub task_center_view: TaskCenterViewState,
    /// Pure read-only topology undo stack projected into `HistoryPanel`.
    pub history_undo: TopologyUndoStack,
    /// Transient view state for `HistoryPanel` (`Embedded` / `Floating`).
    pub history_view: HistoryPanelViewState,
    /// Transient view state for `PerformanceCenter` (holds in-memory experiment flags).
    pub perf_view: PerformanceCenterViewState,
    /// Carrier-agnostic command palette overlay controller.
    pub command_palette: CommandPaletteHost,
    /// Monotonic epoch bumped whenever the projected history snapshot changes.
    pub history_epoch: u64,
}

impl Default for SurfacesDemoState {
    fn default() -> Self {
        Self::new()
    }
}

impl SurfacesDemoState {
    /// Construct a new demo state with all four surfaces ready and zero shell occupation.
    #[must_use]
    pub fn new() -> Self {
        let flags = vec![PerfExperimentFlag::new(
            "showcase.surface_telemetry_sample",
            "Sample telemetry overlay",
            false,
        )];
        let commands = vec![
            Command::new(1, "Open Task Center", "Surfaces"),
            Command::new(2, "Toggle History Panel Mode", "Surfaces"),
            Command::new(3, "Open Performance Center", "Surfaces"),
            Command::new(4, "Open Keyboard Shortcuts Settings", "Settings"),
            Command::new(5, "Clear Completed Tasks", "Tasks")
                .with_disabled_reason("No completed tasks in demo"),
        ];
        Self {
            task_hud: TaskHudState::new(),
            task_center_view: TaskCenterViewState::new(),
            history_undo: TopologyUndoStack::new(DEFAULT_TOPOLOGY_UNDO_LIMIT),
            history_view: HistoryPanelViewState::embedded(),
            perf_view: PerformanceCenterViewState::new().with_experiment_flags(flags),
            command_palette: CommandPaletteHost::new(commands),
            history_epoch: 1,
        }
    }

    /// Return read-only descriptors for all seven built-in surface metadata entries.
    #[must_use]
    pub fn descriptors() -> Vec<BuiltinSurfaceDescriptor> {
        BuiltinSurfaceDescriptor::all()
    }

    /// Return the identifier of the four surfaces directly implemented by `unbound-surfaces`.
    #[must_use]
    pub const fn new_surface_ids() -> [BuiltinSurfaceId; 4] {
        BuiltinSurfaceId::NEW_SURFACES
    }

    /// Toggle `HistoryPanel` between `Embedded` and `Floating` modes.
    pub fn toggle_history_mode(&mut self) -> HistoryPanelMode {
        self.history_view.mode = match self.history_view.mode {
            HistoryPanelMode::Embedded => HistoryPanelMode::Floating,
            HistoryPanelMode::Floating => HistoryPanelMode::Embedded,
        };
        self.history_view.mode
    }

    /// Dispatch a keyboard event into the demo `CommandPaletteHost`.
    pub fn handle_command_palette_key(
        &mut self,
        key: &PlatformKey,
    ) -> Option<CommandPaletteHostEvent> {
        self.command_palette.handle_key(key)
    }

    /// Localized label for the shortcuts settings direct entry associated with `CommandPalette`.
    #[must_use]
    pub fn command_palette_open_shortcuts_label(&self) -> &'static str {
        self.command_palette.open_shortcuts_label()
    }
}

/// Navigate the host `SettingsController` directly to the Shortcuts page.
pub fn open_shortcuts_via_settings(controller: &mut SettingsController) {
    controller.open_shortcuts_page();
}

/// Render the `TaskCenter` demo bound directly to the shared `TaskHudState`.
pub fn render_demo_task_center(
    ui: &mut ViewBuilder<'_>,
    state: &SurfacesDemoState,
    locale: Locale,
) {
    let config = TaskCenterViewConfig::new();
    render_task_center_view(
        ui,
        &state.task_hud,
        &state.task_center_view,
        &config,
        locale,
    );
}

/// Render the `HistoryPanel` demo in its active mode (`Embedded` or `Floating`).
pub fn render_demo_history_panel(
    ui: &mut ViewBuilder<'_>,
    state: &SurfacesDemoState,
    locale: Locale,
) {
    let snapshot = topology_undo_to_history_snapshot(
        &state.history_undo,
        locale,
        SURFACES_DEMO_HISTORY_DOMAIN,
        state.history_epoch,
    );
    let config = HistoryPanelViewConfig::new(locale);
    render_history_panel_view(
        ui,
        SURFACES_DEMO_HISTORY_KEY,
        &config,
        &snapshot,
        &state.history_view,
    );
}

/// Render the `PerformanceCenter` demo with an extension KPI and in-memory experiment flags.
pub fn render_demo_performance_center(
    ui: &mut ViewBuilder<'_>,
    state: &SurfacesDemoState,
    performance: &PerformanceSnapshot,
    locale: Locale,
) {
    let ext_kpis = [PerfExtensionKpi::new(
        "showcase.demo_surfaces",
        "Mounted Surfaces",
        "4",
    )];
    let snapshot = PerfCenterSnapshot {
        mode: TelemetryMode::Live,
        consumers: TelemetryConsumers::default(),
        performance,
        ram_ledger: None,
        vram_ledger: None,
        incidents: &[],
        extension_kpis: &ext_kpis,
        extension_cards: &[],
    };
    let config = PerformanceCenterViewConfig::new(locale);
    let mut hooks = NoopPerformanceCenterHooks;
    render_performance_center_view(ui, &snapshot, &state.perf_view, &config, &mut hooks);
}

/// Render the `CommandPaletteHost` overlay (emits zero nodes while closed).
pub fn render_demo_command_palette_overlay(ui: &mut ViewBuilder<'_>, state: &SurfacesDemoState) {
    let _ = render_command_palette_overlay(ui, &state.command_palette);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_demo_state_defaults_and_mode_toggle() {
        let mut state = SurfacesDemoState::new();
        assert_eq!(SurfacesDemoState::new_surface_ids().len(), 4);
        assert_eq!(SurfacesDemoState::descriptors().len(), 7);
        assert_eq!(state.history_view.mode, HistoryPanelMode::Embedded);
        assert_eq!(state.toggle_history_mode(), HistoryPanelMode::Floating);
        assert_eq!(state.toggle_history_mode(), HistoryPanelMode::Embedded);
        assert!(!state.command_palette.is_open());
        assert_eq!(TelemetryMode::Live, TelemetryMode::Live);
    }

    #[test]
    fn command_palette_two_stage_escape_and_disabled_demo_entry() {
        let mut state = SurfacesDemoState::new();
        assert!(
            !state
                .command_palette_open_shortcuts_label()
                .trim()
                .is_empty()
        );

        state.command_palette.open(None);
        state.command_palette.set_query("clear completed");
        assert_eq!(state.command_palette.results().len(), 1);
        assert_eq!(
            state.handle_command_palette_key(&PlatformKey::Named("Enter".to_owned())),
            None
        );
        assert!(state.command_palette.is_open());

        let cleared = state.handle_command_palette_key(&PlatformKey::Named("Escape".to_owned()));
        assert_eq!(
            cleared,
            Some(CommandPaletteHostEvent::QueryChanged {
                query: String::new(),
            })
        );
        assert!(state.command_palette.is_open());

        let closed = state.handle_command_palette_key(&PlatformKey::Named("Escape".to_owned()));
        assert!(matches!(
            closed,
            Some(CommandPaletteHostEvent::Closed { .. })
        ));
        assert!(!state.command_palette.is_open());
    }
}
