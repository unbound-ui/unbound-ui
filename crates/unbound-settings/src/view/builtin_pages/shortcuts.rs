//! 快捷键条件内置模块与独立弹窗/标签页复用入口。
//!
//! 支持作用域筛选、冲突筛选、关键词与拼音搜索、预设方案、单动作多键位录制、
//! 冲突覆盖与恢复默认二次确认、JSON 导入与 Markdown 速查表导出。

use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_app::{LayoutTransitionConfig, ListConfig, ViewBuilder, mix_key};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::{PinyinMatcher, SettingsStore};
use unbound_theme::typography;
use unbound_widgets::layout_transition::stable_layout_item_key;
use unbound_widgets::{
    AlertDesc, BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant, SelectDesc,
    Severity, SwitchDesc, TextInputDesc,
};

use crate::bridges::ShortcutEntrySnapshot;
use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;

use super::super::keys::{
    SETTINGS_SHORTCUTS_IMPORT_OPEN_KEY, SETTINGS_SHORTCUTS_SEARCH_INPUT_KEY,
    settings_shortcut_reset_command_key, settings_shortcut_unbind_key,
};
use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

/// 判断单条快捷键条目是否命中当前页内筛选条件（作用域、冲突筛选与关键词/拼音匹配）。
#[must_use]
pub fn shortcut_entry_matches_filters(
    entry: &ShortcutEntrySnapshot,
    scope_filter: Option<&str>,
    conflicts_only: bool,
    query: &str,
    store: &SettingsStore,
) -> bool {
    if let Some(scope) = scope_filter
        && !scope.is_empty()
        && !entry.scope.eq_ignore_ascii_case(scope)
    {
        return false;
    }
    if conflicts_only && entry.conflict_with.is_empty() {
        return false;
    }
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if entry.command_id.to_ascii_lowercase().contains(&lower)
        || entry.title.to_ascii_lowercase().contains(&lower)
        || entry.category.to_ascii_lowercase().contains(&lower)
        || entry.scope.to_ascii_lowercase().contains(&lower)
        || entry
            .effective_bindings
            .iter()
            .any(|b| b.to_ascii_lowercase().contains(&lower))
    {
        return true;
    }
    let matcher = PinyinMatcher::new(crate::search::pinyin_config_from_store(store));
    matcher.match_text(&entry.title, trimmed).is_some()
        || matcher.match_text(&entry.category, trimmed).is_some()
}

/// 独立弹窗或标签页可直接复用的快捷键管理核心内容渲染入口。
///
/// 宿主应用在独立快捷键弹窗、独立标签页或设置中心内置页中均可调用本函数，
/// 复用同一套筛选栏、预设切换、多键位录制、导入导出与二次确认事件流。
pub fn render_shortcuts_manager_content(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
) {
    col.settings_page(mix_key(root_key, 0x5c07_0001), |page| {
        render_shortcuts_manager_in_page(page, root_key, store, view_state, strings);
    });
}

