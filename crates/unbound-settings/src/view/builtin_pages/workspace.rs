//! 工作区与标签页内置模块（会话恢复、多标签关闭确认、标签尺寸、垂直标签页、预览与欢迎页）。

use unbound_app::mix_key;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::{PagePersistencePolicy, SettingsStore};
use unbound_widgets::{SelectDesc, SwitchDesc, TooltipDesc};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;

use super::super::overlays::DisabledAwareWidget;
use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

const RECENT_TAB_LIMIT_PRESETS: [u32; 5] = [10, 20, 30, 50, 100];
const TAB_MIN_WIDTH_PRESETS: [u32; 4] = [72, 96, 120, 160];
const TAB_MAX_WIDTH_PRESETS: [u32; 4] = [180, 220, 240, 320];
const VERTICAL_TAB_WIDTH_PRESETS: [u32; 4] = [180, 220, 240, 300];
const PERSISTENCE_POLICY_VARIANTS: [PagePersistencePolicy; 3] = [
    PagePersistencePolicy::RestoreAll,
    PagePersistencePolicy::PinnedOnly,
    PagePersistencePolicy::CleanStart,
];

fn persistence_policy_label(
    policy: PagePersistencePolicy,
    strings: &SettingsStrings,
) -> &'static str {
    match policy {
        PagePersistencePolicy::RestoreAll => strings.workspace_persistence_restore_all,
        PagePersistencePolicy::PinnedOnly => strings.workspace_persistence_pinned_only,
        PagePersistencePolicy::CleanStart => strings.workspace_persistence_clean_start,
    }
}

