//! 诊断与性能条件内置模块（日志级别、日志落盘、日志目录、DevTools、遥测、脱敏诊断包与性能门禁）。

use unbound_app::mix_key;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::{LogLevel, PerformanceTargetTier, SettingsStore};
use unbound_widgets::{BadgeDesc, ButtonDesc, ButtonSize, ButtonVariant, SelectDesc, SwitchDesc};

use crate::bridges::PerformanceHealthStatus;
use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;

use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

const LOG_LEVEL_VARIANTS: [LogLevel; 5] = [
    LogLevel::Error,
    LogLevel::Warn,
    LogLevel::Info,
    LogLevel::Debug,
    LogLevel::Trace,
];

const PERF_TIER_VARIANTS: [PerformanceTargetTier; 3] = [
    PerformanceTargetTier::PowerSaver,
    PerformanceTargetTier::Balanced,
    PerformanceTargetTier::Performance,
];

fn log_level_label(level: LogLevel, strings: &SettingsStrings) -> &'static str {
    match level {
        LogLevel::Error => strings.diag_log_level_error,
        LogLevel::Warn => strings.diag_log_level_warn,
        LogLevel::Info => strings.diag_log_level_info,
        LogLevel::Debug => strings.diag_log_level_debug,
        LogLevel::Trace => strings.diag_log_level_trace,
    }
}

fn perf_tier_label(tier: PerformanceTargetTier, strings: &SettingsStrings) -> &'static str {
    match tier {
        PerformanceTargetTier::PowerSaver => strings.diag_perf_tier_power_saver,
        PerformanceTargetTier::Balanced => strings.diag_perf_tier_balanced,
        PerformanceTargetTier::Performance => strings.diag_perf_tier_performance,
    }
}

fn perf_health_label(status: PerformanceHealthStatus, strings: &SettingsStrings) -> &'static str {
    match status {
        PerformanceHealthStatus::Healthy => strings.diag_health_healthy,
        PerformanceHealthStatus::Degraded => strings.diag_health_degraded,
        PerformanceHealthStatus::Critical => strings.diag_health_critical,
    }
}

pub(super) fn render_diagnostics_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0xd1a9_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let diag = &store.builtin().diagnostics;
    let rt = &view_state.diagnostics_runtime;

    // 1. 性能门禁健康胶囊与目标档位
    page.card_group(mix_key(mod_key, 0x10), |group| {
        let health_label = perf_health_label(rt.performance_health, strings);
        let perf_summary =
            strings.format_diag_perf_summary(health_label, rt.frame_time_p95_ms, rt.memory_mb);
        let base_tier = diag.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Pulse),
            strings.diag_perf_gate_title,
            perf_summary,
            hl("diagnostics.performance_gate"),
            |right, _| {
                let options: Vec<String> = PERF_TIER_VARIANTS
                    .iter()
                    .map(|&tier| perf_tier_label(tier, strings).to_owned())
                    .collect();
                let selected = PERF_TIER_VARIANTS
                    .iter()
                    .position(|&t| t == base_tier.performance_target_tier)
                    .unwrap_or(1);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_tier.clone();
                right.unscoped(|ui| {
                    ui.badge(
                        mix_key(mod_key, 0x200),
                        BadgeDesc::new(Rect::ZERO, health_label.to_owned()),
                    );
                    ui.select_action(mix_key(mod_key, 0x201), desc, move |idx| {
                        let mut next = base.clone();
                        next.performance_target_tier = PERF_TIER_VARIANTS
                            .get(idx)
                            .copied()
                            .unwrap_or(PerformanceTargetTier::Balanced);
                        SettingsEvent::DiagnosticsChanged(next)
                    });
                });
            },
        );
    });

    // 2. 运行日志级别、日志落盘与打开日志目录
    page.card_group(mix_key(mod_key, 0x20), |group| {
        let base_level = diag.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Terminal),
            strings.diag_log_level_title,
            strings.diag_log_level_desc,
            hl("diagnostics.logging"),
            |right, _| {
                let options: Vec<String> = LOG_LEVEL_VARIANTS
                    .iter()
                    .map(|&lvl| log_level_label(lvl, strings).to_owned())
                    .collect();
                let selected = LOG_LEVEL_VARIANTS
                    .iter()
                    .position(|&l| l == base_level.log_level)
                    .unwrap_or(2);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_level.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x202), desc, move |idx| {
                        let mut next = base.clone();
                        next.log_level = LOG_LEVEL_VARIANTS
                            .get(idx)
                            .copied()
                            .unwrap_or(LogLevel::Info);
                        SettingsEvent::DiagnosticsChanged(next)
                    });
                });
            },
        );

        let base_file = diag.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::FolderOpen),
            strings.diag_log_to_file_title,
            if rt.log_dir_display.is_empty() {
                strings.diag_log_to_file_desc_default.to_owned()
            } else {
                strings.format_diag_log_dir(&rt.log_dir_display)
            },
            hl("diagnostics.logging"),
            |right, _| {
                let k = mix_key(mod_key, 0x203);
                let mut next = base_file.clone();
                next.log_to_file = !base_file.log_to_file;
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(mod_key, 0x204),
                        ButtonDesc::label(strings.diag_btn_open_log_dir)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::DiagnosticsOpenLogDirRequested,
                    );
                    ui.bind_action(k, SettingsEvent::DiagnosticsChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_file.log_to_file)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );
    });

    // 3. DevTools 控制台、匿名遥测与离线脱敏诊断包导出
    page.card_group(mix_key(mod_key, 0x30), |group| {
        let base_devtools = diag.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x104),
            SettingsIconSlot::fluent(FluentIcon::Code),
            strings.diag_devtools_title,
            strings.diag_devtools_desc,
            hl("diagnostics.tools_and_bundle"),
            |right, _| {
                let k = mix_key(mod_key, 0x205);
                let mut next = base_devtools.clone();
                next.devtools_console_enabled = !base_devtools.devtools_console_enabled;
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(mod_key, 0x206),
                        ButtonDesc::label(strings.diag_btn_open_console)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::DiagnosticsOpenDevToolsRequested,
                    );
                    ui.bind_action(k, SettingsEvent::DiagnosticsChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_devtools.devtools_console_enabled)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let base_telemetry = diag.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x105),
            SettingsIconSlot::fluent(FluentIcon::Shield),
            strings.diag_telemetry_title,
            strings.diag_telemetry_desc,
            hl("diagnostics.tools_and_bundle"),
            |right, _| {
                let k = mix_key(mod_key, 0x207);
                let mut next = base_telemetry.clone();
                next.anonymous_telemetry = !base_telemetry.anonymous_telemetry;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::DiagnosticsChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_telemetry.anonymous_telemetry)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let bundle_sub = rt
            .last_bundle_path
            .as_deref()
            .or(rt.last_status_message.as_deref())
            .unwrap_or(strings.diag_bundle_desc_default);
        group.card_highlighted(
            mix_key(mod_key, 0x106),
            SettingsIconSlot::fluent(FluentIcon::FileCode),
            strings.diag_bundle_title,
            bundle_sub,
            hl("diagnostics.tools_and_bundle"),
            |right, _| {
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(mod_key, 0x208),
                        ButtonDesc::label(if rt.exporting_bundle {
                            strings.diag_btn_exporting_bundle
                        } else {
                            strings.diag_btn_export_bundle
                        })
                        .variant(ButtonVariant::Subtle)
                        .size(ButtonSize::Sm),
                        SettingsEvent::DiagnosticsExportBundleRequested,
                    );
                });
            },
        );
    });

    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Diagnostics),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Diagnostics),
        store,
    );
}