fn render_shortcuts_manager_in_page(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
) {
    let mod_key = mix_key(root_key, 0x5c07_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let rt = &view_state.shortcuts_runtime;
    let cfg = &store.builtin().shortcuts;

    // 1. 预设方案、筛选栏与导入导出工具卡
    page.card_group(mix_key(mod_key, 0x10), |group| {
        let presets = if rt.presets.is_empty() {
            vec!["default".to_owned(), "compact".to_owned()]
        } else {
            rt.presets.clone()
        };
        let selected_preset = presets
            .iter()
            .position(|p| p == &cfg.active_preset)
            .unwrap_or(0);
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Keyboard),
            strings.shortcuts_active_preset_title,
            strings.format_shortcuts_active_preset_desc(&cfg.active_preset),
            hl("shortcuts.presets"),
            |right, _| {
                let mut desc = SelectDesc::new(Rect::ZERO, presets.clone());
                desc.initial_selection = Some(selected_preset);
                let choices = presets.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x201), desc, move |idx| {
                        let chosen = choices
                            .get(idx)
                            .cloned()
                            .unwrap_or_else(|| "default".to_owned());
                        SettingsEvent::ShortcutsPresetSelected(chosen)
                    });
                });
            },
        );

        let mut scope_options = vec![strings.shortcuts_all_scopes.to_owned()];
        let available_scopes = rt.available_scopes();
        scope_options.extend(available_scopes.iter().cloned());
        let selected_scope = rt
            .scope_filter
            .as_deref()
            .and_then(|s| available_scopes.iter().position(|x| x == s).map(|i| i + 1))
            .unwrap_or(0);
        group.card_highlighted(
            mix_key(mod_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Search),
            strings.shortcuts_filter_title,
            strings.format_shortcuts_filter_desc(rt.entries.len(), rt.conflict_count()),
            hl("shortcuts.presets"),
            |right, _| {
                let mut desc = SelectDesc::new(Rect::ZERO, scope_options.clone());
                desc.initial_selection = Some(selected_scope);
                let scopes_clone = available_scopes.clone();
                right.unscoped(|ui| {
                    ui.text_input(
                        SETTINGS_SHORTCUTS_SEARCH_INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO)
                            .with_placeholder(strings.shortcuts_search_placeholder),
                    );
                    ui.select_action(mix_key(mod_key, 0x202), desc, move |idx| {
                        let next_scope = if idx == 0 {
                            None
                        } else {
                            scopes_clone.get(idx - 1).cloned()
                        };
                        SettingsEvent::ShortcutsScopeFilterChanged(next_scope)
                    });
                });
            },
        );

        group.card_highlighted(
            mix_key(mod_key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::Warning),
            strings.shortcuts_conflicts_only_title,
            strings.shortcuts_conflicts_only_desc,
            hl("shortcuts.presets"),
            |right, _| {
                let k = mix_key(mod_key, 0x203);
                right.unscoped(|ui| {
                    ui.bind_action(
                        k,
                        SettingsEvent::ShortcutsConflictsOnlyToggled(!rt.conflicts_only),
                    );
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", rt.conflicts_only)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        group.card_highlighted(
            mix_key(mod_key, 0x104),
            SettingsIconSlot::fluent(FluentIcon::FileCode),
            strings.shortcuts_import_export_title,
            rt.last_status_message
                .as_deref()
                .unwrap_or(strings.shortcuts_import_export_desc_default),
            hl("shortcuts.import_export"),
            |right, _| {
                right.unscoped(|ui| {
                    ui.button_action(
                        SETTINGS_SHORTCUTS_IMPORT_OPEN_KEY,
                        ButtonDesc::label(strings.shortcuts_btn_import_json)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::ShortcutsImportModalOpened,
                    );
                    ui.button_action(
                        mix_key(mod_key, 0x205),
                        ButtonDesc::label(strings.shortcuts_btn_export_markdown)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::ShortcutsExportMarkdownRequested,
                    );
                    ui.button_action(
                        mix_key(mod_key, 0x206),
                        ButtonDesc::label(strings.shortcuts_btn_reset_defaults)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm),
                        SettingsEvent::ShortcutsResetDefaultRequested,
                    );
                });
            },
        );

        if let Some(import_err) = view_state
            .shortcuts_import_error
            .as_deref()
            .filter(|s| !s.is_empty())
        {
            group.card_highlighted(
                mix_key(mod_key, 0x105),
                SettingsIconSlot::fluent(FluentIcon::Warning),
                strings.shortcuts_btn_import_json,
                import_err,
                false,
                |right, _| {
                    right.unscoped(|ui| {
                        ui.add(
                            mix_key(mod_key, 0x207),
                            AlertDesc::new(Rect::ZERO, Severity::Error, import_err)
                                .copyable(false),
                        );
                    });
                },
            );
        }
    });

    // 2. 命令多键位列表与录制入口
    let filtered: Vec<&ShortcutEntrySnapshot> = rt
        .entries
        .iter()
        .filter(|entry| {
            shortcut_entry_matches_filters(
                entry,
                rt.scope_filter.as_deref(),
                rt.conflicts_only,
                &rt.search_query,
                store,
            )
        })
        .collect();

    page.section_with_header(
        mix_key(mod_key, 0x30),
        strings.shortcuts_section_bindings,
        |hdr| {
            hdr.badge(
                mix_key(mod_key, 0x32),
                BadgeDesc::new(Rect::ZERO, filtered.len().to_string()),
            );
        },
        |group| {
            if filtered.is_empty() {
                group.card_surface(mix_key(mod_key, 0x40), |card| {
                    card.row_with_icon_highlighted(
                        mix_key(mod_key, 0x41),
                        FluentIcon::Keyboard,
                        strings.shortcuts_empty_title,
                        strings.shortcuts_empty_desc,
                        hl("shortcuts.bindings"),
                        |_, _| {},
                    );
                });
            } else {
                group.custom_row(mix_key(mod_key, 0x4F0), |ui| {
                    ui.list_with_config(
                        mix_key(mod_key, 0x4F1),
                        &filtered,
                        ListConfig::vertical(typography::geometry::SETTINGS_CARD_STACK_GAP),
                        LayoutTransitionConfig::default(),
                        |entry| stable_layout_item_key("settings.shortcut", &entry.command_id),
                        |item_ui, entry| {
                            let biz_key =
                                stable_layout_item_key("settings.shortcut", &entry.command_id);
                            let row_key = mix_key(mod_key, biz_key);
                            let is_recording = rt.recording_command_id.as_deref()
                                == Some(entry.command_id.as_str());
                            let bindings_text = if entry.effective_bindings.is_empty() {
                                strings.shortcuts_unbound.to_owned()
                            } else {
                                entry.effective_bindings.join("  |  ")
                            };
                            let subtitle = if entry.conflict_with.is_empty() {
                                format!("{} · {} · {}", entry.category, entry.scope, bindings_text)
                            } else {
                                let conflict_suffix = strings.format_shortcuts_conflict_suffix(
                                    &entry.conflict_with.join(", "),
                                );
                                format!(
                                    "{} · {} · {} {}",
                                    entry.category, entry.scope, bindings_text, conflict_suffix
                                )
                            };
                            let cmd_id = entry.command_id.clone();
                            item_ui.settings_card_group(mix_key(row_key, 0x10), |card_group| {
                                card_group.card_highlighted(
                                    row_key,
                                    SettingsIconSlot::fluent(FluentIcon::Keyboard),
                                    entry.title.clone(),
                                    subtitle,
                                    hl("shortcuts.bindings") || is_recording,
                                    |right, _| {
                                        right.unscoped(|btn_ui| {
                                            if is_recording {
                                                btn_ui.badge(
                                                    mix_key(row_key, 0x3),
                                                    BadgeDesc::tag(
                                                        strings.declarative_record_shortcut,
                                                    )
                                                    .variant(BadgeVariant::Primary),
                                                );
                                                btn_ui.button_action(
                                                    mix_key(row_key, 0x1),
                                                    ButtonDesc::label(
                                                        strings.shortcuts_btn_cancel_recording,
                                                    )
                                                    .variant(ButtonVariant::Subtle)
                                                    .size(ButtonSize::Sm),
                                                    SettingsEvent::ShortcutsRecordCancelled,
                                                );
                                            } else {
                                                for (binding_idx, chord) in
                                                    entry.effective_bindings.iter().enumerate()
                                                {
                                                    btn_ui.button_action(
                                                        settings_shortcut_unbind_key(
                                                            &entry.command_id,
                                                            binding_idx,
                                                        ),
                                                        ButtonDesc::label(format!("{chord} ×"))
                                                            .with_accessible_name(format!(
                                                                "{} {chord}",
                                                                strings.network_mirror_remove
                                                            ))
                                                            .variant(ButtonVariant::Subtle)
                                                            .size(ButtonSize::Sm),
                                                        SettingsEvent::ShortcutsBindingRemoved {
                                                            command_id: cmd_id.clone(),
                                                            chord: chord.clone(),
                                                        },
                                                    );
                                                }
                                                if entry.overridden
                                                    || entry.effective_bindings
                                                        != entry.default_bindings
                                                {
                                                    btn_ui.button_action(
                                                        settings_shortcut_reset_command_key(
                                                            &entry.command_id,
                                                        ),
                                                        ButtonDesc::label(
                                                            strings.drag_guard_reset_default_action,
                                                        )
                                                        .variant(ButtonVariant::Subtle)
                                                        .size(ButtonSize::Sm),
                                                        SettingsEvent::ShortcutsCommandResetDefault(
                                                            cmd_id.clone(),
                                                        ),
                                                    );
                                                }
                                                btn_ui.button_action(
                                                    mix_key(row_key, 0x2),
                                                    ButtonDesc::label(
                                                        strings.shortcuts_btn_record_binding,
                                                    )
                                                    .variant(ButtonVariant::Subtle)
                                                    .size(ButtonSize::Sm),
                                                    SettingsEvent::ShortcutsRecordStarted(
                                                        cmd_id.clone(),
                                                    ),
                                                );
                                            }
                                        });
                                    },
                                );
                            });
                        },
                    );
                });
            }
        },
    );
}

