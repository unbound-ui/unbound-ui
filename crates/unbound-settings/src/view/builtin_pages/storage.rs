//! 存储与缓存内置模块（通用缓存目录、最大缓存上限、缺失资源自动清理与数据根模式切换）。
//!
//! 严格不含任何具体数据库引擎实现；数据根切换通过标准化 `StandardAlertDialog` 迁移冲突弹窗确认。

use unbound_app::mix_key;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::maintenance::{ResetPreset, ResetRiskTier};
use unbound_settings_core::{DataRootMode, SettingsStore};
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonVariant, SelectDesc, SwitchDesc, TextInputDesc,
};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::{BuiltinSettingsModule, SettingsModuleId};
use crate::reset::format_reset_bytes;

use super::super::keys::{
    SETTINGS_STORAGE_CACHE_DIR_INPUT_KEY, SETTINGS_STORAGE_CUSTOM_ROOT_INPUT_KEY,
};
use super::super::{SettingsExtensionSlot, SettingsRenderHooks, SettingsViewConfig};

const CACHE_LIMIT_PRESETS_MB: [u32; 6] = [256, 512, 1024, 2048, 4096, 8192];
const DATA_ROOT_MODE_VARIANTS: [DataRootMode; 3] = [
    DataRootMode::Standard,
    DataRootMode::Portable,
    DataRootMode::Custom,
];

fn data_root_mode_label(mode: DataRootMode, strings: &SettingsStrings) -> &'static str {
    match mode {
        DataRootMode::Standard => strings.storage_data_root_standard,
        DataRootMode::Portable => strings.storage_data_root_portable,
        DataRootMode::Custom => strings.storage_data_root_custom,
    }
}

fn probe_existing_entries(path: &str) -> usize {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return 0;
    }
    match std::fs::read_dir(trimmed) {
        Ok(entries) => entries.filter_map(Result::ok).take(1024).count(),
        Err(_) => 0,
    }
}

