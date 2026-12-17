//! 安装产物管理条件内置模块（ADR-0135：快捷方式、文件关联、PATH 与 UAC 批量暂存提交）。

use unbound_abi::{Align, Dim, Edges, RawNodeDesc};
use unbound_app::mix_key;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::SettingsStore;
use unbound_theme::Token;
use unbound_theme::{CornerRole, typography};
use unbound_widgets::{
    AlertDesc, BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant, Severity,
    ShellIconDesc, SwitchDesc,
};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::install_artifacts::{
    InstallArtifactCategory, InstallArtifactKind, InstallArtifactStatus, InstallArtifactsPhase,
    InstallArtifactsStrings, InstallScope,
};
use crate::module::BuiltinSettingsModule;

use super::super::keys::*;
use super::super::overlays::DisabledAwareWidget;
use super::super::{SettingsExtensionSlot, SettingsRenderHooks, SettingsViewConfig};

pub(super) fn render_installation_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x1a57_a110);
    let i18n = InstallArtifactsStrings::for_locale(config.locale);
    let inst = &view_state.install_artifacts;
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let is_busy = inst.phase.is_busy();

    // 1. 顶部作用域与重新检查概览卡片。
    let scope_title = match inst.scope {
        InstallScope::PerUser => i18n.scope_per_user,
        InstallScope::PerMachine => i18n.scope_per_machine,
    };
    let scope_subtitle = match &inst.phase {
        InstallArtifactsPhase::Refreshing => i18n.phase_refreshing,
        InstallArtifactsPhase::Applying => i18n.phase_applying,
        _ => match inst.scope {
            InstallScope::PerUser => i18n.scope_per_user_subtitle,
            InstallScope::PerMachine if inst.is_read_only() => {
                i18n.scope_per_machine_readonly_subtitle
            }
            InstallScope::PerMachine => i18n.scope_per_machine_subtitle,
        },
    };

    page.card_group(mix_key(mod_key, 0x01), |group| {
        group.card_highlighted(
            mix_key(mod_key, 0x02),
            SettingsIconSlot::fluent(FluentIcon::Package),
            scope_title,
            scope_subtitle,
            hl("installation.artifacts"),
            |right, _| {
                let recheck_btn = ButtonDesc::label(i18n.btn_recheck)
                    .variant(ButtonVariant::Secondary)
                    .size(ButtonSize::Sm)
                    .shell_icon(FluentIcon::Refresh);
                right.unscoped(|ui| {
                    if is_busy {
                        ui.add(
                            SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY,
                            DisabledAwareWidget {
                                inner: recheck_btn,
                                disabled: true,
                            },
                        );
                    } else {
                        ui.button_action(
                            SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY,
                            recheck_btn,
                            SettingsEvent::InstallArtifactRefresh,
                        );
                    }
                });
            },
        );
    });

    // 2. 作用域模式横幅与暂存批量提交栏。
    if inst.uses_staged_batch_mode() {
        page.custom_block(mix_key(mod_key, 0x0F), |col| {
            col.alert(
                mix_key(mod_key, 0x10),
                AlertDesc::new(
                    Rect::ZERO,
                    Severity::Info,
                    i18n.per_machine_elevation_banner,
                )
                .copyable(false),
            );

            if matches!(inst.phase, InstallArtifactsPhase::ElevationCancelled) {
                let cancel_text = inst
                    .last_message
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(i18n.elevation_cancelled_banner);
                col.alert(
                    mix_key(mod_key, 0x11),
                    AlertDesc::new(Rect::ZERO, Severity::Warning, cancel_text).copyable(false),
                );
            }

            if inst.has_pending_changes() {
                let mut batch_bar = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .padding(Edges::ltrb(16.0, 12.0, 16.0, 12.0))
                    .gap(12.0)
                    .align(Align::Center)
                    .radius(CornerRole::Card.base_radius())
                    .fill_token(u32::from(Token::CARD_BG.raw()))
                    .border(u32::from(Token::PRIMARY.raw()), 1.0);
                batch_bar.flex_shrink = 0.0;
                let pending_ops = inst.pending_operations_vec();
                let summary_text = format!(
                    "{} {}",
                    i18n.pending_changes_summary_prefix,
                    inst.pending_count()
                );
                col.container(mix_key(mod_key, 0x12), batch_bar, |bar| {
                    bar.shell_icon(
                        mix_key(mod_key, 0x13),
                        ShellIconDesc::new(FluentIcon::Shield).size(18.0),
                    );
                    bar.col_grow(mix_key(mod_key, 0x14), 2.0, |msg| {
                        msg.text_primary(
                            mix_key(mod_key, 0x15),
                            summary_text,
                            typography::font_size::BODY,
                            typography::weight::SEMIBOLD,
                        );
                    });
                    bar.unscoped(|ui| {
                        let apply_btn = ButtonDesc::label(i18n.btn_apply_changes)
                            .variant(ButtonVariant::Primary)
                            .size(ButtonSize::Sm)
                            .shell_icon(FluentIcon::Shield);
                        let discard_btn = ButtonDesc::label(i18n.btn_discard_changes)
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm);
                        if is_busy {
                            ui.add(
                                SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY,
                                DisabledAwareWidget {
                                    inner: apply_btn,
                                    disabled: true,
                                },
                            );
                            ui.add(
                                SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY,
                                DisabledAwareWidget {
                                    inner: discard_btn,
                                    disabled: true,
                                },
                            );
                        } else {
                            ui.button_action(
                                SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY,
                                apply_btn,
                                SettingsEvent::InstallArtifactApplyBatch {
                                    operations: pending_ops,
                                },
                            );
                            ui.button_action(
                                SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY,
                                discard_btn,
                                SettingsEvent::InstallArtifactDiscardPending,
                            );
                        }
                    });
                });
            }
        });
    } else if inst.is_read_only() {
        page.custom_block(mix_key(mod_key, 0x15), |col| {
            col.alert(
                mix_key(mod_key, 0x16),
                AlertDesc::new(Rect::ZERO, Severity::Warning, i18n.linux_readonly_banner)
                    .copyable(false),
            );
            col.alert(
                mix_key(mod_key, 0x17),
                AlertDesc::new(
                    Rect::ZERO,
                    Severity::Info,
                    format!(
                        "{}: {}",
                        i18n.linux_readonly_command_label,
                        inst.effective_readonly_command_hint()
                    ),
                )
                .copyable(true),
            );
        });
    }

    if let InstallArtifactsPhase::Failed(err_msg) = &inst.phase {
        page.custom_block(mix_key(mod_key, 0x19), |col| {
            col.alert(
                mix_key(mod_key, 0x18),
                AlertDesc::new(Rect::ZERO, Severity::Error, err_msg.clone()).copyable(false),
            );
        });
    }

    // 3. 按分类渲染全部安装产物卡片（含已知内置 7 语种与未来未知扩展产物）。
    for (cat_idx, category) in InstallArtifactCategory::ALL.into_iter().enumerate() {
        let cat_artifacts: Vec<(usize, &crate::install_artifacts::InstallArtifactDescriptor)> =
            inst.artifacts
                .iter()
                .enumerate()
                .filter(|(_, a)| a.category == category)
                .collect();
        if cat_artifacts.is_empty() {
            continue;
        }
        let section_title = i18n.category_title(category);
        let category_icon = match category {
            InstallArtifactCategory::Shortcuts => FluentIcon::Link,
            InstallArtifactCategory::SystemIntegration => FluentIcon::Terminal,
            InstallArtifactCategory::Maintenance => FluentIcon::Settings,
        };
        page.section(
            mix_key(mod_key, 0x20 + cat_idx as u64),
            section_title,
            |section| {
                for (artifact_idx, artifact) in cat_artifacts {
                    let item_hl_id = format!("installation.artifact.{}", artifact.id);
                    let row_key = mix_key(mod_key, 0x1000 + artifact_idx as u64);
                    let label = artifact.resolved_label(config.locale);
                    let base_desc = artifact.resolved_description(config.locale);
                    let effective_desc = if let Some(err) = inst.artifact_errors.get(&artifact.id) {
                        if base_desc.is_empty() {
                            err.clone()
                        } else {
                            format!("{base_desc} — {err}")
                        }
                    } else {
                        base_desc.to_owned()
                    };
                    let artifact_busy = inst.is_artifact_busy(&artifact.id);
                    let artifact_pending = inst.pending_operations.contains_key(&artifact.id);
                    let checked = inst.effective_toggle_checked(artifact);
                    let (status_text, status_variant) = match artifact.state {
                        InstallArtifactStatus::Present => {
                            (i18n.status_present, BadgeVariant::Success)
                        }
                        InstallArtifactStatus::Missing => {
                            (i18n.status_missing, BadgeVariant::Neutral)
                        }
                        InstallArtifactStatus::Drifted => {
                            (i18n.status_drifted, BadgeVariant::Warning)
                        }
                        InstallArtifactStatus::Unavailable => {
                            (i18n.status_unavailable, BadgeVariant::Neutral)
                        }
                    };

                    section.card_highlighted(
                        row_key,
                        SettingsIconSlot::fluent(category_icon),
                        label,
                        effective_desc,
                        hl(&item_hl_id),
                        |right, _| {
                            right.row_start(mix_key(row_key, 0x1), 8.0, |ctrls| {
                                if artifact_busy {
                                    ctrls.badge(
                                        mix_key(row_key, 0x2),
                                        BadgeDesc::new(Rect::ZERO, i18n.badge_applying)
                                            .variant(BadgeVariant::Primary),
                                    );
                                } else if artifact_pending {
                                    ctrls.badge(
                                        mix_key(row_key, 0x3),
                                        BadgeDesc::new(Rect::ZERO, i18n.badge_pending)
                                            .variant(BadgeVariant::Warning),
                                    );
                                } else {
                                    ctrls.badge(
                                        mix_key(row_key, 0x4),
                                        BadgeDesc::new(Rect::ZERO, status_text)
                                            .variant(status_variant),
                                    );
                                }

                                if artifact.mandatory {
                                    ctrls.badge(
                                        mix_key(row_key, 0x5),
                                        BadgeDesc::new(Rect::ZERO, i18n.badge_required)
                                            .variant(BadgeVariant::Neutral),
                                    );
                                }

                                if artifact.can_repair() && !inst.is_read_only() {
                                    let repair_key =
                                        settings_install_artifact_repair_key(artifact_idx);
                                    let repair_btn = ButtonDesc::label(i18n.btn_repair)
                                        .variant(ButtonVariant::Subtle)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Refresh);
                                    ctrls.unscoped(|ui| {
                                        if is_busy || artifact_busy {
                                            ui.add(
                                                repair_key,
                                                DisabledAwareWidget {
                                                    inner: repair_btn,
                                                    disabled: true,
                                                },
                                            );
                                        } else {
                                            ui.button_action(
                                                repair_key,
                                                repair_btn,
                                                SettingsEvent::InstallArtifactRepair {
                                                    id: artifact.id.clone(),
                                                },
                                            );
                                        }
                                    });
                                }

                                if matches!(artifact.kind, InstallArtifactKind::Toggle) {
                                    let toggle_key =
                                        settings_install_artifact_toggle_key(artifact_idx);
                                    let switch_desc = SwitchDesc::labeled("", checked)
                                        .with_state_labels(strings.toggle_on, strings.toggle_off);
                                    let switch_disabled = inst.is_read_only()
                                        || !artifact.is_toggleable()
                                        || is_busy
                                        || artifact_busy;
                                    ctrls.unscoped(|ui| {
                                        if switch_disabled {
                                            ui.add(
                                                toggle_key,
                                                DisabledAwareWidget {
                                                    inner: switch_desc,
                                                    disabled: true,
                                                },
                                            );
                                        } else {
                                            ui.bind_action(
                                                toggle_key,
                                                SettingsEvent::InstallArtifactSetEnabled {
                                                    id: artifact.id.clone(),
                                                    enabled: !checked,
                                                },
                                            );
                                            ui.switch(toggle_key, switch_desc);
                                        }
                                    });
                                }
                            });
                        },
                    );
                }
            },
        );
    }

    // 4. 宿主扩展插槽。
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Installation),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Installation),
        store,
    );
}
