// lang-allow: Showcase 真实自更新闭环集成层（包含中英文双语更新横幅标签）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use unbound_settings::{SettingsEvent, SettingsStore, SettingsViewState, UpdatePhaseState};
use unbound_updater_ui::{
    AppUpdaterConfig, AppUpdaterRuntime, BridgeEventOutcome, BridgeHostAction,
    ExternalUpdaterLaunchPlan, UpdateBannerSnapshot, UpdateSettingsBridge,
    UpdateStatusBadgeSnapshot, UpdaterBackend, UpdaterResult,
};
use unbound_widgets::update_banner::{UpdateBannerAction, UpdateBannerLabels, UpdateBannerState};
use unbound_widgets::update_status_badge::UpdateStatusBadgeState;

use unbound_app::Locale;

pub const SHOWCASE_RELEASE_REPO: &str = "unbound-ui/unbound-ui";
pub const SHOWCASE_APP_NAME: &str = "Unbound UI Showcase";
#[cfg(windows)]
pub const SHOWCASE_EXTERNAL_UPDATER_BIN: &str = "showcase-updater.exe";
#[cfg(not(windows))]
pub const SHOWCASE_EXTERNAL_UPDATER_BIN: &str = "showcase-updater";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BannerActionOutcome {
    None,
    Dismissed,
    OpenUpdatesSettings,
    RuntimeActionDispatched,
    RequestAppExit(ExternalUpdaterLaunchPlan),
}

#[derive(Debug, Clone)]
pub struct ShowcaseUpdater {
    bridge: UpdateSettingsBridge,
    banner_dismissed_signature: Option<String>,
    startup_auto_check_enabled: bool,
    exit_handoff_dispatched: Arc<AtomicBool>,
}

impl ShowcaseUpdater {
    #[must_use]
    pub fn default_config() -> AppUpdaterConfig {
        AppUpdaterConfig::new(
            SHOWCASE_RELEASE_REPO,
            SHOWCASE_APP_NAME,
            env!("SHOWCASE_APP_VERSION"),
            SHOWCASE_EXTERNAL_UPDATER_BIN,
        )
        .with_ed25519_public_key_hex(option_env!("UNBOUND_RELEASE_ED25519_PUBLIC_KEY_HEX"))
    }

