//! 诊断与性能条件内置模块（日志级别、日志落盘、日志目录、DevTools、遥测、脱敏诊断包与性能门禁）。

use unbound_app::settings::SettingsIconSlot;
use unbound_app::{ViewBuilder, mix_key};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::{LogLevel, PerformanceTargetTier, SettingsStore};
use unbound_widgets::{BadgeDesc, ButtonDesc, ButtonSize, ButtonVariant, SelectDesc, SwitchDesc};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;

use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

const LOG_LEVELS: [(LogLevel, &str); 5] = [
    (LogLevel::Error, "Error"),
    (LogLevel::Warn, "Warn"),
    (LogLevel::Info, "Info"),
    (LogLevel::Debug, "Debug"),
    (LogLevel::Trace, "Trace"),
];

const PERF_TIERS: [(PerformanceTargetTier, &str); 3] = [
    (PerformanceTargetTier::PowerSaver, "Power Saver"),
    (PerformanceTargetTier::Balanced, "Balanced"),
    (PerformanceTargetTier::Performance, "Performance"),
];

pub(super) fn render_diagnostics_module(
    col: &mut ViewBuilder<'_>,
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
    col.settings_card_group(mix_key(mod_key, 0x10), |group| {
        let perf_summary = format!(
            "Status: {} · P95 {:.1} ms · {} MiB",
            rt.performance_health.label(),
            rt.frame_time_p95_ms,
            rt.memory_mb
        );
        let base_tier = diag.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Pulse),
            "Performance gate health & target tier",
            perf_summary,
            hl("diagnostics.performance_gate"),
            |right, _| {
                let options: Vec<String> = PERF_TIERS
                    .iter()
                    .map(|(_, label)| (*label).to_owned())
                    .collect();
                let selected = PERF_TIERS
                    .iter()
                    .position(|(t, _)| *t == base_tier.performance_target_tier)
                    .unwrap_or(1);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_tier.clone();
                right.unscoped(|ui| {
                    ui.badge(
                        mix_key(mod_key, 0x200),
                        BadgeDesc::new(Rect::ZERO, rt.performance_health.label().to_owned()),
                    );
                    ui.select_action(mix_key(mod_key, 0x201), desc, move |idx| {
                        let mut next = base.clone();
                        next.performance_target_tier = PERF_TIERS
                            .get(idx)
                            .map_or(PerformanceTargetTier::Balanced, |(t, _)| *t);
                        SettingsEvent::DiagnosticsChanged(next)
                    });
                });
            },
        );
    });

    // 2. 运行日志级别、日志落盘与打开日志目录
    col.settings_card_group(mix_key(mod_key, 0x20), |group| {
        let base_level = diag.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Terminal),
            "Runtime log level",
            "Adjust verbosity for runtime diagnostic logs",
            hl("diagnostics.logging"),
            |right, _| {
                let options: Vec<String> = LOG_LEVELS
                    .iter()
                    .map(|(_, label)| (*label).to_owned())
                    .collect();
                let selected = LOG_LEVELS
                    .iter()
                    .position(|(l, _)| *l == base_level.log_level)
                    .unwrap_or(2);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_level.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x202), desc, move |idx| {
                        let mut next = base.clone();
                        next.log_level = LOG_LEVELS.get(idx).map_or(LogLevel::Info, |(l, _)| *l);
                        SettingsEvent::DiagnosticsChanged(next)
                    });
                });
            },
        );

        let base_file = diag.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::FolderOpen),
            "Write logs to file",
            if rt.log_dir_display.is_empty() {
                "Persist diagnostic logs locally".to_owned()
            } else {
                format!("Log directory: {}", rt.log_dir_display)
            },
            hl("diagnostics.logging"),
            |right, _| {
                let k = mix_key(mod_key, 0x203);
                let mut next = base_file.clone();
                next.log_to_file = !base_file.log_to_file;
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(mod_key, 0x204),
                        ButtonDesc::label("Open log directory")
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
    col.settings_card_group(mix_key(mod_key, 0x30), |group| {
        let base_devtools = diag.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x104),
            SettingsIconSlot::fluent(FluentIcon::Code),
            "In-app DevTools console",
            "Enable the integrated DevTools inspector and console window",
            hl("diagnostics.tools_and_bundle"),
            |right, _| {
                let k = mix_key(mod_key, 0x205);
                let mut next = base_devtools.clone();
                next.devtools_console_enabled = !base_devtools.devtools_console_enabled;
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(mod_key, 0x206),
                        ButtonDesc::label("Open console")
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
            "Anonymous diagnostics telemetry",
            "Share anonymized crash and performance counters (disabled by default)",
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
            .unwrap_or("Generate an offline bundle with local paths and tokens redacted");
        group.card_highlighted(
            mix_key(mod_key, 0x106),
            SettingsIconSlot::fluent(FluentIcon::FileCode),
            "Offline redacted diagnostic bundle",
            bundle_sub,
            hl("diagnostics.tools_and_bundle"),
            |right, _| {
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(mod_key, 0x208),
                        ButtonDesc::label(if rt.exporting_bundle {
                            "Exporting..."
                        } else {
                            "Export bundle"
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
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Diagnostics),
        store,
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Diagnostics),
        store,
    );
}
