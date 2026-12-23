//! 系统集成与权限条件内置模块（开机自启与静默托盘、重开欢迎页、应用能力权限授权/撤销/审计与隐私开关）。

use unbound_app::mix_key;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::SettingsStore;

use unbound_widgets::{BadgeDesc, ButtonDesc, ButtonSize, ButtonVariant, SwitchDesc};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;

use super::super::overlays::DisabledAwareWidget;
use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

pub(super) fn render_system_and_permissions_module(
    page: &mut SettingsPage<'_, '_>,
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
    page.card_group(mix_key(mod_key, 0x10), |group| {
        let base_login = sys.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Desktop),
            strings.sys_launch_at_login_title,
            if rt.autostart_supported {
                strings.sys_launch_at_login_desc_supported
            } else {
                strings.sys_launch_at_login_desc_unsupported
            },
            hl("system_and_permissions.startup"),
            |right, _| {
                let k = mix_key(mod_key, 0x201);
                let switch_desc = SwitchDesc::labeled("", base_login.launch_at_login)
                    .with_state_labels(strings.toggle_on, strings.toggle_off);
                right.unscoped(|ui| {
                    if rt.autostart_supported {
                        let mut next = base_login.clone();
                        next.launch_at_login = !base_login.launch_at_login;
                        ui.bind_action(k, SettingsEvent::SystemAndPermissionsChanged(next));
                        ui.switch(k, switch_desc);
                    } else {
                        ui.add(
                            k,
                            DisabledAwareWidget {
                                inner: switch_desc,
                                disabled: true,
                            },
                        );
                    }
                });
            },
        );

        let base_tray = sys.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Window),
            strings.sys_start_minimized_title,
            if rt.tray_supported {
                strings.sys_start_minimized_desc_supported
            } else {
                strings.sys_start_minimized_desc_unsupported
            },
            hl("system_and_permissions.startup"),
            |right, _| {
                let k = mix_key(mod_key, 0x202);
                let switch_desc = SwitchDesc::labeled("", base_tray.start_minimized_to_tray)
                    .with_state_labels(strings.toggle_on, strings.toggle_off);
                right.unscoped(|ui| {
                    if rt.tray_supported {
                        let mut next = base_tray.clone();
                        next.start_minimized_to_tray = !base_tray.start_minimized_to_tray;
                        ui.bind_action(k, SettingsEvent::SystemAndPermissionsChanged(next));
                        ui.switch(k, switch_desc);
                    } else {
                        ui.add(
                            k,
                            DisabledAwareWidget {
                                inner: switch_desc,
                                disabled: true,
                            },
                        );
                    }
                });
            },
        );

        group.card_highlighted(
            mix_key(mod_key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::AllApps),
            strings.sys_reopen_welcome_title,
            rt.last_status_message
                .as_deref()
                .unwrap_or(strings.sys_reopen_welcome_desc_default),
            hl("system_and_permissions.startup"),
            |right, _| {
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(mod_key, 0x203),
                        ButtonDesc::label(strings.sys_btn_open_welcome)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::SystemReopenWelcomeRequested,
                    );
                });
            },
        );
    });

    // 2. 通用应用能力权限管理子节（授权 / 撤销 / 审计）
    page.section_with_header(
        mix_key(mod_key, 0x20),
        strings.sys_section_permissions,
        |hdr| {
            hdr.badge(
                mix_key(mod_key, 0x22),
                BadgeDesc::new(Rect::ZERO, rt.permissions.len().to_string()),
            );
        },
        |group| {
            if rt.permissions.is_empty() {
                group.card_surface(mix_key(mod_key, 0x23), |card| {
                    card.row_with_icon_highlighted(
                        mix_key(mod_key, 0x24),
                        FluentIcon::Shield,
                        strings.sys_permissions_empty_title,
                        strings.sys_permissions_empty_desc,
                        hl("system_and_permissions.permissions"),
                        |_, _| {},
                    );
                });
            } else {
                for (idx, perm) in rt.permissions.iter().enumerate() {
                    let row_key = mix_key(mod_key, 0x400 + idx as u64);
                    let granted = sys
                        .granted_permissions
                        .get(&perm.id)
                        .copied()
                        .unwrap_or(perm.granted);
                    let subtitle = match perm.last_updated.as_deref() {
                        Some(ts) => strings.format_sys_permission_updated(&perm.description, ts),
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
            }
            if !rt.audit_log.is_empty() {
                let latest = &rt.audit_log[rt.audit_log.len() - 1];
                let audit_expanded = view_state
                    .is_section_expanded("system_and_permissions.audit_log")
                    || hl("system_and_permissions.permissions");
                let summary = strings.format_sys_audit_trail_desc(
                    rt.audit_log.len(),
                    &latest.permission_id,
                    &latest.action,
                    &latest.timestamp,
                );
                group.custom_row(mix_key(mod_key, 0x280), |row| {
                    row.unscoped(|ui| {
                        ui.settings_expander_with_icon_slot(
                            mix_key(mod_key, 0x28),
                            SettingsIconSlot::fluent(FluentIcon::Info),
                            strings.sys_audit_trail_title,
                            summary,
                            audit_expanded,
                            |body| {
                                for (idx, entry) in rt.audit_log.iter().rev().enumerate() {
                                    body.row(
                                        mix_key(mod_key, 0x600 + idx as u64),
                                        entry.permission_id.clone(),
                                        format!("{} · {}", entry.action, entry.timestamp),
                                        |_, _| {},
                                    );
                                }
                            },
                        );
                    });
                });
            }
        },
    );

    // 3. 通用隐私保护开关
    page.card_group(mix_key(mod_key, 0x30), |group| {
        let base_taskbar = sys.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x104),
            SettingsIconSlot::fluent(FluentIcon::Shield),
            strings.sys_hide_recent_taskbar_title,
            strings.sys_hide_recent_taskbar_desc,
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
            strings.sys_redact_paths_title,
            strings.sys_redact_paths_desc,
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
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::SystemAndPermissions),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::SystemAndPermissions),
        store,
    );
}
