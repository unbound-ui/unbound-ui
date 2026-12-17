//! MCP 服务条件内置模块（总开关、Stdio IPC、传输模式、监听地址/端口、Token 鉴权、白名单与分级能力权限）。
//!
//! 默认安全收口：远程暴露（`CrossDeviceHttp`）与底层 UI 操控（`ui_control_enabled`）默认关闭，
//! 开启时必须经标准化不透明 `StandardAlertDialog` 二次确认。

use unbound_app::settings::SettingsIconSlot;
use unbound_app::{ViewBuilder, mix_key};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::{McpTransportMode, SettingsStore};
use unbound_widgets::{
    BadgeDesc, ButtonDesc, ButtonSize, ButtonVariant, SelectDesc, SwitchDesc, TextInputDesc,
};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;

use super::super::keys::{
    SETTINGS_MCP_ALLOWED_HOSTS_INPUT_KEY, SETTINGS_MCP_ALLOWED_ORIGINS_INPUT_KEY,
    SETTINGS_MCP_BIND_HOST_INPUT_KEY, SETTINGS_MCP_PORT_INPUT_KEY,
};
use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

const MCP_TRANSPORTS: [(McpTransportMode, &str); 4] = [
    (McpTransportMode::Disabled, "Disabled"),
    (McpTransportMode::StdioOnly, "Stdio IPC only"),
    (McpTransportMode::LoopbackHttp, "Loopback HTTP (127.0.0.1)"),
    (McpTransportMode::CrossDeviceHttp, "Cross-device HTTP"),
];

