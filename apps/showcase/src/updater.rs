//! lang-allow: Showcase 真实自更新闭环集成层（包含中英文双语更新横幅标签）。
//!
//! 本模块将 Layer 2 `unbound-updater`（[`AppUpdaterRuntime`] + [`UpdateSettingsBridge`]）
//! 接入 Showcase 桌面宿主，负责：
//! - 构造面向公开仓库 `unbound-ui/unbound-ui` Releases 的真实更新配置与运行时；
//! - 将设置页 `SettingsEvent::Network*` / `Update*` 事件转发给 [`UpdateSettingsBridge`]，
//!   并将后台线程进度、镜像测速、代理热重载与安装权限形态投影回 `SettingsViewState`；
//! - 将运行时的 [`UpdateBannerSnapshot`] / [`UpdateStatusBadgeSnapshot`] 投影为纯视图
//!   `UpdateBannerState` / `UpdateStatusBadgeState`，供主壳层顶部横幅与侧边栏徽标绘制；
//! - 处理启动自动检查（`maybe_trigger_startup_auto_check`）与应用正常退出时的延迟交接（`on_exit`）；
//! - 严格独立于 `Components` 页更新沙箱（`update_sandbox.rs`），不共享任何状态字段。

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

/// Showcase 公开 GitHub 发布仓库标识。
pub const SHOWCASE_RELEASE_REPO: &str = "unbound-ui/unbound-ui";
/// Showcase 应用标识名称。
pub const SHOWCASE_APP_NAME: &str = "Unbound UI Showcase";
/// Showcase 伴生外部更新器可执行文件名。
#[cfg(windows)]
pub const SHOWCASE_EXTERNAL_UPDATER_BIN: &str = "showcase-updater.exe";
/// Showcase 伴生外部更新器可执行文件名。
#[cfg(not(windows))]
pub const SHOWCASE_EXTERNAL_UPDATER_BIN: &str = "showcase-updater";

/// 主壳层全局更新横幅点击动作的处理结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BannerActionOutcome {
    /// 未触发可见变更。
    None,
    /// 横幅已被当前会话收起（隐藏直到出现新阶段或新版本）。
    Dismissed,
    /// 需要跳转到设置页的 `Updates` 模块查看详情或手动下载。
    OpenUpdatesSettings,
    /// 已启动下载、重试或取消操作，状态已更新。
    RuntimeActionDispatched,
    /// 已成功拉起外部更新器，请求宿主立即优雅退出主进程。
    RequestAppExit(ExternalUpdaterLaunchPlan),
}

/// Showcase 主壳层持有的真实应用自更新控制器。
///
/// 封装 [`UpdateSettingsBridge`] 与当前会话横幅收起状态；测试可通过
/// [`ShowcaseUpdater::with_backend`] 注入确定性离线 [`UpdaterBackend`] 验证完整闭环。
#[derive(Debug, Clone)]
pub struct ShowcaseUpdater {
    bridge: UpdateSettingsBridge,
    banner_dismissed_signature: Option<String>,
    startup_auto_check_enabled: bool,
    exit_handoff_dispatched: Arc<AtomicBool>,
}

impl ShowcaseUpdater {
    /// 构造 Showcase 生产环境的默认 [`AppUpdaterConfig`]。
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

