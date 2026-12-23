//! 应用更新内置模块（通道选择、自动检查、下载进度卡、变更日志、手动链接与离线安装包）。

use unbound_abi::{Align, Dim, RawNodeDesc};
use unbound_app::settings::{SettingsIconSlot, SettingsPage, SettingsUpdateHero};
use unbound_app::{ViewBuilder, mix_key};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::SettingsStore;
use unbound_theme::typography;
use unbound_widgets::{
    AlertDesc, ButtonDesc, ButtonSize, ButtonVariant, PathPickerDesc, ProgressDesc, SelectDesc,
    Severity, SwitchDesc, TextInputDesc, WidgetIcon,
};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::{BuiltinSettingsModule, SettingsModuleId};
use crate::release_notes::{sanitize_release_notes_groups, sanitize_release_notes_markdown};
use crate::state::{
    UpdateChannel, UpdateDownloadLinks, UpdateInstallCapability, UpdatePhaseState,
    UpdateVerificationLevel,
};

use super::super::keys::*;
use super::super::overlays::DisabledAwareWidget;
use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 根据已下载字节、总字节与当前速率计算紧凑 ETA 字符串（纯 ASCII 单位，未知时返回 `"--"`）。
fn format_eta_human(downloaded_bytes: u64, total_bytes: Option<u64>, bytes_per_sec: u64) -> String {
    let Some(total) = total_bytes else {
        return "--".to_owned();
    };
    if bytes_per_sec == 0 || total <= downloaded_bytes {
        return "--".to_owned();
    }
    let remaining_bytes = total - downloaded_bytes;
    let secs = remaining_bytes.div_ceil(bytes_per_sec);
    if secs >= 3600 {
        let hours = secs / 3600;
        let mins = (secs % 3600) / 60;
        format!("{hours}h {mins:02}m")
    } else if secs >= 60 {
        let mins = secs / 60;
        let rem = secs % 60;
        format!("{mins}m {rem:02}s")
    } else {
        format!("{secs}s")
    }
}