fn parse_csv_list(raw: &str) -> Vec<String> {
    raw.split([',', '\n'])
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) fn render_mcp_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x0000_0c90);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let mcp = &store.builtin().mcp;
    let rt = &view_state.mcp_runtime;

    // 1. 总开关、Stdio IPC 与传输模式
    col.settings_card_group(mix_key(mod_key, 0x10), |group| {
        let status_label = if rt.server_running {
            format!(
                "Running · {} ({} active session(s))",
                rt.endpoint_url, rt.active_sessions
            )
        } else {
            rt.last_status_message
                .clone()
                .unwrap_or_else(|| "MCP service is stopped".to_owned())
        };
        let base_enabled = mcp.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Terminal),
            "Enable MCP service",
            status_label,
            hl("mcp.service_and_transport"),
            |right, _| {
                let k = mix_key(mod_key, 0x201);
                let mut next = base_enabled.clone();
                next.enabled = !base_enabled.enabled;
                right.unscoped(|ui| {
                    ui.badge(
                        mix_key(mod_key, 0x200),
                        BadgeDesc::new(
                            Rect::ZERO,
                            if rt.server_running {
                                "Running"
                            } else {
                                "Stopped"
                            }
                            .to_owned(),
                        ),
                    );
                    ui.bind_action(k, SettingsEvent::McpChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_enabled.enabled)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let base_stdio = mcp.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Code),
            "Stdio IPC channel",
            "Allow local child-process clients to communicate over standard I/O",
            hl("mcp.service_and_transport"),
            |right, _| {
                let k = mix_key(mod_key, 0x202);
                let mut next = base_stdio.clone();
                next.stdio_ipc_enabled = !base_stdio.stdio_ipc_enabled;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::McpChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_stdio.stdio_ipc_enabled)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let base_transport = mcp.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::Cloud),
            "Transport mode",
            "Loopback HTTP is local-only; Cross-device HTTP requires explicit confirmation",
            hl("mcp.service_and_transport"),
            |right, _| {
                let options: Vec<String> = MCP_TRANSPORTS
                    .iter()
                    .map(|(_, label)| (*label).to_owned())
                    .collect();
                let selected = MCP_TRANSPORTS
                    .iter()
                    .position(|(m, _)| *m == base_transport.transport)
                    .unwrap_or(2);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_transport.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x203), desc, move |idx| {
                        let chosen = MCP_TRANSPORTS
                            .get(idx)
                            .map_or(McpTransportMode::LoopbackHttp, |(m, _)| *m);
                        if chosen == McpTransportMode::CrossDeviceHttp
                            && base.transport != McpTransportMode::CrossDeviceHttp
                        {
                            SettingsEvent::McpEnableRemoteExposureRequested
                        } else {
                            let mut next = base.clone();
                            next.transport = chosen;
                            SettingsEvent::McpChanged(next)
                        }
                    });
                });
            },
        );

        let bind_host_draft = if view_state.mcp_bind_host_input.trim().is_empty() {
            mcp.bind_host.clone()
        } else {
            view_state.mcp_bind_host_input.clone()
        };
        let port_draft = view_state
            .mcp_port_input
            .trim()
            .parse::<u16>()
            .unwrap_or(mcp.port);
        let base_bind = mcp.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x104),
            SettingsIconSlot::fluent(FluentIcon::Settings),
            "Bind host & port",
            format!("{}:{}", mcp.bind_host, mcp.port),
            hl("mcp.service_and_transport"),
            |right, _| {
                let mut next = base_bind.clone();
                next.bind_host = bind_host_draft.clone();
                next.port = port_draft;
                right.unscoped(|ui| {
                    ui.text_input(
                        SETTINGS_MCP_BIND_HOST_INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO).with_placeholder("127.0.0.1"),
                    );
                    ui.text_input(
                        SETTINGS_MCP_PORT_INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO).with_placeholder("18420"),
                    );
                    ui.button_action(
                        mix_key(mod_key, 0x204),
                        ButtonDesc::label(strings.action_apply)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::McpChanged(next),
                    );
                });
            },
        );
    });

    // 2. 回环 Token 强制鉴权与 Allowed Hosts / Origins 白名单
    col.settings_card_group(mix_key(mod_key, 0x20), |group| {
        let base_token = mcp.clone();
        let token_preview = if rt.masked_token_preview.is_empty() {
            "Token will be generated on start".to_owned()
        } else {
            format!("Token preview: {}", rt.masked_token_preview)
        };
        group.card_highlighted(
            mix_key(mod_key, 0x105),
            SettingsIconSlot::fluent(FluentIcon::Lock),
            "Require bearer token on loopback",
            token_preview,
            hl("mcp.auth_and_allowlist"),
            |right, _| {
                let k = mix_key(mod_key, 0x205);
                let mut next = base_token.clone();
                next.require_token_on_loopback = !base_token.require_token_on_loopback;
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(mod_key, 0x206),
                        ButtonDesc::label("Rotate token")
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::McpRotateTokenRequested,
                    );
                    ui.bind_action(k, SettingsEvent::McpChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_token.require_token_on_loopback)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let hosts_draft = if view_state.mcp_allowed_hosts_input.trim().is_empty() {
            mcp.allowed_hosts.join(", ")
        } else {
            view_state.mcp_allowed_hosts_input.clone()
        };
        let origins_draft = if view_state.mcp_allowed_origins_input.trim().is_empty() {
            mcp.allowed_origins.join(", ")
        } else {
            view_state.mcp_allowed_origins_input.clone()
        };
        let base_allow = mcp.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x106),
            SettingsIconSlot::fluent(FluentIcon::Shield),
            "Allowed Hosts & Origins",
            format!(
                "{} host(s), {} origin(s)",
                mcp.allowed_hosts.len(),
                mcp.allowed_origins.len()
            ),
            hl("mcp.auth_and_allowlist"),
            |right, _| {
                let mut next = base_allow.clone();
                next.allowed_hosts = parse_csv_list(&hosts_draft);
                next.allowed_origins = parse_csv_list(&origins_draft);
                right.unscoped(|ui| {
                    ui.text_input(
                        SETTINGS_MCP_ALLOWED_HOSTS_INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO).with_placeholder("Allowed hosts (CSV)"),
                    );
                    ui.text_input(
                        SETTINGS_MCP_ALLOWED_ORIGINS_INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO).with_placeholder("Allowed origins (CSV)"),
                    );
                    ui.button_action(
                        mix_key(mod_key, 0x207),
                        ButtonDesc::label(strings.action_apply)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::McpChanged(next),
                    );
                });
            },
        );
    });

    // 3. 分级能力权限（UI 操控开启经二次确认弹窗）
    col.settings_card_group(mix_key(mod_key, 0x30), |group| {
        let base_ro = mcp.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x107),
            SettingsIconSlot::fluent(FluentIcon::Check),
            "Read-only capability",
            "Allow MCP clients to inspect application state and read-only queries",
            hl("mcp.capabilities"),
            |right, _| {
                let k = mix_key(mod_key, 0x208);
                let mut next = base_ro.clone();
                next.read_only_enabled = !base_ro.read_only_enabled;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::McpChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_ro.read_only_enabled)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let base_w = mcp.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x108),
            SettingsIconSlot::fluent(FluentIcon::Settings),
            "Write capability",
            "Allow MCP clients to create, modify, or remove application data",
            hl("mcp.capabilities"),
            |right, _| {
                let k = mix_key(mod_key, 0x209);
                let mut next = base_w.clone();
                next.write_enabled = !base_w.write_enabled;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::McpChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_w.write_enabled)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let base_ui = mcp.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x109),
            SettingsIconSlot::fluent(FluentIcon::Window),
            "UI control capability",
            "Allow pointer clicks, typing, and window captures (disabled by default; requires confirmation)",
            hl("mcp.capabilities"),
            |right, _| {
                let k = mix_key(mod_key, 0x20A);
                let ev = if base_ui.ui_control_enabled {
                    let mut next = base_ui.clone();
                    next.ui_control_enabled = false;
                    SettingsEvent::McpChanged(next)
                } else {
                    SettingsEvent::McpEnableUiControlRequested
                };
                right.unscoped(|ui| {
                    ui.bind_action(k, ev);
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_ui.ui_control_enabled)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let base_admin = mcp.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x10A),
            SettingsIconSlot::fluent(FluentIcon::Shield),
            "Admin capability",
            "Allow administrative commands and diagnostic injectors (disabled by default)",
            hl("mcp.capabilities"),
            |right, _| {
                let k = mix_key(mod_key, 0x20B);
                let mut next = base_admin.clone();
                next.admin_enabled = !base_admin.admin_enabled;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::McpChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_admin.admin_enabled)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );
    });

    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Mcp),
        store,
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Mcp),
        store,
    );
}