    /// 使用默认生产后端构造 Showcase 实时更新控制器。
    ///
    /// 注意：默认禁用无头单测下的真实外网自动检查；窗口启动路径可通过
    /// [`Self::with_startup_auto_check`] 开启启动自动检查。
    #[must_use]
    pub fn new_default() -> Self {
        let config = Self::default_config();
        let bridge = UpdateSettingsBridge::from_config_deferred(config).unwrap_or_else(|_| {
            // 默认配置仅使用本地路径推导与内存状态，理论上不会失败；兜底回退最小配置。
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

    /// 使用自定义配置与自定义后端构造更新控制器（供确定性集成测试使用）。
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

    /// 启用或禁用启动阶段自动检查触发（桌面窗口运行模式开启，离屏截图/无头单测默认关闭）。
    #[must_use]
    pub const fn with_startup_auto_check(mut self, enabled: bool) -> Self {
        self.startup_auto_check_enabled = enabled;
        self
    }

    /// 返回底层 [`UpdateSettingsBridge`] 引用。
    #[must_use]
    pub fn bridge(&self) -> &UpdateSettingsBridge {
        &self.bridge
    }

    /// 返回底层 [`AppUpdaterRuntime`] 引用。
    #[must_use]
    pub fn runtime(&self) -> &Arc<AppUpdaterRuntime> {
        self.bridge.runtime()
    }

    /// 在应用初始化阶段启动后台磁盘水合、同步初始状态，并按开关幂等触发启动 `auto_check`。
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

    /// 将后台线程最新状态投影同步回 [`SettingsViewState`]；若阶段有变化返回 `true`。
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

        // 若更新横幅进入与上次收起不同的新阶段/版本，自动重新显现。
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

    /// 将设置页解码出的 [`SettingsEvent`] 路由至 [`UpdateSettingsBridge`]。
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

    /// 返回当前主壳层全局 `UpdateBanner` 的纯视图状态（若已收起或 `Hidden` 返回 `None`）。
    ///
    /// 遵循 ADR-0121 视觉克制分层：
    /// - 「仅发现可用更新」、后台静默自动下载/校验/暂存期及后台静默失败均由侧边栏
    ///   `UpdateStatusBadge` 接管，全宽横幅保持隐藏；
    /// - 仅在用户主动发起下载、更新包就绪待重启（`ReadyToRestart`）或前台更新失败等
    ///   需要行动的阶段呈现全宽横幅。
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

    /// 当用户已处于「更新」设置页时抑制全局横幅，保持单一反馈源（BG-14 降级方案）。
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

    /// 返回当前是否正在执行后台静默自动下载（含退避等待期）。
    #[must_use]
    pub fn is_background_download(&self) -> bool {
        self.bridge.is_background_download()
    }

    /// 返回当前主壳层侧边栏/顶栏 `UpdateStatusBadge` 的纯视图状态。
    #[must_use]
    pub fn active_badge_state(&self, anim_phase: f32) -> UpdateStatusBadgeState {
        badge_snapshot_to_widget_state(&self.bridge.badge_snapshot(), anim_phase)
    }

    /// 返回当前可用更新提示的版本标签（覆盖正常 `Available` 与后台静默失败降级后的 `AvailableDot`）。
    ///
    /// 供侧边栏 `UpdateStatusBadge` 的悬停 Tooltip 展示具体版本，避免用户在只看到
    /// 一枚小圆点时无从判断这条提示到底意味着什么。返回值复用 [`format_version_tag`]，
    /// 与横幅保持同一种 `vX.Y.Z` 写法，禁止在调用方二次拼接前缀。
    #[must_use]
    pub fn available_version_tag(&self) -> Option<String> {
        match self.bridge.badge_snapshot() {
            UpdateStatusBadgeSnapshot::AvailableDot { target_version } => {
                Some(format_version_tag(&target_version))
            }
            _ => None,
        }
    }

    /// 根据当前徽标快照、运行时阶段与本地化文案构造侧边栏更新徽标悬停 Tooltip（ADR-0121）。
    ///
    /// - `AvailableDot`（含后台静默失败降级）：展示 `vX.Y.Z · <available>`；
    /// - `Progress`（含后台自动下载与前台手动下载）：清晰呈现目标版本与实时百分比；
    /// - `ReadyToRestart`：展示 `vX.Y.Z · <ready_to_restart>`；
    /// - 其它阶段回退为通用提示文案。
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

    /// 处理主壳层全局 `UpdateBanner` 的主/次/关闭按钮点击。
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

    /// 宿主正常退出临界区调用（进程生命周期内幂等，仅触发一次）：
    /// 若用户开启了 `apply_on_exit` 且存在已暂存待应用事务，拉起伴生外部更新器 `showcase-updater`。
    pub fn on_exit(&self) -> UpdaterResult<Option<ExternalUpdaterLaunchPlan>> {
        if self.exit_handoff_dispatched.swap(true, Ordering::AcqRel) {
            return Ok(None);
        }
        self.bridge.on_exit()
    }
}

/// 将 [`UpdateBannerSnapshot`] 投影为 `unbound-widgets` 的 [`UpdateBannerState`]。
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

/// 将 [`UpdateStatusBadgeSnapshot`] 投影为 `unbound-widgets` 的 [`UpdateStatusBadgeState`]。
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

/// 根据当前语言与只读受管标志构造主壳层 `UpdateBannerLabels`。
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

/// 使用当前平台默认浏览器打开经过协议校验的 HTTPS/HTTP 链接（静默忽略不可用环境）。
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

/// 侧边栏更新提示徽标悬停 Tooltip 所需的本地化文案槽位（ADR-0121）。
#[derive(Debug, Clone, Copy)]
pub struct UpdateBadgeTooltipLabels<'a> {
    /// 发现可用更新（或后台静默失败降级回小圆点）时的提示文案。
    pub available: &'a str,
    /// 后台静默自动下载进行中的提示文案。
    pub downloading_background: &'a str,
    /// 前台手动下载进行中的提示文案。
    pub downloading_manual: &'a str,
    /// 更新已就绪待重启时的提示文案。
    pub ready_to_restart: &'a str,
    /// 其它阶段回退的通用提示文案。
    pub generic: &'a str,
}

/// 构造更新提示徽标的悬停 Tooltip 文案。
///
/// 可用更新阶段带出已格式化的版本标签，让用户在看不清小圆点含义时也能一眼知道
/// 「有什么新东西」；其它阶段回退为通用提示文案（ADR-0121）。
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