/// 按槽位索引提取手动下载非空链接（`0 = mirror_url`, `1 = direct_url`, `2 = release_page_url`）。
pub(crate) fn resolve_download_link_slot(links: &UpdateDownloadLinks, slot: u32) -> Option<String> {
    let raw = match slot {
        0 => links.mirror_url.as_deref(),
        1 => links.direct_url.as_deref(),
        2 => links.release_page_url.as_deref(),
        _ => None,
    }?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// 解析本地离线安装包路径与可选 SHA-256 输入（优先读取视图草稿缓冲，回退状态持久化字段）。
pub(crate) fn resolve_local_package_inputs(
    _store: &SettingsStore,
    view_state: &SettingsViewState,
) -> (String, Option<String>) {
    let raw_path = if !view_state.local_package_path_input.trim().is_empty() {
        view_state.local_package_path_input.trim()
    } else {
        view_state.updates_runtime.local_package_path.trim()
    };
    let raw_sha = if !view_state.local_package_sha256_input.trim().is_empty() {
        view_state.local_package_sha256_input.trim()
    } else {
        view_state.updates_runtime.local_package_sha256.trim()
    };
    let sha = (!raw_sha.is_empty()).then(|| raw_sha.to_owned());
    (raw_path.to_owned(), sha)
}

/// 将增量省流百分比格式化为语义化 i18n 文案（如「增量省流 38%」/「Saved 38%」）。
pub(crate) fn format_saved_percent_label(strings: &SettingsStrings, saved_percent: u8) -> String {
    format!("{} {saved_percent}%", strings.updates_delta_saved_label)
}

/// 在 UI 层将上游英文 `downloading [<file>]` 状态映射为本地化文案（保持上游纯英文门禁）。
pub(crate) fn localize_stage_detail(raw: &str, strings: &SettingsStrings) -> String {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("downloading") {
        return strings.updates_stage_downloading_prefix.to_owned();
    }
    if let Some(rest) = trimmed
        .strip_prefix("downloading ")
        .or_else(|| trimmed.strip_prefix("Downloading "))
    {
        let file = rest.trim();
        if !file.is_empty() {
            return format!("{} {file}", strings.updates_stage_downloading_prefix);
        }
        return strings.updates_stage_downloading_prefix.to_owned();
    }
    trimmed.to_owned()
}

/// 格式化下载源展示标签；当 `active_source_count > 1` 时清晰展示多源并发态与主导源。
pub(crate) fn format_active_source_label(
    strings: &SettingsStrings,
    active_mirror_name: Option<&str>,
    active_source_count: Option<usize>,
) -> String {
    let main_name = active_mirror_name
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(strings.updates_mirror_direct);
    match active_source_count {
        Some(count) if count > 1 => strings.fmt_updates_multi_source_template(count, main_name),
        _ => main_name.to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_update_progress_card(
    col: &mut ViewBuilder<'_>,
    card_key: u64,
    strings: &SettingsStrings,
    icon: FluentIcon,
    title: &str,
    subtitle: &str,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    bytes_per_sec: Option<u64>,
    progress_percent: Option<u8>,
    active_mirror_name: Option<&str>,
    active_source_count: Option<usize>,
    active_delta: Option<&crate::state::UpdateDeltaSummary>,
    is_paused: bool,
) {
    let source_label = format_active_source_label(strings, active_mirror_name, active_source_count);
    let localized_stage = localize_stage_detail(subtitle, strings);
    let mut subtitle_parts = Vec::with_capacity(3);
    if !localized_stage.is_empty() {
        subtitle_parts.push(localized_stage);
    }
    subtitle_parts.push(source_label);
    if let Some(delta) = active_delta {
        if delta.is_incremental && delta.saved_percent() > 0 {
            subtitle_parts.push(format_saved_percent_label(strings, delta.saved_percent()));
        }
    }
    let combined_subtitle = subtitle_parts.join(" | ");

    col.settings_card(card_key, |card| {
        card.row_with_icon(
            mix_key(card_key, 0x1),
            icon,
            title,
            combined_subtitle,
            |_, _| {},
        );

        card.custom_row(mix_key(card_key, 0x5), |row| {
            let mut progress_layout = RawNodeDesc::container()
                .width(Dim::percent(100.0))
                .height(Dim::px(8.0));
            progress_layout.flex_shrink = 0.0;
            let progress_desc = match progress_percent {
                Some(pct) => ProgressDesc::new(Rect::ZERO)
                    .value(f32::from(pct.min(100)) / 100.0)
                    .with_label(title),
                None if is_paused => ProgressDesc::new(Rect::ZERO).value(0.0).with_label(title),
                None => ProgressDesc::new(Rect::ZERO)
                    .indeterminate()
                    .with_label(title),
            };
            row.add_with_layout(mix_key(card_key, 0x6), progress_layout, progress_desc);
        });

        card.custom_row(mix_key(card_key, 0x7), |row| {
            let total_str = total_bytes.map_or_else(|| "?".to_owned(), format_bytes_human);
            let pct_suffix = progress_percent
                .map(|p| format!(" ({p}%)"))
                .unwrap_or_default();
            let bytes_metric = format!(
                "{} / {total_str}{pct_suffix}",
                format_bytes_human(downloaded_bytes),
            );
            row.row_start(mix_key(card_key, 0x8), 16.0, |metrics| {
                metrics.text_primary(
                    mix_key(card_key, 0x9),
                    bytes_metric,
                    typography::font_size::CAPTION,
                    typography::weight::SEMIBOLD,
                );
                if let Some(bps) = bytes_per_sec {
                    metrics.text_muted(
                        mix_key(card_key, 0xA),
                        format!(
                            "{}: {}/s",
                            strings.updates_metric_speed,
                            format_bytes_human(bps)
                        ),
                        typography::font_size::CAPTION,
                    );
                    let eta_str = format_eta_human(downloaded_bytes, total_bytes, bps);
                    metrics.text_muted(
                        mix_key(card_key, 0xB),
                        format!("{}: {eta_str}", strings.updates_metric_eta),
                        typography::font_size::CAPTION,
                    );
                }
            });
        });
    });
}

fn render_updates_more_options_section(
    page: &mut SettingsPage<'_, '_>,
    mod_key: u64,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
) {
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let upd = &view_state.updates_runtime;
    let is_read_only = upd.install_capability == UpdateInstallCapability::ManagedReadOnly
        || matches!(upd.phase, UpdatePhaseState::ExternallyManaged { .. });
    let readonly_desc = match &upd.phase {
        UpdatePhaseState::ExternallyManaged { manager_hint } if !manager_hint.trim().is_empty() => {
            manager_hint.as_str()
        }
        _ => strings.updates_readonly_hint,
    };
    let auto_download_desc = if is_read_only {
        readonly_desc
    } else {
        strings.updates_auto_download_desc
    };
    let apply_on_exit_desc = if is_read_only { readonly_desc } else { "" };

    page.section(
        mix_key(mod_key, 0x40),
        strings.updates_more_options_section,
        |sec| {
            sec.card_highlighted(
                mix_key(mod_key, 0x41),
                SettingsIconSlot::fluent(FluentIcon::Tag),
                strings.updates_channel_label,
                "",
                hl("updates.channel"),
                |right, _| {
                    let mut options = vec![
                        strings.updates_channel_stable.to_owned(),
                        strings.updates_channel_preview.to_owned(),
                    ];
                    let custom_channel = match &upd.channel {
                        UpdateChannel::Custom(url) => {
                            let label = if url.trim().is_empty() {
                                "Custom".to_owned()
                            } else {
                                url.clone()
                            };
                            options.push(label);
                            Some(upd.channel.clone())
                        }
                        _ => None,
                    };
                    let selected = match &upd.channel {
                        UpdateChannel::Stable => 0,
                        UpdateChannel::Preview => 1,
                        UpdateChannel::Custom(_) => 2,
                    };
                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                    desc.initial_selection = Some(selected);
                    let auto_check = upd.auto_check;
                    let auto_download = upd.auto_download;
                    let apply_on_exit = upd.apply_on_exit;
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_UPDATE_CHANNEL_KEY, desc, move |idx| {
                            let channel = match idx {
                                1 => UpdateChannel::Preview,
                                2 => custom_channel.clone().unwrap_or(UpdateChannel::Stable),
                                _ => UpdateChannel::Stable,
                            };
                            SettingsEvent::UpdateSettingsChanged {
                                channel,
                                auto_check,
                                auto_download,
                                apply_on_exit,
                            }
                        });
                    });
                },
            );

            sec.toggle_card_highlighted(
                mix_key(mod_key, 0x42),
                SettingsIconSlot::fluent(FluentIcon::Refresh),
                strings.updates_auto_check_label,
                "",
                hl("updates.auto_check"),
                |right, _| {
                    let k = encode_action_key(KIND_UPDATE_AUTO_CHECK, 0);
                    let ev = SettingsEvent::UpdateSettingsChanged {
                        channel: upd.channel.clone(),
                        auto_check: !upd.auto_check,
                        auto_download: upd.auto_download,
                        apply_on_exit: upd.apply_on_exit,
                    };
                    right.unscoped(|ui| {
                        ui.bind_action(k, ev);
                        ui.switch(
                            k,
                            SwitchDesc::labeled("", upd.auto_check)
                                .with_state_labels(strings.toggle_on, strings.toggle_off),
                        );
                    });
                },
            );

            sec.toggle_card_highlighted(
                mix_key(mod_key, 0x44),
                SettingsIconSlot::fluent(FluentIcon::Download),
                strings.updates_auto_download_label,
                auto_download_desc,
                hl("updates.auto_download"),
                |right, _| {
                    let k = encode_action_key(KIND_UPDATE_AUTO_DOWNLOAD, 0);
                    let switch_desc = SwitchDesc::labeled("", upd.auto_download)
                        .with_state_labels(strings.toggle_on, strings.toggle_off);
                    right.unscoped(|ui| {
                        if is_read_only {
                            ui.add(
                                k,
                                DisabledAwareWidget {
                                    inner: switch_desc,
                                    disabled: true,
                                },
                            );
                        } else {
                            let ev = SettingsEvent::UpdateSettingsChanged {
                                channel: upd.channel.clone(),
                                auto_check: upd.auto_check,
                                auto_download: !upd.auto_download,
                                apply_on_exit: upd.apply_on_exit,
                            };
                            ui.bind_action(k, ev);
                            ui.switch(k, switch_desc);
                        }
                    });
                },
            );

            sec.toggle_card(
                mix_key(mod_key, 0x43),
                SettingsIconSlot::fluent(FluentIcon::Package),
                strings.updates_apply_on_exit_label,
                apply_on_exit_desc,
                |right, _| {
                    let k = encode_action_key(KIND_UPDATE_APPLY_ON_EXIT, 0);
                    let switch_desc = SwitchDesc::labeled("", upd.apply_on_exit)
                        .with_state_labels(strings.toggle_on, strings.toggle_off);
                    right.unscoped(|ui| {
                        if is_read_only {
                            ui.add(
                                k,
                                DisabledAwareWidget {
                                    inner: switch_desc,
                                    disabled: true,
                                },
                            );
                        } else {
                            let ev = SettingsEvent::UpdateSettingsChanged {
                                channel: upd.channel.clone(),
                                auto_check: upd.auto_check,
                                auto_download: upd.auto_download,
                                apply_on_exit: !upd.apply_on_exit,
                            };
                            ui.bind_action(k, ev);
                            ui.switch(k, switch_desc);
                        }
                    });
                },
            );
        },
    );
}

