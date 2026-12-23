//! 网络与镜像加速内置模块（共享/独立档案、代理配置、连通性自检与可重排 URL 镜像规则）。

use accesskit::{Live, Role};
use unbound_a11y::SemanticIntent;
use unbound_abi::{Align, Dim, Edges, RawNodeDesc};
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_app::{LayoutTransitionConfig, ListConfig, mix_key};
use unbound_icons::FluentIcon;
use unbound_input::commands::builtin_contexts;
use unbound_input::{FocusScope, ScopeId};
use unbound_math::Rect;
use unbound_settings_core::SettingsStore;
use unbound_theme::{CornerRole, Token, typography};
use unbound_widgets::OverlayEntry;
use unbound_widgets::{
    AlertDesc, ButtonDesc, ButtonSize, ButtonVariant, REORDER_HANDLE_INSET_X,
    REORDER_HANDLE_SLOT_HEIGHT, REORDER_HANDLE_SLOT_WIDTH, ReorderGhostBarWidget,
    ReorderHandleSlotWidget, ReorderInsertionLineWidget, SelectDesc, Severity, ShellIconDesc,
    SwitchDesc, TextInputDesc, reorder_ghost_overlay_key, reorder_handle_key,
    reorder_insertion_line_key, reorder_item_scope_key, reorder_item_wrapper_key,
    reorder_live_region_key,
};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;
use crate::state::{
    ConnectivityAlertLevel, DOWNLOAD_ADAPTIVE_MAX_THREAD_PRESETS, DOWNLOAD_MANUAL_THREAD_PRESETS,
    DownloadConcurrencyMode, MirrorProbeStatus, MirrorRewriteMode, MirrorRoutingMode,
    MirrorRuleView, NetworkProfileMode, ProxyMode, ProxyProtocol,
};

use super::super::keys::*;
use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

