//! 存储与缓存内置模块（通用缓存目录、最大缓存上限、缺失资源自动清理与数据根模式切换）。
//!
//! 严格不含任何具体数据库引擎实现；数据根切换通过标准化 `StandardAlertDialog` 迁移冲突弹窗确认。

use unbound_app::mix_key;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::{DataRootMode, SettingsStore};
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonVariant, SelectDesc, SwitchDesc, TextInputDesc,
};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;

use super::super::keys::{
    SETTINGS_STORAGE_CACHE_DIR_INPUT_KEY, SETTINGS_STORAGE_CUSTOM_ROOT_INPUT_KEY,
};
use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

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

pub(super) fn render_storage_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x570a_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let st = &store.builtin().storage;

    page.card_group(mix_key(mod_key, 0x10), |group| {
        // 1. 通用缓存目录
        let base_cache = st.clone();
        let cache_dir_draft = if view_state.storage_cache_dir_input.trim().is_empty() {
            st.cache_dir.clone()
        } else {
            view_state.storage_cache_dir_input.clone()
        };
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
        let custom_root_draft = if view_state.storage_custom_root_input.trim().is_empty() {
            st.custom_data_root.clone()
        } else {
            view_state.storage_custom_root_input.clone()
        };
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
                        SettingsEvent::StorageDataRootSwitchRequested {
                            mode: target_mode,
                            custom_path: path_for_select.clone(),
                            existing_entries: 0,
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
                            existing_entries: 1,
                        },
                    );
                });
            },
        );
    });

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