/// 渲染「更新（Updates）」内置模块（Win11 无框 `96px` Hero → 条件态详情块 → 「更多选项」分节 → 默认折叠本地包与手动下载 → 页脚插槽）。
#[expect(clippy::too_many_arguments)]
pub(super) fn render_updates_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    max_content_width: f32,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &crate::module::SettingsRegistry,
    strings: &SettingsStrings,
    locale: unbound_i18n::Locale,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x09da_7e00);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let upd = &view_state.updates_runtime;
    let is_busy = upd.phase.is_busy();
    let is_read_only = upd.install_capability == UpdateInstallCapability::ManagedReadOnly
        || matches!(upd.phase, UpdatePhaseState::ExternallyManaged { .. });

    // 1. 顶部 Win11 更新页无框 Hero 状态横幅（96×96px 状态大图标 + 18px/14px 居中状态 + 全状态纯文案强调色 Md 主按钮 + 零跳动）。
    let (hero_icon_slot, hero_title) = match &upd.phase {
        UpdatePhaseState::Idle => (
            SettingsIconSlot::fluent(FluentIcon::Sync),
            strings.updates_status_idle,
        ),
        UpdatePhaseState::Checking => (
            SettingsIconSlot::fluent(FluentIcon::Sync),
            strings.updates_status_checking,
        ),
        UpdatePhaseState::UpToDate => (
            SettingsIconSlot::status_ok(WidgetIcon::fluent(FluentIcon::Sync)),
            strings.updates_status_up_to_date,
        ),
        UpdatePhaseState::Available { .. } => (
            SettingsIconSlot::fluent(FluentIcon::Download),
            strings.updates_status_available,
        ),
        UpdatePhaseState::Downloading { .. } => (
            SettingsIconSlot::fluent(FluentIcon::Download),
            strings.updates_status_downloading,
        ),
        UpdatePhaseState::Paused { .. } => (
            SettingsIconSlot::status_warning(WidgetIcon::fluent(FluentIcon::Pause)),
            strings.updates_status_paused,
        ),
        UpdatePhaseState::Verifying { .. } => (
            SettingsIconSlot::fluent(FluentIcon::Shield),
            strings.updates_status_verifying,
        ),
        UpdatePhaseState::Staging { .. } => (
            SettingsIconSlot::fluent(FluentIcon::Package),
            strings.updates_status_staging,
        ),
        UpdatePhaseState::ReadyToRestart { .. } => (
            SettingsIconSlot::status_ok(WidgetIcon::fluent(FluentIcon::Refresh)),
            strings.updates_status_ready_restart,
        ),
        UpdatePhaseState::Failed { .. } => (
            SettingsIconSlot::status_error(WidgetIcon::fluent(FluentIcon::Sync)),
            strings.updates_status_failed,
        ),
        UpdatePhaseState::Cancelled => (
            SettingsIconSlot::status_warning(WidgetIcon::fluent(FluentIcon::Sync)),
            strings.updates_status_cancelled,
        ),
        UpdatePhaseState::ExternallyManaged { .. } => (
            SettingsIconSlot::status_warning(WidgetIcon::fluent(FluentIcon::Lock)),
            strings.updates_status_managed,
        ),
    };

    let ver_text = if upd.current_version.is_empty() {
        "-".to_owned()
    } else {
        upd.current_version.clone()
    };
    let checked_text = upd
        .last_checked_display
        .as_deref()
        .unwrap_or(strings.updates_never_checked);
    let summary_line = format!(
        "{}: {} | {}: {}",
        strings.updates_current_version_label,
        ver_text,
        strings.updates_last_checked_label,
        checked_text
    );

    let (primary_key, primary_label, primary_event, primary_disabled) = match &upd.phase {
        UpdatePhaseState::ReadyToRestart { .. } if !is_read_only => (
            encode_action_key(KIND_UPDATE_RESTART, 0),
            strings.updates_btn_restart_now,
            Some(SettingsEvent::UpdateRestartNowRequested),
            false,
        ),
        UpdatePhaseState::Available { .. } if !is_read_only => (
            encode_action_key(KIND_UPDATE_DOWNLOAD, 0),
            strings.updates_btn_download,
            Some(SettingsEvent::UpdateDownloadRequested),
            false,
        ),
        UpdatePhaseState::Downloading { .. } => (
            encode_action_key(KIND_UPDATE_PAUSE, 0),
            strings.updates_btn_pause,
            Some(SettingsEvent::UpdatePauseRequested),
            false,
        ),
        UpdatePhaseState::Paused { .. } if !is_read_only => (
            encode_action_key(KIND_UPDATE_RESUME, 0),
            strings.updates_btn_resume,
            Some(SettingsEvent::UpdateResumeRequested),
            false,
        ),
        UpdatePhaseState::Checking
        | UpdatePhaseState::Verifying { .. }
        | UpdatePhaseState::Staging { .. } => (
            encode_action_key(KIND_UPDATE_CHECK, 0),
            strings.updates_btn_check,
            None,
            true,
        ),
        UpdatePhaseState::Failed { can_resume, .. } if !is_read_only => {
            if *can_resume {
                (
                    encode_action_key(KIND_UPDATE_RESUME, 0),
                    strings.updates_btn_retry_download,
                    Some(SettingsEvent::UpdateResumeRequested),
                    false,
                )
            } else {
                (
                    encode_action_key(KIND_UPDATE_CHECK, 0),
                    strings.updates_btn_retry_check,
                    Some(SettingsEvent::UpdateCheckRequested),
                    false,
                )
            }
        }
        _ if is_read_only => (
            encode_action_key(KIND_UPDATE_CHECK, 0),
            strings.updates_status_managed,
            None,
            true,
        ),
        _ => (
            encode_action_key(KIND_UPDATE_CHECK, 0),
            strings.updates_btn_check,
            (!is_busy).then_some(SettingsEvent::UpdateCheckRequested),
            is_busy,
        ),
    };

    let hero_progress = match &upd.phase {
        UpdatePhaseState::Downloading {
            progress_percent: Some(pct),
            ..
        }
        | UpdatePhaseState::Paused {
            progress_percent: Some(pct),
            ..
        } => Some(f32::from(*pct) / 100.0),
        _ => None,
    };

    let hero_desc = SettingsUpdateHero::new(
        hero_icon_slot,
        hero_title,
        summary_line,
        primary_key,
        primary_label,
    )
    .with_checking(matches!(
        upd.phase,
        UpdatePhaseState::Checking
            | UpdatePhaseState::Verifying { .. }
            | UpdatePhaseState::Staging { .. }
    ))
    .with_progress(hero_progress)
    .with_primary_disabled(primary_disabled)
    .with_highlighted(hl("updates.check"));

    let has_local_unverified_warning = matches!(upd.phase, UpdatePhaseState::ReadyToRestart { .. })
        && upd.staged_verification_level == UpdateVerificationLevel::LocalUnverified;
    let has_conditional_detail = has_local_unverified_warning
        || matches!(
            upd.phase,
            UpdatePhaseState::Downloading { .. }
                | UpdatePhaseState::Paused { .. }
                | UpdatePhaseState::Failed { .. }
                | UpdatePhaseState::Available { .. }
        );

    // 区块 1：无框 96px Hero + 14px 底距直连条件态详情块（或在无条件详情块时直连「更多选项」分节）。
    // 外层 SettingsPage 已锁定 32px 跨节节奏。
    page.custom_block(mix_key(mod_key, 0x05), |top_band| {
        if let Some(ev) = primary_event {
            top_band.unscoped(|ui| {
                ui.bind_action(primary_key, ev);
            });
        }
        top_band.settings_update_hero_with_extras(
            mix_key(mod_key, 0x10),
            hero_desc,
            |secondary| match &upd.phase {
                UpdatePhaseState::Downloading { .. } | UpdatePhaseState::Paused { .. } => {
                    let cancel_event = if matches!(
                        &upd.phase,
                        UpdatePhaseState::Downloading {
                            downloaded_bytes, ..
                        } if *downloaded_bytes > 0
                    ) {
                        SettingsEvent::UpdateCancelConfirmRequested
                    } else {
                        SettingsEvent::UpdateCancelRequested
                    };
                    secondary.unscoped(|ui| {
                        ui.button_action(
                            encode_action_key(KIND_UPDATE_CANCEL, 0),
                            ButtonDesc::label(strings.updates_btn_cancel)
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Md),
                            cancel_event,
                        );
                    });
                }
                UpdatePhaseState::Failed {
                    can_resume: true, ..
                } if !is_read_only => {
                    secondary.unscoped(|ui| {
                        ui.button_action(
                            encode_action_key(KIND_UPDATE_CHECK, 0),
                            ButtonDesc::label(strings.updates_btn_retry_check)
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Md),
                            SettingsEvent::UpdateCheckRequested,
                        );
                    });
                }
                _ => {}
            },
            |extras| {
                // 只读 / 外部受管权限提示。
                if is_read_only {
                    let hint = match &upd.phase {
                        UpdatePhaseState::ExternallyManaged { manager_hint }
                            if !manager_hint.trim().is_empty() =>
                        {
                            manager_hint.as_str()
                        }
                        _ => strings.updates_readonly_hint,
                    };
                    extras.text_muted(mix_key(mod_key, 0x1A), hint, typography::font_size::CAPTION);
                }

                // ReadyToRestart UAC 提权提示。
                if let UpdatePhaseState::ReadyToRestart {
                    target_version,
                    requires_elevation,
                } = &upd.phase
                {
                    let ready_line = if *requires_elevation
                        || upd.install_capability == UpdateInstallCapability::RequiresElevationUac
                    {
                        format!("{target_version} — {}", strings.updates_uac_hint)
                    } else {
                        target_version.clone()
                    };
                    extras.text_muted(
                        mix_key(mod_key, 0x1B),
                        ready_line,
                        typography::font_size::CAPTION,
                    );
                }
            },
        );

        if has_conditional_detail {
            // 1.1 本地手动导入未校验远端哈希提示横幅（AlertDesc Warning InfoBar）。
            if has_local_unverified_warning {
                let mut alert_layout = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::AUTO);
                alert_layout.flex_shrink = 0.0;
                top_band.add_with_layout(
                    mix_key(mod_key, 0x17),
                    alert_layout,
                    AlertDesc::new(
                        Rect::ZERO,
                        Severity::Warning,
                        strings.updates_local_unverified_title,
                    )
                    .with_message(strings.updates_local_unverified_desc)
                    .copyable(false),
                );
            }

            // 1.2 独立下载进度状态卡（Downloading / Paused）。
            match &upd.phase {
                UpdatePhaseState::Downloading {
                    target_version,
                    downloaded_bytes,
                    total_bytes,
                    bytes_per_sec,
                    progress_percent,
                    stage_detail,
                    active_mirror_name,
                    active_source_count,
                } => {
                    render_update_progress_card(
                        top_band,
                        mix_key(mod_key, 0x18),
                        strings,
                        FluentIcon::Download,
                        &format!("{} {target_version}", strings.updates_progress_title),
                        stage_detail.as_str(),
                        *downloaded_bytes,
                        *total_bytes,
                        Some(*bytes_per_sec),
                        *progress_percent,
                        active_mirror_name.as_deref(),
                        *active_source_count,
                        upd.active_delta.as_ref(),
                        false,
                    );
                }
                UpdatePhaseState::Paused {
                    target_version,
                    downloaded_bytes,
                    total_bytes,
                    progress_percent,
                    active_mirror_name,
                } => {
                    render_update_progress_card(
                        top_band,
                        mix_key(mod_key, 0x18),
                        strings,
                        FluentIcon::Pause,
                        &format!("{} {target_version}", strings.updates_progress_paused_title),
                        strings.updates_status_paused_hint,
                        *downloaded_bytes,
                        *total_bytes,
                        None,
                        *progress_percent,
                        active_mirror_name.as_deref(),
                        None,
                        upd.active_delta.as_ref(),
                        true,
                    );
                }
                _ => {}
            }

            // 1.3 失败态错误卡组（AlertDesc InfoBar + 规范收编的网络设置标准设置卡操作位，消除裸飘小按钮）。
            if let UpdatePhaseState::Failed {
                summary,
                diagnostic_detail,
                is_network_related,
                can_resume,
                retry_count,
                active_mirror_name,
            } = &upd.phase
            {
                let mut msg_parts: Vec<String> = Vec::new();
                if *retry_count > 0 {
                    msg_parts.push(format!(
                        "{}: {}",
                        strings.updates_failed_retry_count, retry_count
                    ));
                }
                if let Some(mirror) = active_mirror_name
                    .as_deref()
                    .filter(|m| !m.trim().is_empty())
                {
                    msg_parts.push(format!(
                        "{}: {}",
                        strings.updates_metric_mirror,
                        mirror.trim()
                    ));
                }
                if *can_resume {
                    msg_parts.push(strings.updates_failed_can_resume_hint.to_owned());
                }
                if let Some(detail) = diagnostic_detail
                    .as_deref()
                    .filter(|d| !d.trim().is_empty())
                {
                    msg_parts.push(detail.trim().to_owned());
                }
                let message = msg_parts.join(" | ");

                top_band.settings_card_group(mix_key(mod_key, 0x1B0), |group| {
                    let mut alert_layout = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::AUTO);
                    alert_layout.flex_shrink = 0.0;
                    let mut alert_desc =
                        AlertDesc::new(Rect::ZERO, Severity::Error, summary.as_str());
                    if !message.is_empty() {
                        alert_desc = alert_desc.with_message(message);
                    }
                    group.custom_row(mix_key(mod_key, 0x1B1), |row| {
                        row.unscoped(|ui| {
                            ui.add_with_layout(mix_key(mod_key, 0x1C), alert_layout, alert_desc);
                        });
                    });

                    if *is_network_related || active_mirror_name.is_some() || *retry_count > 0 {
                        group.card(
                            mix_key(mod_key, 0x1E),
                            SettingsIconSlot::fluent(FluentIcon::Globe),
                            strings.network_title,
                            strings.network_description,
                            |right, _| {
                                right.unscoped(|ui| {
                                    ui.button_action(
                                        encode_action_key(KIND_UPDATE_OPEN_NETWORK, 0),
                                        ButtonDesc::label(strings.updates_btn_open_network)
                                            .variant(ButtonVariant::Secondary)
                                            .size(ButtonSize::Md),
                                        SettingsEvent::ModuleNavigated {
                                            module_id: SettingsModuleId::Builtin(
                                                BuiltinSettingsModule::Network,
                                            ),
                                            subpage_id: None,
                                        },
                                    );
                                });
                            },
                        );
                    }
                });
            }

            // 1.4 发现新版本时的增量收益展示 + 默认折叠的脱敏 Release Notes。
            if let UpdatePhaseState::Available {
                target_version,
                published_date,
                delta,
                release_notes,
                raw_release_notes,
            } = &upd.phase
            {
                let delta_title = if delta.is_incremental {
                    strings.updates_delta_title
                } else {
                    strings.updates_delta_full_title
                };
                let date_suffix = published_date
                    .as_deref()
                    .map(|d| format!(" ({d})"))
                    .unwrap_or_default();
                let delta_summary = if delta.is_incremental && delta.full_package_bytes > 0 {
                    format!(
                        "{target_version}{date_suffix} | {} / {} ({}, {} skipped)",
                        format_bytes_human(delta.download_bytes),
                        format_bytes_human(delta.full_package_bytes),
                        format_saved_percent_label(strings, delta.saved_percent()),
                        delta.skipped_components
                    )
                } else {
                    format!(
                        "{target_version}{date_suffix} | {}",
                        format_bytes_human(delta.download_bytes)
                    )
                };

                // 渲染前二次防呆净化器（纯内存确定性过滤）。
                let allowed_repo = upd.allowed_release_repo.as_deref();
                let sanitized_groups = if !release_notes.is_empty() {
                    sanitize_release_notes_groups(release_notes, allowed_repo)
                } else if let Some(raw_md) = raw_release_notes.as_deref() {
                    sanitize_release_notes_markdown(raw_md, allowed_repo)
                } else {
                    Vec::new()
                };

                top_band.settings_card_group(mix_key(mod_key, 0x20), |group| {
                    group.card(
                        mix_key(mod_key, 0x21),
                        SettingsIconSlot::fluent(FluentIcon::Package),
                        delta_title,
                        delta_summary,
                        |_, _| {},
                    );

                    group.custom_row(mix_key(mod_key, 0x22A), |row| {
                        row.unscoped(|ui| {
                            ui.bind_action(
                                SETTINGS_EXPANDER_RELEASE_NOTES_KEY,
                                SettingsEvent::UpdateReleaseNotesToggled(
                                    !upd.release_notes_expanded,
                                ),
                            );
                            ui.settings_expander_with_icon_slot(
                                SETTINGS_EXPANDER_RELEASE_NOTES_KEY,
                                SettingsIconSlot::fluent(FluentIcon::FileText),
                                strings.updates_release_notes_title,
                                strings.updates_release_notes_subtitle,
                                upd.release_notes_expanded,
                                |body| {
                                    body.custom_row(mix_key(mod_key, 0x25), |notes_col| {
                                        if sanitized_groups.is_empty() {
                                            notes_col.text_muted(
                                                mix_key(mod_key, 0x26),
                                                strings.updates_release_notes_empty,
                                                typography::font_size::BODY,
                                            );
                                        } else {
                                            notes_col.col_stretch(
                                                mix_key(mod_key, 0x27),
                                                8.0,
                                                |list| {
                                                    for (g_idx, group) in
                                                        sanitized_groups.iter().enumerate()
                                                    {
                                                        let g_key =
                                                            mix_key(mod_key, 0x300 + g_idx as u64);
                                                        if !group.heading.is_empty() {
                                                            list.text_primary(
                                                                mix_key(g_key, 0x1),
                                                                group.heading.as_str(),
                                                                typography::font_size::BODY,
                                                                typography::weight::SEMIBOLD,
                                                            );
                                                        }
                                                        for (i_idx, item) in
                                                            group.items.iter().enumerate()
                                                        {
                                                            list.text_muted(
                                                                mix_key(g_key, 0x10 + i_idx as u64),
                                                                format!("- {item}"),
                                                                typography::font_size::CAPTION,
                                                            );
                                                        }
                                                    }
                                                },
                                            );
                                        }
                                    });
                                },
                            );
                        });
                    });
                });
            }
        } else {
            // 无条件态详情块时，Hero（14px 底距）直接衔接「更多选项（More options）」分节。
            top_band.settings_page_with_width(
                mix_key(mod_key, 0x3F),
                max_content_width,
                |top_page| {
                    render_updates_more_options_section(top_page, mod_key, view_state, strings);
                },
            );
        }
    });

    // 区块 2（当存在条件态详情块时，以 32px 跨节距衔接）：Win11「更多选项（More options）」分节。
    if has_conditional_detail {
        render_updates_more_options_section(page, mod_key, view_state, strings);
    }

    // 宿主扩展选项插槽始终位于外层 32px SettingsPage 上，避免落入 top_band 零间距列。
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Updates),
        store,
    );

    // 区块 3（32px 跨节距）：「手动下载链接」与默认折叠的「从本地安装包更新」同级 SettingsExpander 卡片组（3px 同节卡距）。
    let (effective_path, expected_sha256) = resolve_local_package_inputs(store, view_state);
    let install_disabled = is_busy || is_read_only || effective_path.is_empty();
    let show_manual_download =
        upd.download_links.has_any() || matches!(upd.phase, UpdatePhaseState::Failed { .. });
    let manual_expanded = upd.effective_manual_download_expanded();

    page.card_group(mix_key(mod_key, 0x28), |group| {
        if show_manual_download {
            group.custom_row(mix_key(mod_key, 0x281), |row| {
                row.unscoped(|ui| {
                    ui.bind_action(
                        SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY,
                        SettingsEvent::UpdateManualDownloadToggled(!manual_expanded),
                    );
                    ui.settings_expander_with_icon_slot(
                        SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY,
                        SettingsIconSlot::fluent(FluentIcon::Link),
                        strings.updates_manual_download_title,
                        strings.updates_manual_download_subtitle,
                        manual_expanded,
                        |body| {
                            let slots: [(u32, &str, Option<&str>); 3] = [
                                (
                                    0,
                                    strings.updates_link_mirror_label,
                                    upd.download_links.mirror_url.as_deref(),
                                ),
                                (
                                    1,
                                    strings.updates_link_direct_label,
                                    upd.download_links.direct_url.as_deref(),
                                ),
                                (
                                    2,
                                    strings.updates_link_release_page_label,
                                    upd.download_links.release_page_url.as_deref(),
                                ),
                            ];
                            let mut rendered_any = false;
                            for (slot_idx, label, maybe_url) in slots {
                                let Some(url) = maybe_url.map(str::trim).filter(|u| !u.is_empty())
                                else {
                                    continue;
                                };
                                rendered_any = true;
                                let url_owned = url.to_owned();
                                let row_key = mix_key(mod_key, 0x290 + u64::from(slot_idx));
                                body.row(row_key, label, url, |right, _| {
                                    right.row_start(mix_key(row_key, 0x1), 6.0, |btns| {
                                        btns.unscoped(|btn_ui| {
                                            btn_ui.button_action(
                                                encode_action_key(KIND_UPDATE_COPY_LINK, slot_idx),
                                                ButtonDesc::label(strings.updates_btn_copy_link)
                                                    .variant(ButtonVariant::Secondary)
                                                    .size(ButtonSize::Sm)
                                                    .shell_icon(FluentIcon::Copy),
                                                SettingsEvent::UpdateCopyDownloadLinkRequested(
                                                    url_owned.clone(),
                                                ),
                                            );
                                            btn_ui.button_action(
                                                encode_action_key(KIND_UPDATE_OPEN_LINK, slot_idx),
                                                ButtonDesc::label(strings.updates_btn_open_link)
                                                    .variant(ButtonVariant::Subtle)
                                                    .size(ButtonSize::Sm)
                                                    .shell_icon(FluentIcon::ExternalLink),
                                                SettingsEvent::UpdateOpenDownloadLinkRequested(
                                                    url_owned,
                                                ),
                                            );
                                        });
                                    });
                                });
                            }
                            if !rendered_any {
                                body.custom_row(mix_key(mod_key, 0x29F), |empty_col| {
                                    empty_col.text_muted(
                                        mix_key(mod_key, 0x2A0),
                                        strings.updates_manual_download_empty,
                                        typography::font_size::CAPTION,
                                    );
                                });
                            }
                        },
                    );
                });
            });
        }

        // 默认折叠的「从本地安装包更新」SettingsExpander（合规 FolderOpen 图标、59px/45px 标准边距、ButtonSize::Md）。
        group.custom_row(mix_key(mod_key, 0x282), |row| {
            row.unscoped(|ui| {
                ui.bind_action(
                    SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY,
                    SettingsEvent::UpdateLocalPackageToggled(!upd.local_package_expanded),
                );
                ui.settings_expander_with_icon_slot(
                    SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY,
                    SettingsIconSlot::fluent(FluentIcon::FolderOpen),
                    strings.updates_local_package_title,
                    strings.updates_local_package_subtitle,
                    upd.local_package_expanded,
                    |body| {
                        body.full_width_row_with_icon_slot(
                            mix_key(mod_key, 0x32),
                            SettingsIconSlot::ExplicitlyIconless,
                            strings.updates_local_package_title,
                            "",
                            |slot, _| {
                                let picker_desc = PathPickerDesc::file(effective_path.clone())
                                    .with_placeholder(
                                        strings.updates_local_package_path_placeholder,
                                    )
                                    .with_browse_tooltip(
                                        strings.updates_local_package_browse_tooltip,
                                    )
                                    .with_allow_empty(true)
                                    .with_disabled(is_busy || is_read_only);
                                slot.unscoped(|ui| {
                                    ui.bind_action(
                                        PathPickerDesc::browse_key(
                                            SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
                                        ),
                                        SettingsEvent::UpdateBrowseLocalPackageRequested,
                                    );
                                    ui.path_picker(
                                        SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY,
                                        picker_desc,
                                    );
                                });
                            },
                        );
                        body.custom_row(mix_key(mod_key, 0x33), |row| {
                            let mut row_desc = RawNodeDesc::container()
                                .row()
                                .width(Dim::percent(100.0))
                                .align(Align::Center)
                                .gap(8.0);
                            row_desc.flex_shrink = 0.0;
                            row.container(mix_key(mod_key, 0x34), row_desc, |ctrls| {
                                ctrls.unscoped(|ctrl_ui| {
                                    let mut sha_layout = RawNodeDesc::container()
                                        .height(Dim::px(typography::geometry::INPUT_HEIGHT))
                                        .flex_grow(1.0);
                                    sha_layout.min_width = Dim::px(0.0);
                                    let mut sha_desc = TextInputDesc::new(Rect::ZERO).placeholder(
                                        strings.updates_local_package_sha256_placeholder,
                                    );
                                    sha_desc.disabled = is_busy || is_read_only;
                                    ctrl_ui.add_with_layout(
                                        SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY,
                                        sha_layout,
                                        sha_desc,
                                    );

                                    let install_key =
                                        encode_action_key(KIND_UPDATE_INSTALL_LOCAL_PACKAGE, 0);
                                    let install_btn =
                                        ButtonDesc::label(strings.updates_btn_verify_install)
                                            .variant(ButtonVariant::Primary)
                                            .size(ButtonSize::Md);
                                    let mut btn_layout = RawNodeDesc::container()
                                        .height(Dim::px(ButtonSize::Md.height()));
                                    btn_layout.flex_shrink = 0.0;
                                    if !install_disabled {
                                        ctrl_ui.bind_action(
                                            install_key,
                                            SettingsEvent::UpdateInstallLocalPackageRequested {
                                                path: effective_path.clone(),
                                                expected_sha256: expected_sha256.clone(),
                                            },
                                        );
                                    }
                                    ctrl_ui.add_with_layout(
                                        install_key,
                                        btn_layout,
                                        DisabledAwareWidget {
                                            inner: install_btn,
                                            disabled: install_disabled,
                                        },
                                    );
                                });
                            });
                        });
                    },
                );
            });
        });
    });

    // 区块 4：未启用 Storage 时自动回落承载统一重置入口（严格单入口）。
    if registry.reset_cleanup_host_module()
        == Some(crate::module::SettingsModuleId::Builtin(
            BuiltinSettingsModule::Updates,
        ))
    {
        super::storage::render_reset_cleanup_section(page, mod_key, view_state, strings, locale);
    }

    // 区块 5：宿主底部扩展插槽。
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Updates),
        store,
    );
}