pub(super) fn render_reset_cleanup_section(
    page: &mut SettingsPage<'_, '_>,
    mod_key: u64,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    locale: unbound_i18n::Locale,
) {
    let reset_key = mix_key(mod_key, 0x30);
    let runtime = &view_state.reset_runtime;

    page.section(reset_key, strings.storage_reset_section_title, |sec| {
        // 预设快捷入口：Safe / SoftReset / HardReset
        sec.card(
            mix_key(reset_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Refresh),
            strings.storage_reset_safe_title,
            strings.storage_reset_safe_desc,
            |right, _| {
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(reset_key, 0x201),
                        ButtonDesc::label(strings.storage_reset_safe_btn)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::ResetPresetRequested(ResetPreset::Safe),
                    );
                });
            },
        );
        sec.card(
            mix_key(reset_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Refresh),
            strings.storage_reset_soft_title,
            strings.storage_reset_soft_desc,
            |right, _| {
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(reset_key, 0x202),
                        ButtonDesc::label(strings.storage_reset_soft_btn)
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm),
                        SettingsEvent::ResetPresetRequested(ResetPreset::SoftReset),
                    );
                });
            },
        );
        sec.card(
            mix_key(reset_key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::Delete),
            strings.storage_reset_hard_title,
            strings.storage_reset_hard_desc,
            |right, _| {
                right.unscoped(|ui| {
                    ui.button_action(
                        mix_key(reset_key, 0x203),
                        ButtonDesc::label(strings.storage_reset_hard_btn)
                            .variant(ButtonVariant::Danger)
                            .size(ButtonSize::Sm),
                        SettingsEvent::ResetPresetRequested(ResetPreset::HardReset),
                    );
                });
            },
        );

        // 执行当前勾选目标与结果状态反馈
        let selected_ids: Vec<String> = runtime.selected_target_ids.iter().cloned().collect();
        let selected_count = selected_ids.len();
        let run_desc = if let Some(report) = runtime.last_report.as_ref() {
            strings.format_reset_report(report)
        } else if let Some(notice) = runtime.last_status_notice {
            match notice {
                crate::reset::ResetStatusNotice::NoPresetTargets => {
                    strings.storage_reset_no_preset_targets.to_owned()
                }
                crate::reset::ResetStatusNotice::NoTargetsSelected => {
                    strings.storage_reset_no_targets_selected.to_owned()
                }
            }
        } else if let Some(status) = runtime.last_status_message.as_deref() {
            status.to_owned()
        } else if selected_count == 0 {
            strings.storage_reset_selected_empty_desc.to_owned()
        } else {
            strings.fmt_storage_reset_selected_count_suffix(selected_count)
        };
        sec.card(
            mix_key(reset_key, 0x104),
            SettingsIconSlot::fluent(FluentIcon::Check),
            strings.storage_reset_selected_title,
            run_desc,
            |right, _| {
                right.unscoped(|ui| {
                    if selected_count > 0 {
                        ui.button_action(
                            mix_key(reset_key, 0x204),
                            ButtonDesc::label(
                                strings.fmt_storage_reset_run_selected_btn_count(selected_count),
                            )
                            .variant(ButtonVariant::Primary)
                            .size(ButtonSize::Sm),
                            SettingsEvent::ResetTargetsRequested(selected_ids),
                        );
                    }
                });
            },
        );
    });

    // 按风险等级分层渲染分项选择列表
    let grouped = runtime.registry.grouped_by_tier();
    for (tier_idx, tier) in [
        ResetRiskTier::SafeCache,
        ResetRiskTier::PreferenceState,
        ResetRiskTier::DestructiveData,
    ]
    .into_iter()
    .enumerate()
    {
        let Some(targets) = grouped.get(&tier) else {
            continue;
        };
        if targets.is_empty() {
            continue;
        }
        let tier_key = mix_key(reset_key, 0x40 + tier_idx as u64);
        page.section(tier_key, strings.reset_risk_tier_label(tier), |sec| {
            for (idx, target) in targets.iter().enumerate() {
                let item_key = mix_key(tier_key, 0x1000 + idx as u64);
                let toggle_key = mix_key(tier_key, 0x2000 + idx as u64);
                let is_selected = runtime.selected_target_ids.contains(&target.id);
                let mut desc_parts = vec![target.description.resolve(locale).to_owned()];
                if let Some(&bytes) = runtime.estimated_bytes.get(&target.id) {
                    desc_parts.push(format_reset_bytes(bytes));
                }
                if target.phase.requires_restart() {
                    desc_parts.push(strings.storage_reset_requires_restart.to_owned());
                }
                if target.requires_irreversible_ack {
                    desc_parts.push(strings.storage_reset_irreversible.to_owned());
                }
                let icon = match tier {
                    ResetRiskTier::SafeCache => FluentIcon::Folder,
                    ResetRiskTier::PreferenceState => FluentIcon::Refresh,
                    ResetRiskTier::DestructiveData => FluentIcon::Delete,
                };
                let target_id = target.id.clone();
                sec.card(
                    item_key,
                    SettingsIconSlot::fluent(icon),
                    target.title.resolve(locale),
                    desc_parts.join(" · "),
                    |right, _| {
                        right.unscoped(|ui| {
                            ui.bind_action(
                                toggle_key,
                                SettingsEvent::ResetTargetSelectionToggled {
                                    target_id,
                                    selected: !is_selected,
                                },
                            );
                            ui.switch(toggle_key, SwitchDesc::labeled("", is_selected));
                        });
                    },
                );
            }
        });
    }
}