    #[must_use]
    pub fn new_default() -> Self {
        let config = Self::default_config();
        let bridge = UpdateSettingsBridge::from_config_deferred(config).unwrap_or_else(|_| {
            let fallback = AppUpdaterConfig::new(
                SHOWCASE_RELEASE_REPO,
                SHOWCASE_APP_NAME,
                env!("SHOWCASE_APP_VERSION"),
                SHOWCASE_EXTERNAL_UPDATER_BIN,
            )
            .with_ed25519_public_key_hex(option_env!("UNBOUND_RELEASE_ED25519_PUBLIC_KEY_HEX"))
            .with_lifecycle_flags(false, false, true);
            UpdateSettingsBridge::from_config_deferred(fallback)
                .expect("fallback AppUpdaterConfig should initialize")
        });
        Self {
            bridge,
            banner_dismissed_signature: None,
            startup_auto_check_enabled: false,
            exit_handoff_dispatched: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn with_backend(
        config: AppUpdaterConfig,
        backend: Arc<dyn UpdaterBackend>,
    ) -> UpdaterResult<Self> {
        let auto_check = config.auto_check;
        let runtime = Arc::new(AppUpdaterRuntime::with_backend(config, backend)?);
        Ok(Self {
            bridge: UpdateSettingsBridge::new(runtime),
            banner_dismissed_signature: None,
            startup_auto_check_enabled: auto_check,
            exit_handoff_dispatched: Arc::new(AtomicBool::new(false)),
        })
    }

    #[must_use]
    pub const fn with_startup_auto_check(mut self, enabled: bool) -> Self {
        self.startup_auto_check_enabled = enabled;
        self
    }

    #[must_use]
    pub fn bridge(&self) -> &UpdateSettingsBridge {
        &self.bridge
    }

    #[must_use]
    pub fn runtime(&self) -> &Arc<AppUpdaterRuntime> {
        self.bridge.runtime()
    }

    pub fn on_startup(&self, view_state: &mut SettingsViewState) -> bool {
        let _ = self.bridge.hydrate_in_background();
        self.bridge.sync(view_state);
        if self.startup_auto_check_enabled {
            let started = self.bridge.maybe_trigger_startup_auto_check();
            self.bridge.sync(view_state);
            started
        } else {
            false
        }
    }

    pub fn sync_to_settings(&mut self, view_state: &mut SettingsViewState) -> bool {
        let prev_updates = view_state.updates_runtime.clone();
        let prev_network_status = view_state.network_draft.connectivity_status.clone();
        let prev_probing = view_state.network_draft.probing_all;
        let prev_detected_proxy = view_state.network_draft.proxy.detected_system_proxy.clone();
        let prev_probe_statuses: Vec<_> = view_state
            .network_draft
            .mirror_rules
            .iter()
            .map(|r| (r.id.clone(), r.probe_status.clone()))
            .collect();

        self.bridge.sync(view_state);

        let current_sig = banner_signature(&self.bridge.banner_snapshot());
        if current_sig.is_none() {
            self.banner_dismissed_signature = None;
        }

        let next_probe_statuses: Vec<_> = view_state
            .network_draft
            .mirror_rules
            .iter()
            .map(|r| (r.id.clone(), r.probe_status.clone()))
            .collect();

        view_state.updates_runtime != prev_updates
            || view_state.network_draft.connectivity_status != prev_network_status
            || view_state.network_draft.probing_all != prev_probing
            || view_state.network_draft.proxy.detected_system_proxy != prev_detected_proxy
            || next_probe_statuses != prev_probe_statuses
    }

    pub fn handle_settings_event(
        &mut self,
        event: &SettingsEvent,
        store: &mut SettingsStore,
        view_state: &mut SettingsViewState,
    ) -> BridgeEventOutcome {
        let outcome = self.bridge.handle_event(event, store, view_state);
        if matches!(
            outcome,
            BridgeEventOutcome::HostAction(BridgeHostAction::RequestAppExitAfterHandoff(_))
        ) {
            let _ = self.exit_handoff_dispatched.swap(true, Ordering::AcqRel);
        }
        if matches!(
            event,
            SettingsEvent::UpdateCheckRequested
                | SettingsEvent::UpdateDownloadRequested
                | SettingsEvent::UpdateResumeRequested
                | SettingsEvent::UpdateInstallLocalPackageRequested { .. }
        ) {
            self.banner_dismissed_signature = None;
        }
        outcome
    }

    #[must_use]
    pub fn active_banner_state(&self) -> Option<UpdateBannerState> {
        let snapshot = self.bridge.banner_snapshot();
        if matches!(snapshot, UpdateBannerSnapshot::Available { .. }) {
            return None;
        }
        let sig = banner_signature(&snapshot)?;
        if self.banner_dismissed_signature.as_deref() == Some(sig.as_str()) {
            return None;
        }
        banner_snapshot_to_widget_state(&snapshot)
    }

    #[must_use]
    pub fn active_banner_state_in_updates_page(
        &self,
        in_updates_page: bool,
    ) -> Option<UpdateBannerState> {
        if in_updates_page {
            return None;
        }
        self.active_banner_state()
    }

    #[must_use]
    pub fn is_background_download(&self) -> bool {
        self.bridge.is_background_download()
    }

    #[must_use]
    pub fn active_badge_state(&self, anim_phase: f32) -> UpdateStatusBadgeState {
        badge_snapshot_to_widget_state(&self.bridge.badge_snapshot(), anim_phase)
    }

    #[must_use]
    pub fn available_version_tag(&self) -> Option<String> {
        match self.bridge.badge_snapshot() {
            UpdateStatusBadgeSnapshot::AvailableDot { target_version } => {
                Some(format_version_tag(&target_version))
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn badge_tooltip_text(
        &self,
        phase: &UpdatePhaseState,
        labels: UpdateBadgeTooltipLabels<'_>,
    ) -> String {
        match self.bridge.badge_snapshot() {
            UpdateStatusBadgeSnapshot::AvailableDot { target_version } => {
                let tag = format_version_tag(&target_version);
                let tag_opt = (!tag.is_empty()).then_some(tag.as_str());
                update_hint_tooltip_text(tag_opt, labels.available, labels.generic)
            }
            UpdateStatusBadgeSnapshot::Progress {
                progress_percent, ..
            } => {
                let raw_version = match phase {
                    UpdatePhaseState::Downloading { target_version, .. }
                    | UpdatePhaseState::Paused { target_version, .. }
                    | UpdatePhaseState::Verifying { target_version }
                    | UpdatePhaseState::Staging { target_version } => target_version.as_str(),
                    _ => "",
                };
                let tag = format_version_tag(raw_version);
                let base_label = if self.bridge.is_background_download() {
                    labels.downloading_background
                } else {
                    labels.downloading_manual
                };
                match (tag.is_empty(), progress_percent) {
                    (false, Some(pct)) => format!("{tag} · {base_label} ({pct}%)"),
                    (false, None) => format!("{tag} · {base_label}"),
                    (true, Some(pct)) => format!("{base_label} ({pct}%)"),
                    (true, None) => base_label.to_owned(),
                }
            }
            UpdateStatusBadgeSnapshot::ReadyToRestart { .. } => {
                let raw_version = match self.bridge.banner_snapshot() {
                    UpdateBannerSnapshot::ReadyToRestart { target_version, .. } => target_version,
                    _ => match phase {
                        UpdatePhaseState::ReadyToRestart { target_version, .. } => {
                            target_version.clone()
                        }
                        _ => self
                            .runtime()
                            .staged_ready()
                            .map(|record| record.target_version)
                            .unwrap_or_default(),
                    },
                };
                let tag = format_version_tag(&raw_version);
                if tag.is_empty() {
                    labels.ready_to_restart.to_owned()
                } else {
                    format!("{tag} · {}", labels.ready_to_restart)
                }
            }
            UpdateStatusBadgeSnapshot::None | UpdateStatusBadgeSnapshot::Error => {
                labels.generic.to_owned()
            }
        }
    }

    pub fn handle_banner_action(
        &mut self,
        action: UpdateBannerAction,
        store: &mut SettingsStore,
        view_state: &mut SettingsViewState,
    ) -> BannerActionOutcome {
        let snapshot = self.bridge.banner_snapshot();
        match action {
            UpdateBannerAction::Dismiss | UpdateBannerAction::Secondary => {
                self.banner_dismissed_signature = banner_signature(&snapshot);
                BannerActionOutcome::Dismissed
            }
            UpdateBannerAction::Primary => match snapshot {
                UpdateBannerSnapshot::Hidden => BannerActionOutcome::None,
                UpdateBannerSnapshot::Available {
                    managed_readonly: true,
                    ..
                } => BannerActionOutcome::OpenUpdatesSettings,
                UpdateBannerSnapshot::Available {
                    managed_readonly: false,
                    ..
                } => {
                    let _ = self.handle_settings_event(
                        &SettingsEvent::UpdateDownloadRequested,
                        store,
                        view_state,
                    );
                    BannerActionOutcome::RuntimeActionDispatched
                }
                UpdateBannerSnapshot::Downloading { .. } => {
                    let _ = self.handle_settings_event(
                        &SettingsEvent::UpdateCancelRequested,
                        store,
                        view_state,
                    );
                    BannerActionOutcome::RuntimeActionDispatched
                }
                UpdateBannerSnapshot::ReadyToRestart { .. } => {
                    match self.handle_settings_event(
                        &SettingsEvent::UpdateRestartNowRequested,
                        store,
                        view_state,
                    ) {
                        BridgeEventOutcome::HostAction(
                            BridgeHostAction::RequestAppExitAfterHandoff(plan),
                        ) => BannerActionOutcome::RequestAppExit(plan),
                        _ => BannerActionOutcome::RuntimeActionDispatched,
                    }
                }
                UpdateBannerSnapshot::Failed { can_resume, .. } => {
                    let evt = if can_resume {
                        SettingsEvent::UpdateResumeRequested
                    } else {
                        SettingsEvent::UpdateCheckRequested
                    };
                    let _ = self.handle_settings_event(&evt, store, view_state);
                    BannerActionOutcome::RuntimeActionDispatched
                }
            },
        }
    }

    pub fn on_exit(&self) -> UpdaterResult<Option<ExternalUpdaterLaunchPlan>> {
        if self.exit_handoff_dispatched.swap(true, Ordering::AcqRel) {
            return Ok(None);
        }
        self.bridge.on_exit()
    }
}

#[must_use]
pub fn banner_snapshot_to_widget_state(
    snapshot: &UpdateBannerSnapshot,
) -> Option<UpdateBannerState> {
    match snapshot {
        UpdateBannerSnapshot::Hidden => None,
        UpdateBannerSnapshot::Available {
            target_version,
            download_bytes,
            full_package_bytes,
            is_incremental,
            managed_readonly,
        } => {
            let summary = if *managed_readonly {
                Some(String::from("Managed install — download manually"))
            } else if *download_bytes > 0 && *is_incremental && *full_package_bytes > 0 {
                Some(format!(
                    "Delta {} (full {})",
                    format_compact_bytes(*download_bytes),
                    format_compact_bytes(*full_package_bytes)
                ))
            } else if *download_bytes > 0 {
                Some(format_compact_bytes(*download_bytes))
            } else {
                None
            };
            Some(UpdateBannerState::Available {
                version: format_version_tag(target_version),
                summary,
            })
        }
        UpdateBannerSnapshot::Downloading {
            target_version,
            progress_percent,
            paused,
            stage_detail,
        } => {
            let detail = if *paused {
                Some(String::from("Paused"))
            } else if !stage_detail.trim().is_empty() {
                Some(stage_detail.clone())
            } else {
                progress_percent.map(|pct| format!("{pct}%"))
            };
            Some(UpdateBannerState::Downloading {
                version: format_version_tag(target_version),
                progress: progress_percent.map(|pct| f32::from(pct.min(100)) / 100.0),
                detail,
            })
        }
        UpdateBannerSnapshot::ReadyToRestart {
            target_version,
            requires_elevation,
        } => {
            let version = if *requires_elevation {
                format!("{} (Admin)", format_version_tag(target_version))
            } else {
                format_version_tag(target_version)
            };
            Some(UpdateBannerState::ReadyToRestart { version })
        }
        UpdateBannerSnapshot::Failed { summary, .. } => Some(UpdateBannerState::Failed {
            reason: summary.clone(),
        }),
    }
}

#[must_use]
pub fn badge_snapshot_to_widget_state(
    snapshot: &UpdateStatusBadgeSnapshot,
    anim_phase: f32,
) -> UpdateStatusBadgeState {
    match snapshot {
        UpdateStatusBadgeSnapshot::None => UpdateStatusBadgeState::Hidden,
        UpdateStatusBadgeSnapshot::AvailableDot { .. } => UpdateStatusBadgeState::AvailableDot,
        UpdateStatusBadgeSnapshot::Progress {
            progress_percent, ..
        } => UpdateStatusBadgeState::Downloading {
            progress: progress_percent.map(|pct| f32::from(pct.min(100)) / 100.0),
            phase: anim_phase.rem_euclid(1.0),
        },
        UpdateStatusBadgeSnapshot::ReadyToRestart { .. } => UpdateStatusBadgeState::ReadyToRestart,
        UpdateStatusBadgeSnapshot::Error => UpdateStatusBadgeState::Failed,
    }
}

#[must_use]
pub fn localized_banner_labels(locale: Locale, managed_readonly: bool) -> UpdateBannerLabels {
    match locale {
        Locale::EnUs | Locale::JaJp | Locale::KoKr | Locale::DeDe | Locale::FrFr => {
            let mut labels = UpdateBannerLabels::default();
            if managed_readonly {
                labels.action_update = String::from("View details");
            }
            labels
        }
        Locale::ZhCn | Locale::ZhTw => UpdateBannerLabels {
            available_prefix: String::from("发现新版本"),
            downloading_prefix: String::from("正在下载更新"),
            ready_prefix: String::from("更新已就绪"),
            failed_prefix: String::from("更新失败"),
            action_update: if managed_readonly {
                String::from("查看详情")
            } else {
                String::from("立即更新")
            },
            action_cancel: String::from("取消"),
            action_restart: String::from("立即重启"),
            action_retry: String::from("重试"),
            action_later: String::from("稍后"),
            action_dismiss: String::from("关闭"),
        },
    }
}

pub fn open_external_url(url: &str) {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", trimmed])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(trimmed).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(trimmed).spawn();
    }
}

fn banner_signature(snapshot: &UpdateBannerSnapshot) -> Option<String> {
    match snapshot {
        UpdateBannerSnapshot::Hidden => None,
        UpdateBannerSnapshot::Available {
            target_version,
            managed_readonly,
            ..
        } => Some(format!("avail:{target_version}:{managed_readonly}")),
        UpdateBannerSnapshot::Downloading { target_version, .. } => {
            Some(format!("dl:{target_version}"))
        }
        UpdateBannerSnapshot::ReadyToRestart { target_version, .. } => {
            Some(format!("ready:{target_version}"))
        }
        UpdateBannerSnapshot::Failed { summary, .. } => Some(format!("fail:{summary}")),
    }
}

fn format_version_tag(version: &str) -> String {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        String::new()
    } else if trimmed.starts_with('v') || trimmed.starts_with('V') {
        trimmed.to_owned()
    } else {
        format!("v{trimmed}")
    }
}

#[derive(Debug, Clone, Copy)]
pub struct UpdateBadgeTooltipLabels<'a> {
    pub available: &'a str,
    pub downloading_background: &'a str,
    pub downloading_manual: &'a str,
    pub ready_to_restart: &'a str,
    pub generic: &'a str,
}

#[must_use]
pub fn update_hint_tooltip_text(
    version_tag: Option<&str>,
    available_label: &str,
    idle_label: &str,
) -> String {
    version_tag.map_or_else(
        || idle_label.to_owned(),
        |tag| format!("{tag} · {available_label}"),
    )
}

fn format_compact_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.0} KB", bytes as f64 / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::ShowcaseUpdater;

    #[test]
    fn active_banner_state_in_updates_page_suppresses_when_viewing_updates() {
        let updater = ShowcaseUpdater::new_default();
        assert_eq!(updater.active_banner_state_in_updates_page(true), None);
        assert_eq!(
            updater.active_banner_state_in_updates_page(false),
            updater.active_banner_state()
        );
    }
}