pub(super) fn render_network_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    locale: unbound_i18n::Locale,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x0e70_0100);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let net = &view_state.network_draft;

    // 未保存修改提示条（草稿态：提供「保存并生效 / 放弃修改」按钮）。
    if net.is_dirty {
        page.custom_block(mix_key(mod_key, 0x00), |col| {
            let mut dirty_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .padding(Edges::ltrb(16.0, 12.0, 16.0, 12.0))
                .gap(12.0)
                .align(Align::Center)
                .radius(CornerRole::Card.base_radius())
                .fill_token(u32::from(Token::CARD_BG.raw()))
                .border(u32::from(Token::PRIMARY.raw()), 1.0);
            dirty_desc.flex_shrink = 0.0;
            col.container(mix_key(mod_key, 0x01), dirty_desc, |bar| {
                bar.shell_icon(
                    mix_key(mod_key, 0x02),
                    ShellIconDesc::new(FluentIcon::Info).size(18.0),
                );
                bar.col_grow(mix_key(mod_key, 0x03), 2.0, |msg| {
                    msg.text_primary(
                        mix_key(mod_key, 0x04),
                        strings.network_unsaved_banner,
                        typography::font_size::BODY,
                        typography::weight::SEMIBOLD,
                    );
                });
                bar.unscoped(|ui| {
                    let save_key = encode_action_key(KIND_NETWORK_SAVE, 0);
                    ui.button_action(
                        save_key,
                        ButtonDesc::label(strings.network_btn_save)
                            .variant(ButtonVariant::Primary)
                            .size(ButtonSize::Sm),
                        SettingsEvent::NetworkSaveRequested,
                    );
                    let discard_key = encode_action_key(KIND_NETWORK_DISCARD, 0);
                    ui.button_action(
                        discard_key,
                        ButtonDesc::label(strings.network_btn_discard)
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm),
                        SettingsEvent::NetworkDiscardDraftRequested,
                    );
                });
            });
        });
    }
    if let Some(err_detail) = view_state.network_save_error.as_deref() {
        page.custom_block(mix_key(mod_key, 0x04), |col| {
            col.alert(
                mix_key(mod_key, 0x05),
                AlertDesc::new(
                    Rect::ZERO,
                    Severity::Error,
                    format!("{} — {err_detail}", strings.network_mirror_save_blocked),
                )
                .copyable(false),
            );
        });
    }

    // 高频核心配置卡片组：代理模式与状态 → 连通性自检 → 加速镜像源（低频超时与档案管理收纳至底部高级设置折叠区）。
    page.card_group(mix_key(mod_key, 0x057a_c401), |stack| {
        // 1. 代理配置独立设置卡（自动/手动/直连、绕过列表与分层连通性自检，严格 3px 卡间间距与 59px 左基线）。
        stack.card_highlighted(
            mix_key(mod_key, 0x21),
            SettingsIconSlot::fluent(FluentIcon::Shield),
            strings.network_proxy_mode_label,
            "",
            hl("network.proxy"),
            |right, _| {
                let options = vec![
                    strings.network_proxy_auto.to_owned(),
                    strings.network_proxy_manual.to_owned(),
                    strings.network_proxy_direct.to_owned(),
                ];
                let selected = match net.proxy.mode {
                    ProxyMode::System => 0,
                    ProxyMode::Manual => 1,
                    ProxyMode::Direct => 2,
                };
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base_net = net.clone();
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_PROXY_MODE_KEY, desc, move |idx| {
                        let mut draft = base_net.clone();
                        draft.proxy.mode = match idx {
                            1 => ProxyMode::Manual,
                            2 => ProxyMode::Direct,
                            _ => ProxyMode::System,
                        };
                        draft.is_dirty = true;
                        SettingsEvent::NetworkSettingsDraftChanged(draft)
                    });
                });
            },
        );

        match net.proxy.mode {
            ProxyMode::System => {
                let detected = net
                    .proxy
                    .detected_system_proxy
                    .as_deref()
                    .unwrap_or(strings.network_proxy_none_detected);
                stack.card(
                    mix_key(mod_key, 0x22),
                    SettingsIconSlot::fluent(FluentIcon::Globe),
                    strings.network_proxy_detected_label,
                    detected,
                    |right, _| {
                        right.unscoped(|ui| {
                            ui.button_action(
                                encode_action_key(KIND_NETWORK_DETECT_PROXY, 0),
                                ButtonDesc::label(strings.network_proxy_redetect)
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Sm)
                                    .shell_icon(FluentIcon::Refresh),
                                SettingsEvent::NetworkDetectSystemProxyRequested,
                            );
                        });
                    },
                );
            }
            ProxyMode::Manual => {
                stack.card(
                    mix_key(mod_key, 0x23),
                    SettingsIconSlot::fluent(FluentIcon::Globe),
                    strings.network_proxy_protocol_label,
                    "",
                    |right, _| {
                        let options =
                            vec!["HTTP".to_owned(), "HTTPS".to_owned(), "SOCKS5".to_owned()];
                        let selected = match net.proxy.protocol {
                            ProxyProtocol::Http => 0,
                            ProxyProtocol::Https => 1,
                            ProxyProtocol::Socks5 => 2,
                        };
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        let base_net = net.clone();
                        right.unscoped(|ui| {
                            ui.select_action(
                                SETTINGS_SELECT_PROXY_PROTOCOL_KEY,
                                desc,
                                move |idx| {
                                    let mut draft = base_net.clone();
                                    draft.proxy.protocol = match idx {
                                        1 => ProxyProtocol::Https,
                                        2 => ProxyProtocol::Socks5,
                                        _ => ProxyProtocol::Http,
                                    };
                                    draft.is_dirty = true;
                                    SettingsEvent::NetworkSettingsDraftChanged(draft)
                                },
                            );
                        });
                    },
                );

                stack.full_width_card(
                    mix_key(mod_key, 0x24),
                    SettingsIconSlot::fluent(FluentIcon::Settings),
                    strings.network_proxy_host_label,
                    strings.network_proxy_port_label,
                    |slot, _| {
                        slot.row_wrap(mix_key(mod_key, 0x25), 8.0, |inputs| {
                            inputs.unscoped(|ui| {
                                ui.text_input_sized(
                                    SETTINGS_PROXY_HOST_INPUT_KEY,
                                    TextInputDesc::new(Rect::ZERO)
                                        .with_accessible_name(strings.network_proxy_host_label)
                                        .placeholder(strings.network_proxy_host_label),
                                    180.0,
                                );
                                ui.text_input_sized(
                                    SETTINGS_PROXY_PORT_INPUT_KEY,
                                    TextInputDesc::new(Rect::ZERO)
                                        .with_accessible_name(strings.network_proxy_port_label)
                                        .placeholder(strings.network_proxy_port_label),
                                    96.0,
                                );
                                ui.button_action(
                                    encode_action_key(KIND_NETWORK_APPLY_PROXY_TEXT, 0),
                                    ButtonDesc::label(strings.action_apply)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm),
                                    SettingsEvent::NetworkSettingsDraftChanged(net.clone()),
                                );
                            });
                        });
                    },
                );

                stack.card(
                    mix_key(mod_key, 0x26),
                    SettingsIconSlot::fluent(FluentIcon::Shield),
                    strings.network_proxy_bypass_label,
                    net.proxy.bypass_list.join(", "),
                    |right, _| {
                        right.unscoped(|ui| {
                            ui.text_input(
                                SETTINGS_PROXY_BYPASS_INPUT_KEY,
                                TextInputDesc::new(Rect::ZERO)
                                    .placeholder("localhost, 127.0.0.1, [::1]"),
                            );
                        });
                    },
                );
            }
            ProxyMode::Direct => {}
        }

        // 连通性自检入口（标题用名词短语，按钮用动词短语，左对齐统一 59px 基线）。
        stack.card(
            mix_key(mod_key, 0x28),
            SettingsIconSlot::fluent(FluentIcon::Radar),
            strings.network_btn_test_connectivity,
            strings.network_connectivity_desc,
            |right, _| {
                right.unscoped(|ui| {
                    ui.button_action(
                        encode_action_key(KIND_NETWORK_TEST_CONN, 0),
                        ButtonDesc::label(strings.network_connectivity_action)
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm)
                            .shell_icon(FluentIcon::Radar),
                        SettingsEvent::NetworkTestConnectivityRequested,
                    );
                });
            },
        );

        // 分层连通性自检结果（统一使用 ui.alert 自动折行自适应高度，底层原始技术细节可复制）。
        if let Some(status_summary) = net
            .connectivity_status
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            let severity = match net.connectivity_level.unwrap_or_default() {
                ConnectivityAlertLevel::Success => Severity::Success,
                ConnectivityAlertLevel::Warning => Severity::Warning,
                ConnectivityAlertLevel::Error => Severity::Error,
                ConnectivityAlertLevel::Info => Severity::Info,
            };
            let localized_summary = localize_connectivity_summary(status_summary.trim(), strings);
            let mut alert_desc = AlertDesc::new(Rect::ZERO, severity, localized_summary);
            if let Some(detail) = net
                .connectivity_detail
                .as_deref()
                .filter(|d| !d.trim().is_empty())
            {
                alert_desc = alert_desc.with_message(detail.trim());
            }
            stack.custom_row(mix_key(mod_key, 0x29), |row| {
                row.unscoped(|ui| {
                    ui.alert(mix_key(mod_key, 0x2A), alert_desc);
                });
            });
        }

        // 1.5 下载加速独立设置卡（下载线程模式 + 手动固定线程数 / 智能自适应最大上限）。
        // 第 1 张：下载线程模式（手动固定 / 智能自适应）。
        stack.card_highlighted(
            mix_key(mod_key, 0x2C),
            SettingsIconSlot::fluent(FluentIcon::Download),
            strings.network_download_mode_label,
            strings.network_download_mode_desc,
            hl("network.download_concurrency_mode"),
            |right, _| {
                let options = vec![
                    strings.network_download_mode_manual.to_owned(),
                    strings.network_download_mode_adaptive.to_owned(),
                ];
                let selected = match net.download_concurrency_mode {
                    DownloadConcurrencyMode::Manual => 0,
                    DownloadConcurrencyMode::Adaptive => 1,
                };
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base_net = net.clone();
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_DOWNLOAD_MODE_KEY, desc, move |idx| {
                        let mut draft = base_net.clone();
                        draft.download_concurrency_mode = match idx {
                            1 => DownloadConcurrencyMode::Adaptive,
                            _ => DownloadConcurrencyMode::Manual,
                        };
                        draft.is_dirty = true;
                        SettingsEvent::NetworkSettingsDraftChanged(draft)
                    });
                });
            },
        );

        // 第 2 张：按当前模式动态切换选项（手动固定线程数 / 自适应最大线程上限）。
        match net.download_concurrency_mode {
            DownloadConcurrencyMode::Manual => {
                stack.card_highlighted(
                    mix_key(mod_key, 0x2D),
                    SettingsIconSlot::fluent(FluentIcon::Bolt),
                    strings.network_download_manual_threads_label,
                    strings.network_download_manual_threads_desc,
                    hl("network.download_manual_threads"),
                    |right, _| {
                        let options: Vec<String> = DOWNLOAD_MANUAL_THREAD_PRESETS
                            .iter()
                            .map(|&n| n.to_string())
                            .collect();
                        let current = net.normalized_download_manual_threads();
                        let selected = DOWNLOAD_MANUAL_THREAD_PRESETS
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, p)| p.abs_diff(current))
                            .map_or(0, |(i, _)| i);
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        let base_net = net.clone();
                        right.unscoped(|ui| {
                            ui.select_action(
                                SETTINGS_SELECT_DOWNLOAD_THREADS_KEY,
                                desc,
                                move |idx| {
                                    let threads = DOWNLOAD_MANUAL_THREAD_PRESETS
                                        .get(idx)
                                        .copied()
                                        .unwrap_or(1);
                                    let mut draft = base_net.clone();
                                    draft.download_manual_threads = threads;
                                    draft.is_dirty = true;
                                    SettingsEvent::NetworkSettingsDraftChanged(draft)
                                },
                            );
                        });
                    },
                );
            }
            DownloadConcurrencyMode::Adaptive => {
                stack.card_highlighted(
                    mix_key(mod_key, 0x2E),
                    SettingsIconSlot::fluent(FluentIcon::Bolt),
                    strings.network_download_adaptive_max_label,
                    strings.network_download_adaptive_max_desc,
                    hl("network.download_adaptive_max_threads"),
                    |right, _| {
                        let options: Vec<String> = DOWNLOAD_ADAPTIVE_MAX_THREAD_PRESETS
                            .iter()
                            .map(|&n| {
                                if n == 0 {
                                    strings.network_download_adaptive_auto.to_owned()
                                } else {
                                    n.to_string()
                                }
                            })
                            .collect();
                        let current = net.normalized_download_adaptive_max_threads();
                        let selected = DOWNLOAD_ADAPTIVE_MAX_THREAD_PRESETS
                            .iter()
                            .position(|&p| p == current)
                            .unwrap_or(0);
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        let base_net = net.clone();
                        right.unscoped(|ui| {
                            ui.select_action(
                                SETTINGS_SELECT_DOWNLOAD_THREADS_KEY,
                                desc,
                                move |idx| {
                                    let max_threads = DOWNLOAD_ADAPTIVE_MAX_THREAD_PRESETS
                                        .get(idx)
                                        .copied()
                                        .unwrap_or(0);
                                    let mut draft = base_net.clone();
                                    draft.download_adaptive_max_threads = max_threads;
                                    draft.is_dirty = true;
                                    SettingsEvent::NetworkSettingsDraftChanged(draft)
                                },
                            );
                        });
                    },
                );
            }
        }

        // 2. 加速镜像源列表（独立设置卡 + Win11 标准复合 SettingsExpander + 正交可重排容器）。
        stack.custom_row(mix_key(mod_key, 0x2F), |col| {
            col.settings_card_group(mix_key(mod_key, 0x30), |group| {
                group.full_width_card_highlighted(
                    mix_key(mod_key, 0x31),
                    SettingsIconSlot::fluent(FluentIcon::Link),
                    strings.network_mirrors_section,
                    "",
                    hl("network.mirrors"),
                    |slot, _| {
                        slot.row_wrap(mix_key(mod_key, 0x32), 6.0, |btns| {
                            btns.unscoped(|ui| {
                                let presets = MirrorRuleView::multi_source_presets();
                                let preset_labels: Vec<String> = presets
                                    .iter()
                                    .map(|p| p.label.resolve(locale).to_owned())
                                    .collect();
                                let preset_desc = SelectDesc::new(Rect::ZERO, preset_labels)
                                    .with_placeholder(strings.network_mirrors_preset_placeholder);
                                let base_net_preset = net.clone();
                                ui.select_action(
                                    SETTINGS_SELECT_MIRROR_PRESET_KEY,
                                    preset_desc,
                                    move |idx| {
                                        let mut draft = base_net_preset.clone();
                                        if let Some(preset) = presets.get(idx) {
                                            draft.add_mirror_rule_from_preset(preset);
                                            draft.is_dirty = true;
                                        }
                                        SettingsEvent::NetworkSettingsDraftChanged(draft)
                                    },
                                );

                                let mut next_draft = net.clone();
                                next_draft.add_common_source_skeleton(
                                    format!("Custom Mirror {}", next_draft.mirror_rules.len() + 1),
                                    vec![
                                        "github.com".to_owned(),
                                        "objects.githubusercontent.com".to_owned(),
                                    ],
                                );
                                next_draft.is_dirty = true;
                                ui.button_action(
                                    encode_action_key(KIND_NETWORK_ADD_SKELETON, 0),
                                    ButtonDesc::label(strings.network_mirrors_add_skeleton)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Plus),
                                    SettingsEvent::NetworkSettingsDraftChanged(next_draft),
                                );
                                ui.button_action(
                                    encode_action_key(KIND_NETWORK_PROBE_ALL, 0),
                                    ButtonDesc::label(strings.network_mirrors_probe_all)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Refresh)
                                        .with_loading(net.probing_all),
                                    SettingsEvent::NetworkProbeMirrorsRequested,
                                );
                                ui.button_action(
                                    encode_action_key(KIND_NETWORK_SORT_LATENCY, 0),
                                    ButtonDesc::label(strings.network_mirrors_sort_latency)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Sort),
                                    SettingsEvent::MirrorRulesSortedByLatency,
                                );
                                ui.button_action(
                                    encode_action_key(KIND_NETWORK_RESTORE_BUILTIN_MIRRORS, 0),
                                    ButtonDesc::label(strings.network_mirrors_restore_builtin)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Restore),
                                    SettingsEvent::NetworkRestoreBuiltinMirrorsRequested,
                                );
                            });
                        });
                    },
                );

                group.card(
                    mix_key(mod_key, 0x310),
                    SettingsIconSlot::fluent(FluentIcon::Globe),
                    strings.network_mirror_routing_label,
                    strings.network_mirror_routing_desc,
                    |right, _| {
                        let options = vec![
                            strings.network_mirror_routing_auto.to_owned(),
                            strings.network_mirror_routing_direct.to_owned(),
                            strings.network_mirror_routing_mirror_first.to_owned(),
                        ];
                        let selected = match net.mirror_routing_mode {
                            MirrorRoutingMode::Auto => 0,
                            MirrorRoutingMode::DirectOnly => 1,
                            MirrorRoutingMode::MirrorFirst => 2,
                        };
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        let base_net = net.clone();
                        right.unscoped(|ui| {
                            ui.select_action(
                                SETTINGS_SELECT_MIRROR_ROUTING_KEY,
                                desc,
                                move |idx| {
                                    let mut draft = base_net.clone();
                                    draft.mirror_routing_mode = match idx {
                                        1 => MirrorRoutingMode::DirectOnly,
                                        2 => MirrorRoutingMode::MirrorFirst,
                                        _ => MirrorRoutingMode::Auto,
                                    };
                                    draft.is_dirty = true;
                                    SettingsEvent::NetworkSettingsDraftChanged(draft)
                                },
                            );
                        });
                    },
                );

                if let Some((deleted_idx, deleted)) =
                    view_state.deleted_mirror_rules_stack.last()
                {
                    let stack_len = view_state.deleted_mirror_rules_stack.len();
                    let undo_subtitle = if stack_len > 1 {
                        format!("{} ({stack_len})", deleted.name)
                    } else {
                        deleted.name.clone()
                    };
                    let mut restored_draft = net.clone();
                    let insert_at = (*deleted_idx).min(restored_draft.mirror_rules.len());
                    restored_draft
                        .mirror_rules
                        .insert(insert_at, deleted.clone());
                    restored_draft.renumber_mirror_priorities();
                    restored_draft.is_dirty = true;
                    group.card(
                        mix_key(mod_key, 0x312),
                        SettingsIconSlot::fluent(FluentIcon::Restore),
                        strings.network_mirror_undo_banner,
                        undo_subtitle,
                        |right, _| {
                            right.unscoped(|ui| {
                                ui.button_action(
                                    SETTINGS_MIRROR_UNDO_REMOVE_KEY,
                                    ButtonDesc::label(strings.network_mirror_undo_btn)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Restore),
                                    SettingsEvent::NetworkSettingsDraftChanged(restored_draft),
                                );
                            });
                        },
                    );
                }

                fn mirror_draft_event(
                    net: &crate::state::NetworkSettingsState,
                    mutate: impl FnOnce(&mut Vec<crate::state::MirrorRuleView>) -> bool,
                ) -> SettingsEvent {
                    let mut next = net.clone();
                    if mutate(&mut next.mirror_rules) {
                        next.renumber_mirror_priorities();
                        next.is_dirty = true;
                    }
                    SettingsEvent::NetworkSettingsDraftChanged(next)
                }
                fn mirror_rule_draft_event(
                    net: &crate::state::NetworkSettingsState,
                    idx: usize,
                    mutate: impl FnOnce(&mut crate::state::MirrorRuleView),
                ) -> SettingsEvent {
                    mirror_draft_event(net, |rules| {
                        if let Some(r) = rules.get_mut(idx) {
                            mutate(r);
                            true
                        } else {
                            false
                        }
                    })
                }

                let reorder_ctrl = &view_state.mirror_reorder;
                let drag_active =
                    reorder_ctrl.is_dragging() || reorder_ctrl.keyboard_grabbed_item_id().is_some();
                let transition_cfg = LayoutTransitionConfig::default()
                    .with_dataset_epoch(reorder_ctrl.reorder_commit_revision())
                    .with_suppressed(drag_active);
                let indexed_rules: Vec<(usize, &MirrorRuleView)> =
                    net.mirror_rules.iter().enumerate().collect();
                let total_rules = net.mirror_rules.len();
                let mirrors_expanded = view_state.is_section_expanded("network.mirrors");
                let mirrors_summary = format_mirrors_list_summary(&net.mirror_rules, strings);
                group.custom_row(mix_key(mod_key, 0x3F0), |ui| {
                    ui.unscoped(|outer_ui| {
                        outer_ui.settings_expander_with_icon_slot(
                            SETTINGS_EXPANDER_NETWORK_MIRRORS_KEY,
                            SettingsIconSlot::fluent(FluentIcon::Globe),
                            strings.network_mirrors_list_title,
                            mirrors_summary,
                            mirrors_expanded,
                            |mirrors_body| {
                                mirrors_body.custom_row(mix_key(mod_key, 0x3F1), |list_host| {
                    list_host.list_with_config(
                        SETTINGS_MIRROR_RULES_LIST_KEY,
                        &indexed_rules,
                        ListConfig::vertical(typography::geometry::SETTINGS_CARD_STACK_GAP),
                        transition_cfg,
                        |(_, rule)| mirror_rule_key_hash(&rule.id),
                        |item_ui, &(idx, rule)| {
                            let stable_id = mirror_rule_key_hash(&rule.id);
                            let row_key = mix_key(mod_key, 0x400 + (stable_id & 0xFFFF_FFFF));
                            let expander_key = settings_mirror_rule_expander_key_for_id(&rule.id);
                            let section_key = mirror_rule_section_key(&rule.id, idx);
                            let expanded = view_state.is_section_expanded(&section_key);
                            let display_title = format_mirror_display_title(&rule.name);

                            let target_summary = if rule.target.trim().is_empty() {
                                strings.network_mirror_target_empty
                            } else {
                                rule.target.trim()
                            };
                            let (status_dot_token, status_label) = match &rule.probe_status {
                                MirrorProbeStatus::Reachable { latency_ms } => {
                                    let tok = if *latency_ms < 300 {
                                        Token::SUCCESS
                                    } else if *latency_ms < 1000 {
                                        Token::WARNING
                                    } else {
                                        Token::ERROR
                                    };
                                    (Some(tok), Some(format!("{latency_ms} ms")))
                                }
                                MirrorProbeStatus::Failed { .. } => (
                                    Some(Token::ERROR),
                                    Some(strings.network_mirror_status_unreachable.to_owned()),
                                ),
                                MirrorProbeStatus::Probing => (
                                    Some(Token::ACCENT),
                                    Some(strings.network_mirror_status_probing.to_owned()),
                                ),
                                MirrorProbeStatus::Idle => (None, None),
                            };
                            let is_unreachable =
                                matches!(rule.probe_status, MirrorProbeStatus::Failed { .. });

                            let hosts_summary = if rule.source_hosts.is_empty() {
                                strings.network_mirror_hosts_any.to_owned()
                            } else {
                                rule.source_hosts.join(", ")
                            };
                            let overview_subtitle = match &rule.probe_status {
                                MirrorProbeStatus::Reachable { latency_ms } => {
                                    format!("{hosts_summary} · {latency_ms} ms")
                                }
                                MirrorProbeStatus::Failed { reason } => {
                                    format!(
                                        "{hosts_summary} · {}: {reason}",
                                        strings.network_mirror_probe_detail_failed
                                    )
                                }
                                MirrorProbeStatus::Probing => {
                                    format!(
                                        "{hosts_summary} · {}",
                                        strings.network_mirror_status_probing
                                    )
                                }
                                MirrorProbeStatus::Idle => hosts_summary,
                            };

                            let scope_key =
                                reorder_item_scope_key(SETTINGS_MIRROR_RULES_LIST_KEY, stable_id);
                            let wrapper_key =
                                reorder_item_wrapper_key(SETTINGS_MIRROR_RULES_LIST_KEY, stable_id);
                            let handle_key =
                                reorder_handle_key(SETTINGS_MIRROR_RULES_LIST_KEY, stable_id);
                            let active_highlight = item_ui.ctx.is_hovered(wrapper_key)
                                || item_ui.ctx.is_hovered(handle_key)
                                || item_ui.ctx.focused == Some(handle_key)
                                || item_ui.ctx.focused == Some(wrapper_key);
                            let grabbed = reorder_ctrl.is_item_grabbed(stable_id);
                            let keyboard_grabbed =
                                reorder_ctrl.keyboard_grabbed_item_id() == Some(stable_id);
                            let handle_widget = ReorderHandleSlotWidget::new(
                                SETTINGS_MIRROR_RULES_LIST_KEY,
                                stable_id,
                                display_title.as_str(),
                                idx + 1,
                                total_rules,
                                SettingsIconSlot::ExplicitlyIconless,
                                active_highlight,
                                grabbed,
                                keyboard_grabbed,
                            );
                            let focus_scope = FocusScope::new(ScopeId::from_raw(scope_key))
                                .with_shortcut_context(builtin_contexts::REORDERABLE_ITEM);
                            let mut wrapper_desc = RawNodeDesc::container()
                                .column()
                                .width(Dim::percent(100.0))
                                .gap(0.0);
                            wrapper_desc.min_width = Dim::px(0.0);
                            wrapper_desc.flex_shrink = 0.0;
                            item_ui.focus_scope(focus_scope, |scoped| {
                                scoped.container(wrapper_key, wrapper_desc, |card_ui| {
                                    card_ui.settings_expander_with_header_control(
                                        expander_key,
                                        None,
                                        display_title.as_str(),
                                        target_summary,
                                        expanded,
                                        |header_right| {
                                            // 头卡右侧：状态圆点紧邻左侧延迟/不可达文本（6px 间距），其后留出 12px 防误触间距再排测速按钮与开关。
                                            header_right.row_center(
                                                mix_key(row_key, 0x1),
                                                12.0,
                                                |ctrls| {
                                                    if let (Some(dot_token), Some(label_text)) =
                                                        (status_dot_token, status_label.as_deref())
                                                    {
                                                        ctrls.row_center(
                                                            mix_key(row_key, 0x20),
                                                            6.0,
                                                            |status_ui| {
                                                                let mut dot_desc =
                                                                    RawNodeDesc::container()
                                                                        .width(Dim::px(6.0))
                                                                        .height(Dim::px(6.0))
                                                                        .radius(4.0)
                                                                        .fill_token(u32::from(
                                                                            dot_token.raw(),
                                                                        ));
                                                                dot_desc.flex_shrink = 0.0;
                                                                status_ui.container(
                                                                    mix_key(row_key, 0x2),
                                                                    dot_desc,
                                                                    |_| {},
                                                                );
                                                                if is_unreachable {
                                                                    status_ui.text_colored(
                                                                        mix_key(row_key, 0x21),
                                                                        label_text,
                                                                        unbound_app::prelude::TextStyle {
                                                                            weight: typography::weight::SEMIBOLD,
                                                                            ..unbound_app::prelude::TextStyle::sized(
                                                                                typography::font_size::CAPTION,
                                                                            )
                                                                        },
                                                                        Token::ERROR,
                                                                    );
                                                                } else {
                                                                    status_ui.text_muted(
                                                                        mix_key(row_key, 0x21),
                                                                        label_text,
                                                                        typography::font_size::CAPTION,
                                                                    );
                                                                }
                                                            },
                                                        );
                                                    }

                                                    ctrls.unscoped(|ctrl_ui| {
                                                        ctrl_ui.button_action(
                                                            encode_action_key(
                                                                KIND_MIRROR_PROBE_ONE,
                                                                idx as u32,
                                                            ),
                                                            ButtonDesc::label(
                                                                strings.network_mirror_probe_one,
                                                            )
                                                            .variant(ButtonVariant::Secondary)
                                                            .size(ButtonSize::Sm),
                                                            SettingsEvent::NetworkProbeSingleMirrorRequested(
                                                                rule.id.clone(),
                                                            ),
                                                        );

                                                        let en_key = encode_action_key(
                                                            KIND_MIRROR_TOGGLE_ENABLED,
                                                            idx as u32,
                                                        );
                                                        ctrl_ui.bind_action(
                                                            en_key,
                                                            mirror_rule_draft_event(
                                                                net,
                                                                idx,
                                                                |r| {
                                                                    r.enabled = !r.enabled;
                                                                },
                                                            ),
                                                        );
                                                        ctrl_ui.switch(
                                                            en_key,
                                                            SwitchDesc::on(rule.enabled),
                                                        );
                                                    });
                                                },
                                            );
                                        },
                                        |body| {
                                            // 子行 1：规则概览（内置/自定义纯次级文本 + 完整匹配域名 + 详细测速/失败原因）。
                                            body.row(
                                                mix_key(row_key, 0x10),
                                                strings.network_mirror_overview_label,
                                                overview_subtitle,
                                                |right, _| {
                                                    let origin_label = if rule.builtin {
                                                        strings.network_mirror_builtin_badge
                                                    } else {
                                                        strings.network_mirror_custom_badge
                                                    };
                                                    right.text_muted(
                                                        mix_key(row_key, 0x1B),
                                                        origin_label,
                                                        typography::font_size::BODY,
                                                    );
                                                },
                                            );

                                            // 子行 2：规则名称输入框（50px 单字段标准行）。
                                            let name_input_key =
                                                settings_mirror_rule_name_input_key(&rule.id);
                                            body.row(
                                                mix_key(row_key, 0x11),
                                                strings.network_mirror_name_label,
                                                "",
                                                |right, _| {
                                                    right.unscoped(|u| {
                                                        u.text_input(
                                                    name_input_key,
                                                    TextInputDesc::new(Rect::ZERO).placeholder(
                                                        strings.network_mirror_name_placeholder,
                                                    ),
                                                );
                                                    });
                                                },
                                            );

                                            // 子行 3：匹配域名 / URL 前缀输入框（50px 单字段标准行）。
                                            let hosts_input_key =
                                                settings_mirror_rule_hosts_input_key(&rule.id);
                                            body.row(
                                                mix_key(row_key, 0x12),
                                                strings.network_mirror_hosts_label,
                                                strings.network_mirror_hosts_desc,
                                                |right, _| {
                                                    right.unscoped(|u| {
                                                        u.text_input(
                                                    hosts_input_key,
                                                    TextInputDesc::new(Rect::ZERO).placeholder(
                                                        strings.network_mirror_hosts_placeholder,
                                                    ),
                                                );
                                                    });
                                                },
                                            );

                                            // 子行 4：重写模式切换（PrefixWrap / HostReplace / PathTemplate）。
                                            let mode_options = vec![
                                                strings.network_mirror_mode_prefix.to_owned(),
                                                strings.network_mirror_mode_host.to_owned(),
                                                strings.network_mirror_mode_template.to_owned(),
                                            ];
                                            let selected_mode = match rule.mode {
                                                MirrorRewriteMode::PrefixWrap => 0,
                                                MirrorRewriteMode::HostReplace => 1,
                                                MirrorRewriteMode::PathTemplate => 2,
                                            };
                                            let mut mode_desc =
                                                SelectDesc::new(Rect::ZERO, mode_options);
                                            mode_desc.initial_selection = Some(selected_mode);
                                            let base_net_mode = net.clone();
                                            let mode_rule_id = rule.id.clone();
                                            let mode_select_key =
                                                settings_mirror_rule_mode_select_key_for_id(
                                                    &rule.id,
                                                );
                                            body.row(
                                                mix_key(row_key, 0x13),
                                                strings.network_mirror_mode_label,
                                                "",
                                                |right, _| {
                                                    right.unscoped(|u| {
                                                        u.select_action(
                                                    mode_select_key,
                                                    mode_desc,
                                                    move |mode_idx| {
                                                        let mut draft = base_net_mode.clone();
                                                        if let Some(r) = draft
                                                            .mirror_rules
                                                            .iter_mut()
                                                            .find(|r| r.id == mode_rule_id)
                                                        {
                                                            r.mode = match mode_idx {
                                                                1 => MirrorRewriteMode::HostReplace,
                                                                2 => {
                                                                    MirrorRewriteMode::PathTemplate
                                                                }
                                                                _ => MirrorRewriteMode::PrefixWrap,
                                                            };
                                                            draft.is_dirty = true;
                                                        }
                                                        SettingsEvent::NetworkSettingsDraftChanged(
                                                            draft,
                                                        )
                                                    },
                                                );
                                                    });
                                                },
                                            );

                                            // 子行 5：目标地址或路径模板输入框（50px 单字段标准行）。
                                            let target_input_key =
                                                settings_mirror_rule_target_input_key(&rule.id);
                                            let (target_label, target_desc, target_placeholder) =
                                                if rule.mode == MirrorRewriteMode::PathTemplate {
                                                    (
                                                        strings.network_mirror_template_label,
                                                        strings.network_mirror_template_hint,
                                                        strings.network_mirror_template_placeholder,
                                                    )
                                                } else {
                                                    (
                                                        strings.network_mirror_target_label,
                                                        "",
                                                        strings.network_mirror_target_placeholder,
                                                    )
                                                };
                                            body.row(
                                                mix_key(row_key, 0x14),
                                                target_label,
                                                target_desc,
                                                |right, _| {
                                                    right.unscoped(|u| {
                                                        u.text_input(
                                                            target_input_key,
                                                            TextInputDesc::new(Rect::ZERO)
                                                                .placeholder(target_placeholder),
                                                        );
                                                    });
                                                },
                                            );

                                            // 子行 6：纯内存实时改写预览条（有效态静默无胶囊，异常态由下方子行 7 AlertDesc 承载）。
                                            let sample_url = rule.sample_origin_url();
                                            let preview_res =
                                                rule.preview_rewrite_checked(&sample_url);
                                            let preview_subtitle = match &preview_res {
                                                Ok(rewritten) => rewritten.clone(),
                                                Err(_) => strings
                                                    .network_mirror_preview_unavailable
                                                    .to_owned(),
                                            };
                                            body.row(
                                                mix_key(row_key, 0x15),
                                                strings.network_mirror_preview_label,
                                                preview_subtitle,
                                                |_, _| {},
                                            );

                                            // 子行 7（按需）：结构化校验错误提示条。
                                            if let Err(validation_err) = rule.validate() {
                                                body.custom_row(mix_key(row_key, 0x17), |row| {
                                                    row.alert(
                                                        mix_key(row_key, 0x18),
                                                        AlertDesc::new(
                                                            Rect::ZERO,
                                                            Severity::Error,
                                                            validation_err.message,
                                                        )
                                                        .copyable(false),
                                                    );
                                                });
                                            }

                                            // 子行 8：镜像绕过代理开关。
                                            let toggled_bypass =
                                                mirror_rule_draft_event(net, idx, |r| {
                                                    r.bypass_proxy = !r.bypass_proxy;
                                                });
                                            body.row(
                                                mix_key(row_key, 0x19),
                                                strings.network_mirror_bypass_proxy,
                                                "",
                                                |right, _| {
                                                    right.unscoped(|u| {
                                                        let bypass_key = encode_action_key(
                                                            KIND_MIRROR_TOGGLE_BYPASS,
                                                            idx as u32,
                                                        );
                                                        u.bind_action(bypass_key, toggled_bypass);
                                                        u.switch(
                                                            bypass_key,
                                                            SwitchDesc::on(rule.bypass_proxy),
                                                        );
                                                    });
                                                },
                                            );

                                            // 子行 9：失败回退原站开关。
                                            let toggled_fb =
                                                mirror_rule_draft_event(net, idx, |r| {
                                                    r.fallback_to_origin = !r.fallback_to_origin;
                                                });
                                            body.row(
                                                mix_key(row_key, 0x1A),
                                                strings.network_mirror_fallback,
                                                "",
                                                |right, _| {
                                                    right.unscoped(|u| {
                                                        let fb_key = encode_action_key(
                                                            KIND_MIRROR_TOGGLE_FALLBACK,
                                                            idx as u32,
                                                        );
                                                        u.bind_action(fb_key, toggled_fb);
                                                        u.switch(
                                                            fb_key,
                                                            SwitchDesc::on(rule.fallback_to_origin),
                                                        );
                                                    });
                                                },
                                            );

                                            // 子行 10：删除操作（已彻底移除旧上移/下移按钮，排序统一由左侧抓手与键盘重排驱动）。
                                            let removed = mirror_draft_event(net, |rules| {
                                                if idx < rules.len() {
                                                    rules.remove(idx);
                                                    true
                                                } else {
                                                    false
                                                }
                                            });
                                            body.row(
                                                mix_key(row_key, 0x1C),
                                                strings.network_mirror_actions_label,
                                                "",
                                                |right, _| {
                                                    right.unscoped(|u| {
                                                        u.button_action(
                                                            encode_action_key(
                                                                KIND_MIRROR_REMOVE,
                                                                idx as u32,
                                                            ),
                                                            ButtonDesc::label(
                                                                strings.network_mirror_remove,
                                                            )
                                                            .variant(ButtonVariant::Subtle)
                                                            .size(ButtonSize::Sm)
                                                            .shell_icon(FluentIcon::Delete),
                                                            removed,
                                                        );
                                                    });
                                                },
                                            );
                                        },
                                    );
                                    let hlayout = RawNodeDesc::container()
                                        .absolute()
                                        .bounds(
                                            REORDER_HANDLE_INSET_X,
                                            24.0,
                                            REORDER_HANDLE_SLOT_WIDTH,
                                            REORDER_HANDLE_SLOT_HEIGHT,
                                        )
                                        .stop_pointer_bubble();
                                    card_ui.add_with_layout(handle_key, hlayout, handle_widget);
                                });
                            });
                        },
                    );
                    // 列表级无障碍 LiveRegion 节点：位置变更或取消时向 AccessKit 发布 Polite 播报。
                    let live_key = reorder_live_region_key(SETTINGS_MIRROR_RULES_LIST_KEY);
                    let live_text = reorder_ctrl.last_announcement.clone().unwrap_or_default();
                    let mut live_desc = RawNodeDesc::container()
                        .width(Dim::px(0.0))
                        .height(Dim::px(0.0));
                    live_desc.flex_shrink = 0.0;
                    list_host.container_semantic(
                        live_key,
                        live_desc,
                        SemanticIntent::new(Role::Status, live_text).with_live(Live::Polite),
                        |_| {},
                    );
                    // 活跃指针拖拽态：在顶层 Overlay 发射 2px 强调色插入线与紧凑 44px 幽灵条。
                    if let Some(session) = reorder_ctrl.drag.as_ref().filter(|s| s.active) {
                        let list_rect = list_host
                            .widget_rect(SETTINGS_MIRROR_RULES_LIST_KEY)
                            .unwrap_or_else(|| list_host.viewport_rect());
                        let item_rects: Vec<(u64, Rect)> = net
                            .mirror_rules
                            .iter()
                            .filter_map(|r| {
                                let id = mirror_rule_key_hash(&r.id);
                                list_host
                                    .widget_rect(reorder_item_wrapper_key(
                                        SETTINGS_MIRROR_RULES_LIST_KEY,
                                        id,
                                    ))
                                    .map(|rect| (id, rect))
                            })
                            .collect();
                        if let Some(line_rect) =
                            reorder_ctrl.insertion_line_rect(list_rect, &item_rects)
                        {
                            let line_key =
                                reorder_insertion_line_key(SETTINGS_MIRROR_RULES_LIST_KEY);
                            let line_entry = OverlayEntry::tooltip(
                                line_key,
                                SETTINGS_MIRROR_RULES_LIST_KEY,
                                line_rect,
                            );
                            list_host.overlay_layer(line_key, line_entry, |ov| {
                                let mut desc = RawNodeDesc::container()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::percent(100.0));
                                desc.flex_shrink = 0.0;
                                ov.add_with_layout(
                                    mix_key(line_key, 0x1),
                                    desc,
                                    ReorderInsertionLineWidget::default(),
                                );
                            });
                        }
                        if let Some(ghost_rect) = reorder_ctrl.ghost_bar_rect(list_rect.size.x) {
                            let ghost_key =
                                reorder_ghost_overlay_key(SETTINGS_MIRROR_RULES_LIST_KEY);
                            let ghost_entry = OverlayEntry::tooltip(
                                ghost_key,
                                SETTINGS_MIRROR_RULES_LIST_KEY,
                                ghost_rect,
                            );
                            let ghost_title = session.ghost_title.clone();
                            list_host.overlay_layer(ghost_key, ghost_entry, |ov| {
                                let mut desc = RawNodeDesc::container()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::percent(100.0));
                                desc.flex_shrink = 0.0;
                                ov.add_with_layout(
                                    mix_key(ghost_key, 0x1),
                                    desc,
                                    ReorderGhostBarWidget::new(ghost_title),
                                );
                            });
                        }
                    }
                                });
                            },
                        );
                    });
                });
            });
        });
    });

    // 3. 低频「高级设置 / 档案管理」独立分组（与上方镜像源区块拉开清晰的模块间距）。
    let advanced_expanded = view_state.is_section_expanded("network.advanced")
        || hl("network.profile_mode")
        || hl("network.timeout");
    page.card_group(mix_key(mod_key, 0x4F), |adv_stack| {
        adv_stack.custom_row(mix_key(mod_key, 0x50), |row| {
            row.unscoped(|ui| {
                ui.settings_expander_with_icon_slot(
                    SETTINGS_EXPANDER_NETWORK_ADVANCED_KEY,
                    SettingsIconSlot::fluent(FluentIcon::Settings),
                    strings.network_advanced_section,
                    strings.network_advanced_desc,
                    advanced_expanded,
                    |body| {
                        // 超时档位选择（5..=300 秒）。
                        body.row_highlighted(
                            mix_key(mod_key, 0x27),
                            strings.network_proxy_timeout_label,
                            "",
                            hl("network.timeout"),
                            |right, _| {
                                let options: Vec<String> = NETWORK_TIMEOUT_PRESETS
                                    .iter()
                                    .map(|secs| format!("{secs}s"))
                                    .collect();
                                let current = net.proxy.clamped_timeout_secs();
                                let selected = NETWORK_TIMEOUT_PRESETS
                                    .iter()
                                    .enumerate()
                                    .min_by_key(|(_, p)| p.abs_diff(current))
                                    .map_or(1, |(i, _)| i);
                                let mut desc = SelectDesc::new(Rect::ZERO, options);
                                desc.initial_selection = Some(selected);
                                let base_net = net.clone();
                                right.unscoped(|ui| {
                                    ui.select_action(
                                        SETTINGS_SELECT_NETWORK_TIMEOUT_KEY,
                                        desc,
                                        move |idx| {
                                            let secs = NETWORK_TIMEOUT_PRESETS
                                                .get(idx)
                                                .copied()
                                                .unwrap_or(
                                                    crate::state::DEFAULT_NETWORK_TIMEOUT_SECS,
                                                );
                                            let mut draft = base_net.clone();
                                            draft.proxy.timeout_secs = secs;
                                            draft.is_dirty = true;
                                            SettingsEvent::NetworkSettingsDraftChanged(draft)
                                        },
                                    );
                                });
                            },
                        );

                        // 配置来源（共享档案 / 本应用独立覆盖）。
                        body.row_highlighted(
                            mix_key(mod_key, 0x11),
                            strings.network_profile_label,
                            "",
                            hl("network.profile_mode"),
                            |right, _| {
                                let options = vec![
                                    strings.network_profile_shared.to_owned(),
                                    strings.network_profile_override.to_owned(),
                                ];
                                let selected = match net.profile_mode {
                                    NetworkProfileMode::Shared => 0,
                                    NetworkProfileMode::Independent => 1,
                                };
                                let mut desc = SelectDesc::new(Rect::ZERO, options);
                                desc.initial_selection = Some(selected);
                                right.unscoped(|ui| {
                                    ui.select_action(
                                        SETTINGS_SELECT_NETWORK_PROFILE_KEY,
                                        desc,
                                        |idx| {
                                            let mode = match idx {
                                                1 => NetworkProfileMode::Independent,
                                                _ => NetworkProfileMode::Shared,
                                            };
                                            SettingsEvent::NetworkProfileModeChanged(mode)
                                        },
                                    );
                                });
                            },
                        );

                        // 档案导入 / 导出操作。
                        body.custom_row(mix_key(mod_key, 0x12), |row| {
                            row.row_start(mix_key(mod_key, 0x13), 8.0, |btns| {
                                btns.unscoped(|ui| {
                                    ui.button_action(
                                        encode_action_key(KIND_NETWORK_IMPORT, 0),
                                        ButtonDesc::label(strings.network_btn_import)
                                            .variant(ButtonVariant::Secondary)
                                            .size(ButtonSize::Sm)
                                            .shell_icon(FluentIcon::Download),
                                        SettingsEvent::NetworkImportProfileRequested,
                                    );
                                    ui.button_action(
                                        encode_action_key(KIND_NETWORK_EXPORT, 0),
                                        ButtonDesc::label(strings.network_btn_export)
                                            .variant(ButtonVariant::Secondary)
                                            .size(ButtonSize::Sm)
                                            .shell_icon(FluentIcon::Upload),
                                        SettingsEvent::NetworkExportProfileRequested,
                                    );
                                });
                            });
                        });
                    },
                );
            });
        });
    });

    // 4. 宿主选项扩展与底部扩展区块插槽。
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Network),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Network),
        store,
    );
}

