//! 系统集成与权限条件内置模块（开机自启与静默托盘、重开欢迎页、应用能力权限授权/撤销/审计与隐私开关）。

use unbound_abi::{Align, Dim, RawNodeDesc};
use unbound_app::settings::SettingsIconSlot;
use unbound_app::{ViewBuilder, mix_key};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::SettingsStore;
use unbound_theme::typography;
use unbound_widgets::{BadgeDesc, ButtonDesc, ButtonSize, ButtonVariant, SwitchDesc};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;

use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

pub(super) fn render_system_and_permissions_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x5759_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let sys = &store.builtin().system_and_permissions;
    let rt = &view_state.system_integration_runtime;

    // 1. 开机自启、静默托盘与重新打开欢迎页
    col.settings_card_group(mix_key(mod_key, 0x10), |group| {
        let base_login = sys.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Desktop),
            "Launch at login",
            if rt.autostart_supported {
                "Automatically start the application when signing in"
            } else {
                "Autostart integration is unavailable on this platform"
            },
            hl("system_and_permissions.startup"),
            |right, _| {
                let k = mix_key(mod_key, 0x201);
                let mut next = base_login.clone();
                next.launch_at_login = !base_login.launch_at_login;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::SystemAndPermissionsChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_login.launch_at_login)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let base_tray = sys.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Window),
            "Start minimized to tray",
            if rt.tray_supported {
                "Launch quietly into the system tray without opening the main window"
            } else {
                "System tray integration is unavailable on this platform"
            },
            hl("system_and_permissions.startup"),
            |right, _| {
                let k = mix_key(mod_key, 0x202);
                let mut next = base_tray.clone();
                next.start_minimized_to_tray = !base_tray.start_minimized_to_tray;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::SystemAndPermissionsChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_tray.start_minimized_to_tray)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        group.card_highlighted(
            mix_key(mod_key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::AllApps),
            "Reopen welcome page",
            rt.last_status_message
                .as_deref()
                .unwrap_or("Show the onboarding welcome overview again"),
            hl("system_and_permissions.startup"),
            |right, _| {
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(mod_key, 0x203),
                        ButtonDesc::label("Open welcome page")
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::SystemReopenWelcomeRequested,
                    );
                });
            },
        );
    });

    // 2. 通用应用能力权限管理子节（授权 / 撤销 / 审计）
    let mut hdr_desc = RawNodeDesc::container()
        .row()
        .width(Dim::percent(100.0))
        .gap(8.0)
        .align(Align::Center);
    hdr_desc.flex_shrink = 0.0;
    col.container(mix_key(mod_key, 0x20), hdr_desc, |hdr| {
        hdr.text_primary(
            mix_key(mod_key, 0x21),
            "Application capability permissions",
            typography::font_size::BODY_STRONG,
            typography::weight::SEMIBOLD,
        );
        hdr.badge(
            mix_key(mod_key, 0x22),
            BadgeDesc::new(Rect::ZERO, rt.permissions.len().to_string()),
        );
    });

    if rt.permissions.is_empty() {
        col.settings_card(mix_key(mod_key, 0x23), |card| {
            card.row_with_icon_highlighted(
                mix_key(mod_key, 0x24),
                FluentIcon::Shield,
                "No capability permissions registered",
                "Application capability permissions will appear here once registered by the host.",
                hl("system_and_permissions.permissions"),
                |_, _| {},
            );
        });
    } else {
        col.settings_card_group(mix_key(mod_key, 0x25), |group| {
            for (idx, perm) in rt.permissions.iter().enumerate() {
                let row_key = mix_key(mod_key, 0x400 + idx as u64);
                let granted = sys
                    .granted_permissions
                    .get(&perm.id)
                    .copied()
                    .unwrap_or(perm.granted);
                let subtitle = match perm.last_updated.as_deref() {
                    Some(ts) => format!("{} · Updated {ts}", perm.description),
                    None => perm.description.clone(),
                };
                let pid = perm.id.clone();
                group.card_highlighted(
                    row_key,
                    SettingsIconSlot::fluent(FluentIcon::Lock),
                    perm.title.clone(),
                    subtitle,
                    hl("system_and_permissions.permissions"),
                    |right, _| {
                        let k = mix_key(row_key, 0x1);
                        right.unscoped(|ui| {
                            ui.bind_action(
                                k,
                                SettingsEvent::SystemPermissionToggled {
                                    permission_id: pid.clone(),
                                    granted: !granted,
                                },
                            );
                            ui.switch(
                                k,
                                SwitchDesc::labeled("", granted)
                                    .with_state_labels(strings.toggle_on, strings.toggle_off),
                            );
                        });
                    },
                );
            }
        });
    }

    if !rt.audit_log.is_empty() {
        col.settings_card(mix_key(mod_key, 0x28), |card| {
            let latest = &rt.audit_log[rt.audit_log.len() - 1];
            card.row_with_icon_highlighted(
                mix_key(mod_key, 0x29),
                FluentIcon::Info,
                "Permission audit trail",
                format!(
                    "{} record(s) · Latest: {} {} at {}",
                    rt.audit_log.len(),
                    latest.permission_id,
                    latest.action,
                    latest.timestamp
                ),
                hl("system_and_permissions.permissions"),
                |_, _| {},
            );
        });
    }

    // 3. 通用隐私保护开关
    col.settings_card_group(mix_key(mod_key, 0x30), |group| {
        let base_taskbar = sys.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x104),
            SettingsIconSlot::fluent(FluentIcon::Shield),
            "Hide recent items in taskbar",
            "Prevent recent workspaces and documents from appearing in OS jump lists",
            hl("system_and_permissions.privacy"),
            |right, _| {
                let k = mix_key(mod_key, 0x204);
                let mut next = base_taskbar.clone();
                next.hide_recent_in_taskbar = !base_taskbar.hide_recent_in_taskbar;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::SystemAndPermissionsChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_taskbar.hide_recent_in_taskbar)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let base_redact = sys.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x105),
            SettingsIconSlot::fluent(FluentIcon::Lock),
            "Redact local paths in exported reports",
            "Replace user home directories and local file paths with placeholders in exported reports",
            hl("system_and_permissions.privacy"),
            |right, _| {
                let k = mix_key(mod_key, 0x205);
                let mut next = base_redact.clone();
                next.redact_paths_in_reports = !base_redact.redact_paths_in_reports;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::SystemAndPermissionsChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_redact.redact_paths_in_reports)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );
    });

    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::SystemAndPermissions),
        store,
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::SystemAndPermissions),
        store,
    );
}