pub(super) fn render_workspace_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x705c_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let ws = &store.builtin().workspace;

    page.card_group(mix_key(mod_key, 0x10), |group| {
        // 1. 启动时恢复上次会话
        let ws_restore = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Window),
            strings.workspace_restore_session_title,
            strings.workspace_restore_session_desc,
            hl("workspace.restore_session"),
            |right, _| {
                let k = mix_key(mod_key, 0x201);
                let mut next = ws_restore.clone();
                next.restore_session = !ws_restore.restore_session;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::WorkspaceChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", ws_restore.restore_session)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        // 2. 多标签关闭确认
        let ws_confirm = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Warning),
            strings.workspace_confirm_multi_close_title,
            strings.workspace_confirm_multi_close_desc,
            hl("workspace.confirm_multi_tab_close"),
            |right, _| {
                let k = mix_key(mod_key, 0x202);
                let mut next = ws_confirm.clone();
                next.confirm_multi_tab_close = !ws_confirm.confirm_multi_tab_close;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::WorkspaceChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", ws_confirm.confirm_multi_tab_close)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        // 3. 最近标签上限
        let ws_recent = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::LayoutRow),
            strings.workspace_recent_tabs_title,
            strings.format_workspace_recent_tabs_desc(ws.max_recent_tabs),
            hl("workspace.tab_sizing"),
            |right, _| {
                let options: Vec<String> = RECENT_TAB_LIMIT_PRESETS
                    .iter()
                    .map(|&v| strings.format_workspace_recent_tabs_option(v))
                    .collect();
                let selected = RECENT_TAB_LIMIT_PRESETS
                    .iter()
                    .position(|&v| v == ws_recent.max_recent_tabs)
                    .unwrap_or(2);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = ws_recent.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x203), desc, move |idx| {
                        let mut next = base.clone();
                        next.max_recent_tabs =
                            RECENT_TAB_LIMIT_PRESETS.get(idx).copied().unwrap_or(30);
                        SettingsEvent::WorkspaceChanged(next)
                    });
                });
            },
        );

        // 4. 水平标签最小/最大宽度
        let ws_min_w = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x104),
            SettingsIconSlot::fluent(FluentIcon::LayoutColumn),
            strings.workspace_tab_min_width_title,
            format!("{} px", ws.tab_min_width),
            hl("workspace.tab_sizing"),
            |right, _| {
                let options: Vec<String> = TAB_MIN_WIDTH_PRESETS
                    .iter()
                    .map(|v| format!("{v} px"))
                    .collect();
                let selected = TAB_MIN_WIDTH_PRESETS
                    .iter()
                    .position(|&v| v == ws_min_w.tab_min_width)
                    .unwrap_or(1);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = ws_min_w.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x204), desc, move |idx| {
                        let mut next = base.clone();
                        next.tab_min_width = TAB_MIN_WIDTH_PRESETS.get(idx).copied().unwrap_or(96);
                        SettingsEvent::WorkspaceChanged(next)
                    });
                });
            },
        );

        let ws_max_w = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x105),
            SettingsIconSlot::fluent(FluentIcon::LayoutColumn),
            strings.workspace_tab_max_width_title,
            format!("{} px", ws.tab_max_width),
            hl("workspace.tab_sizing"),
            |right, _| {
                let options: Vec<String> = TAB_MAX_WIDTH_PRESETS
                    .iter()
                    .map(|v| format!("{v} px"))
                    .collect();
                let selected = TAB_MAX_WIDTH_PRESETS
                    .iter()
                    .position(|&v| v == ws_max_w.tab_max_width)
                    .unwrap_or(2);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = ws_max_w.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x205), desc, move |idx| {
                        let mut next = base.clone();
                        next.tab_max_width = TAB_MAX_WIDTH_PRESETS.get(idx).copied().unwrap_or(240);
                        SettingsEvent::WorkspaceChanged(next)
                    });
                });
            },
        );
    });

    page.card_group(mix_key(mod_key, 0x20), |group| {
        // 5. 垂直标签页开关、固定与宽度
        let ws_vtab = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x106),
            SettingsIconSlot::fluent(FluentIcon::LayoutColumn),
            strings.workspace_vertical_tabs_title,
            strings.workspace_vertical_tabs_desc,
            hl("workspace.vertical_tabs"),
            |right, _| {
                let k = mix_key(mod_key, 0x206);
                let mut next = ws_vtab.clone();
                next.vertical_tabs = !ws_vtab.vertical_tabs;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::WorkspaceChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", ws_vtab.vertical_tabs)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let ws_vpin = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x107),
            SettingsIconSlot::fluent(FluentIcon::Grid),
            strings.workspace_vertical_tabs_pin_title,
            strings.workspace_vertical_tabs_pin_desc,
            hl("workspace.vertical_tabs"),
            |right, _| {
                let k = mix_key(mod_key, 0x207);
                let mut next = ws_vpin.clone();
                next.vertical_tabs_pinned = !ws_vpin.vertical_tabs_pinned;
                let switch_desc = SwitchDesc::labeled("", ws_vpin.vertical_tabs_pinned)
                    .with_state_labels(strings.toggle_on, strings.toggle_off);
                right.unscoped(|ui| {
                    if ws_vpin.vertical_tabs {
                        ui.bind_action(k, SettingsEvent::WorkspaceChanged(next));
                        ui.switch(k, switch_desc);
                    } else {
                        ui.add(
                            k,
                            DisabledAwareWidget {
                                inner: switch_desc,
                                disabled: true,
                            },
                        );
                        ui.tooltip_for(
                            k,
                            TooltipDesc::labeled(
                                Rect::ZERO,
                                Rect::ZERO,
                                strings.workspace_vertical_tabs_desc,
                            ),
                        );
                    }
                });
            },
        );

        let ws_vw = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x108),
            SettingsIconSlot::fluent(FluentIcon::LayoutColumn),
            strings.workspace_vertical_tabs_width_title,
            format!("{} px", ws.vertical_tabs_width),
            hl("workspace.vertical_tabs"),
            |right, _| {
                let mut options: Vec<String> = VERTICAL_TAB_WIDTH_PRESETS
                    .iter()
                    .map(|v| format!("{v} px"))
                    .collect();
                let current_vw = ws_vw.vertical_tabs_width;
                let selected = if let Some(pos) = VERTICAL_TAB_WIDTH_PRESETS
                    .iter()
                    .position(|&v| v == current_vw)
                {
                    pos
                } else {
                    options.push(format!(
                        "{} ({} px)",
                        strings.outline_preset_custom, current_vw
                    ));
                    options.len() - 1
                };
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = ws_vw.clone();
                let k = mix_key(mod_key, 0x208);
                right.unscoped(|ui| {
                    if ws_vw.vertical_tabs {
                        ui.select_action(k, desc, move |idx| {
                            let mut next = base.clone();
                            next.vertical_tabs_width = VERTICAL_TAB_WIDTH_PRESETS
                                .get(idx)
                                .copied()
                                .unwrap_or(current_vw);
                            SettingsEvent::WorkspaceChanged(next)
                        });
                    } else {
                        for idx in 0..desc.options.len() {
                            desc = desc.with_disabled_option_reason(
                                idx,
                                strings.workspace_vertical_tabs_desc,
                            );
                        }
                        ui.add(
                            k,
                            DisabledAwareWidget {
                                inner: desc,
                                disabled: true,
                            },
                        );
                        ui.tooltip_for(
                            k,
                            TooltipDesc::labeled(
                                Rect::ZERO,
                                Rect::ZERO,
                                strings.workspace_vertical_tabs_desc,
                            ),
                        );
                    }
                });
            },
        );

        // 6. 悬停/实时预览
        let ws_hover = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x109),
            SettingsIconSlot::fluent(FluentIcon::Window),
            strings.workspace_tab_hover_preview_title,
            strings.workspace_tab_hover_preview_desc,
            hl("workspace.tab_previews"),
            |right, _| {
                let k = mix_key(mod_key, 0x209);
                let mut next = ws_hover.clone();
                next.tab_hover_preview = !ws_hover.tab_hover_preview;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::WorkspaceChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", ws_hover.tab_hover_preview)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let ws_live = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x10A),
            SettingsIconSlot::fluent(FluentIcon::Desktop),
            strings.workspace_tab_live_preview_title,
            strings.workspace_tab_live_preview_desc,
            hl("workspace.tab_previews"),
            |right, _| {
                let k = mix_key(mod_key, 0x20A);
                let mut next = ws_live.clone();
                next.tab_live_preview = !ws_live.tab_live_preview;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::WorkspaceChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", ws_live.tab_live_preview)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        // 7. 首启欢迎页与 PagePersistencePolicy
        let ws_welcome = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x10B),
            SettingsIconSlot::fluent(FluentIcon::AllApps),
            strings.workspace_show_welcome_title,
            strings.workspace_show_welcome_desc,
            hl("workspace.welcome_and_persistence"),
            |right, _| {
                let k = mix_key(mod_key, 0x20B);
                let mut next = ws_welcome.clone();
                next.show_welcome_on_startup = !ws_welcome.show_welcome_on_startup;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::WorkspaceChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", ws_welcome.show_welcome_on_startup)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let ws_persist = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x10C),
            SettingsIconSlot::fluent(FluentIcon::Settings),
            strings.workspace_persistence_title,
            strings.workspace_persistence_desc,
            hl("workspace.welcome_and_persistence"),
            |right, _| {
                let options: Vec<String> = PERSISTENCE_POLICY_VARIANTS
                    .iter()
                    .map(|&p| persistence_policy_label(p, strings).to_owned())
                    .collect();
                let selected = PERSISTENCE_POLICY_VARIANTS
                    .iter()
                    .position(|&p| p == ws_persist.page_persistence_policy)
                    .unwrap_or(0);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = ws_persist.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x20C), desc, move |idx| {
                        let mut next = base.clone();
                        next.page_persistence_policy = PERSISTENCE_POLICY_VARIANTS
                            .get(idx)
                            .copied()
                            .unwrap_or(PagePersistencePolicy::RestoreAll);
                        SettingsEvent::WorkspaceChanged(next)
                    });
                });
            },
        );
    });

    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Workspace),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Workspace),
        store,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_tab_width_presets_contain_default() {
        assert!(VERTICAL_TAB_WIDTH_PRESETS.contains(&240));
    }
}