fn localize_connectivity_summary<'a>(summary: &'a str, strings: &SettingsStrings) -> &'a str {
    let lower = summary.to_ascii_lowercase();
    if lower.starts_with("tls/certificate verification failed") {
        strings.network_connectivity_err_tls
    } else if lower.starts_with("connection timed out") {
        strings.network_connectivity_err_timeout
    } else if lower.starts_with("dns lookup failed") {
        strings.network_connectivity_err_dns
    } else if lower.starts_with("connection was refused") {
        strings.network_connectivity_err_refused
    } else if lower.starts_with("network connection failed") {
        strings.network_connectivity_err_generic
    } else {
        summary
    }
}

fn format_mirror_display_title(raw_name: &str) -> String {
    let trimmed = raw_name.trim();
    if let Some(inner) = trimmed
        .strip_prefix("GitHub Mirror (")
        .and_then(|s| s.strip_suffix(')'))
    {
        inner.trim().to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn format_mirrors_list_summary(rules: &[MirrorRuleView], strings: &SettingsStrings) -> String {
    let total = rules.len();
    if total == 0 {
        return strings.network_mirrors_empty.to_owned();
    }
    let mut reachable = 0usize;
    let mut failed = 0usize;
    let mut best_ms: Option<u32> = None;
    for rule in rules {
        match rule.probe_status {
            MirrorProbeStatus::Reachable { latency_ms } => {
                reachable += 1;
                best_ms = Some(best_ms.map_or(latency_ms, |b| b.min(latency_ms)));
            }
            MirrorProbeStatus::Failed { .. } => {
                failed += 1;
            }
            MirrorProbeStatus::Probing | MirrorProbeStatus::Idle => {}
        }
    }
    let mut parts = Vec::with_capacity(3);
    parts.push(strings.fmt_network_mirrors_summary_total(total));
    if reachable > 0 {
        parts.push(strings.fmt_network_mirrors_summary_reachable(reachable));
    }
    if let Some(best) = best_ms {
        parts.push(strings.fmt_network_mirrors_summary_best(best));
    } else if failed > 0 {
        parts.push(strings.fmt_network_mirrors_summary_unreachable(failed));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::format_mirrors_list_summary;
    use crate::i18n::SettingsStrings;
    use crate::state::{MirrorProbeStatus, MirrorRuleView};
    use unbound_i18n::Locale;

    fn sample_rule(id: &str, probe_status: MirrorProbeStatus) -> MirrorRuleView {
        MirrorRuleView {
            id: id.to_owned(),
            probe_status,
            ..Default::default()
        }
    }

    #[test]
    fn mirrors_list_summary_uses_seven_locale_catalog_without_sniffing() {
        let empty: [MirrorRuleView; 0] = [];
        for locale in Locale::ALL {
            let strings = SettingsStrings::for_locale(locale);
            assert_eq!(
                format_mirrors_list_summary(&empty, &strings),
                strings.network_mirrors_empty
            );
        }

        let all_idle = [
            sample_rule("m1", MirrorProbeStatus::Idle),
            sample_rule("m2", MirrorProbeStatus::Idle),
        ];
        let single_reachable = [sample_rule(
            "m1",
            MirrorProbeStatus::Reachable { latency_ms: 42 },
        )];
        let mixed = [
            sample_rule("m1", MirrorProbeStatus::Reachable { latency_ms: 42 }),
            sample_rule(
                "m2",
                MirrorProbeStatus::Failed {
                    reason: String::from("timeout"),
                },
            ),
        ];
        let failed_only = [sample_rule(
            "m1",
            MirrorProbeStatus::Failed {
                reason: String::from("timeout"),
            },
        )];

        let en = SettingsStrings::for_locale(Locale::EnUs);
        assert_eq!(
            format_mirrors_list_summary(&all_idle, &en),
            en.fmt_network_mirrors_summary_total(2)
        );
        let en_single = format_mirrors_list_summary(&single_reachable, &en);
        let en_mixed = format_mirrors_list_summary(&mixed, &en);
        let en_failed = format_mirrors_list_summary(&failed_only, &en);
        assert_eq!(en_single, "1 mirror · 1 reachable · best 42 ms");
        assert_eq!(en_mixed, "2 mirrors · 1 reachable · best 42 ms");
        assert_eq!(en_failed, "1 mirror · 1 unreachable");

        let zh_cn = SettingsStrings::for_locale(Locale::ZhCn);
        let zh_tw = SettingsStrings::for_locale(Locale::ZhTw);
        assert_ne!(
            format_mirrors_list_summary(&mixed, &zh_tw),
            format_mirrors_list_summary(&mixed, &zh_cn)
        );
        assert_ne!(
            format_mirrors_list_summary(&failed_only, &zh_tw),
            format_mirrors_list_summary(&failed_only, &zh_cn)
        );

        for locale in [Locale::JaJp, Locale::KoKr, Locale::DeDe, Locale::FrFr] {
            let s = SettingsStrings::for_locale(locale);
            assert_ne!(
                format_mirrors_list_summary(&single_reachable, &s),
                en_single
            );
            assert_ne!(format_mirrors_list_summary(&mixed, &s), en_mixed);
            assert_ne!(format_mirrors_list_summary(&failed_only, &s), en_failed);
        }
    }
}