pub(super) fn render_storage_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &crate::module::SettingsRegistry,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let strings = config.resolved_strings();
    let strings = &strings;
    let mod_key = mix_key(root_key, 0x570a_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let st = &store.builtin().storage;

    page.card_group(mix_key(mod_key, 0x10), |group| {
        // 1. 通用缓存目录
        let base_cache = st.clone();
        let cache_dir_draft = view_state.storage_cache_dir_input.trim().to_owned();
        let cache_subtitle = if st.cache_dir.trim().is_empty() {
            strings.storage_cache_dir_desc_default.to_owned()
        } else {
            st.cache_dir.clone()
        };
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::FolderOpen),
            strings.storage_cache_dir_title,
            cache_subtitle,
            hl("storage.cache"),
            |right, _| {
                let mut next = base_cache.clone();
                next.cache_dir = cache_dir_draft.clone();
                right.unscoped(|ui| {
                    ui.text_input(
                        SETTINGS_STORAGE_CACHE_DIR_INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO)
                            .with_placeholder(strings.storage_cache_dir_placeholder),
                    );
                    ui.button_action(
                        mix_key(mod_key, 0x201),
                        ButtonDesc::label(strings.action_apply)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::StorageChanged(next),
                    );
                });
            },
        );

        // 2. 最大缓存上限
        let base_limit = st.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Folder),
            strings.storage_max_cache_title,
            format!("{} MiB", st.max_cache_mb),
            hl("storage.cache"),
            |right, _| {
                let options: Vec<String> = CACHE_LIMIT_PRESETS_MB
                    .iter()
                    .map(|&v| format!("{v} MiB"))
                    .collect();
                let selected = CACHE_LIMIT_PRESETS_MB
                    .iter()
                    .position(|&v| v == base_limit.max_cache_mb)
                    .unwrap_or(2);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_limit.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x202), desc, move |idx| {
                        let mut next = base.clone();
                        next.max_cache_mb =
                            CACHE_LIMIT_PRESETS_MB.get(idx).copied().unwrap_or(1024);
                        SettingsEvent::StorageChanged(next)
                    });
                });
            },
        );

        // 3. 缺失资源自动清理
        let base_clean = st.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::Refresh),
            strings.storage_auto_clean_title,
            strings.storage_auto_clean_desc,
            hl("storage.cache"),
            |right, _| {
                let k = mix_key(mod_key, 0x203);
                let mut next = base_clean.clone();
                next.auto_clean_missing_assets = !base_clean.auto_clean_missing_assets;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::StorageChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_clean.auto_clean_missing_assets)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );
    });

    // 4. 数据根模式切换与迁移冲突决策弹窗骨架
    page.card_group(mix_key(mod_key, 0x20), |group| {
        let custom_root_draft = view_state.storage_custom_root_input.trim().to_owned();
        let current_mode = st.data_root_mode;
        group.card_highlighted(
            mix_key(mod_key, 0x104),
            SettingsIconSlot::fluent(FluentIcon::FolderAdd),
            strings.storage_data_root_mode_title,
            strings.storage_data_root_mode_desc,
            hl("storage.data_root"),
            |right, _| {
                let options: Vec<String> = DATA_ROOT_MODE_VARIANTS
                    .iter()
                    .map(|&mode| data_root_mode_label(mode, strings).to_owned())
                    .collect();
                let selected = DATA_ROOT_MODE_VARIANTS
                    .iter()
                    .position(|&m| m == current_mode)
                    .unwrap_or(0);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let path_for_select = custom_root_draft.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x204), desc, move |idx| {
                        let target_mode = DATA_ROOT_MODE_VARIANTS
                            .get(idx)
                            .copied()
                            .unwrap_or(DataRootMode::Standard);
                        let existing_entries = if target_mode == DataRootMode::Custom {
                            probe_existing_entries(&path_for_select)
                        } else {
                            0
                        };
                        SettingsEvent::StorageDataRootSwitchRequested {
                            mode: target_mode,
                            custom_path: path_for_select.clone(),
                            existing_entries: u32::try_from(existing_entries).unwrap_or(u32::MAX),
                        }
                    });
                });
            },
        );

        let custom_subtitle = if st.custom_data_root.trim().is_empty() {
            strings.storage_custom_root_desc_default.to_owned()
        } else {
            st.custom_data_root.clone()
        };
        group.card_highlighted(
            mix_key(mod_key, 0x105),
            SettingsIconSlot::fluent(FluentIcon::Folder),
            strings.storage_custom_root_title,
            custom_subtitle,
            hl("storage.data_root"),
            |right, _| {
                let path_for_btn = custom_root_draft.clone();
                let existing_entries = probe_existing_entries(&path_for_btn);
                right.unscoped(|ui| {
                    ui.text_input(
                        SETTINGS_STORAGE_CUSTOM_ROOT_INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO)
                            .with_placeholder(strings.storage_custom_root_placeholder),
                    );
                    ui.button_action(
                        mix_key(mod_key, 0x205),
                        ButtonDesc::label(strings.storage_btn_switch_migrate)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::StorageDataRootSwitchRequested {
                            mode: DataRootMode::Custom,
                            custom_path: path_for_btn,
                            existing_entries: u32::try_from(existing_entries).unwrap_or(u32::MAX),
                        },
                    );
                });
            },
        );
    });

    // 5. 统一重置与清理区块（按风险分层：SafeCache / PreferenceState / DestructiveData；严格单入口）
    if registry.reset_cleanup_host_module()
        == Some(SettingsModuleId::Builtin(BuiltinSettingsModule::Storage))
    {
        render_reset_cleanup_section(page, mod_key, view_state, strings, config.locale);
    }

    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Storage),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Storage),
        store,
    );
}

#[cfg(test)]
mod tests {
    use super::probe_existing_entries;

    #[test]
    fn probe_existing_entries_handles_empty_missing_and_non_empty_dirs() {
        assert_eq!(probe_existing_entries(""), 0);
        assert_eq!(probe_existing_entries("   "), 0);
        assert_eq!(
            probe_existing_entries("/nonexistent/unbound-ui-probe-missing-dir"),
            0
        );
        let dir =
            std::env::temp_dir().join(format!("unbound_storage_probe_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        assert_eq!(probe_existing_entries(&dir.to_string_lossy()), 0);
        std::fs::write(dir.join("entry.txt"), b"ok").expect("write temp entry");
        assert_eq!(probe_existing_entries(&dir.to_string_lossy()), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