pub(super) fn render_shortcuts_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    render_shortcuts_manager_in_page(page, root_key, store, view_state, strings);

    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Shortcuts),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Shortcuts),
        store,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_unbind_and_reset_keys_are_distinct() {
        let k0 = settings_shortcut_unbind_key("workspace.new_tab", 0);
        let k1 = settings_shortcut_unbind_key("workspace.new_tab", 1);
        let kr = settings_shortcut_reset_command_key("workspace.new_tab");
        assert_ne!(k0, k1);
        assert_ne!(k0, kr);
        assert_ne!(k1, kr);
    }

    #[test]
    fn filter_matches_conflict_and_scope() {
        let store = SettingsStore::default();
        let entry = ShortcutEntrySnapshot {
            command_id: "workspace.new_tab".to_owned(),
            title: "New Tab".to_owned(),
            category: "Workspace".to_owned(),
            scope: "Global".to_owned(),
            default_bindings: vec!["Ctrl+T".to_owned()],
            effective_bindings: vec!["Ctrl+T".to_owned()],
            overridden: false,
            conflict_with: vec!["other.cmd".to_owned()],
        };
        assert!(shortcut_entry_matches_filters(
            &entry,
            Some("Global"),
            true,
            "ctrl+t",
            &store
        ));
        assert!(!shortcut_entry_matches_filters(
            &entry,
            Some("Editor"),
            true,
            "",
            &store
        ));
    }
}
