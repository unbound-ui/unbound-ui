//! 工作区与标签页内置模块（会话恢复、多标签关闭确认、标签尺寸、垂直标签页、预览与欢迎页）。

use unbound_app::settings::SettingsIconSlot;
use unbound_app::{ViewBuilder, mix_key};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::{PagePersistencePolicy, SettingsStore};
use unbound_widgets::{SelectDesc, SwitchDesc};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;

use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

const RECENT_TAB_LIMIT_PRESETS: [u32; 5] = [10, 20, 30, 50, 100];
const TAB_MIN_WIDTH_PRESETS: [u32; 4] = [72, 96, 120, 160];
const TAB_MAX_WIDTH_PRESETS: [u32; 4] = [180, 220, 240, 320];
const VERTICAL_TAB_WIDTH_PRESETS: [u32; 4] = [180, 220, 240, 300];
const PERSISTENCE_POLICIES: [(PagePersistencePolicy, &str); 3] = [
    (PagePersistencePolicy::RestoreAll, "Restore all tabs"),
    (PagePersistencePolicy::PinnedOnly, "Pinned tabs only"),
    (PagePersistencePolicy::CleanStart, "Clean start"),
];

pub(super) fn render_workspace_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x705c_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let ws = &store.builtin().workspace;

    col.settings_card_group(mix_key(mod_key, 0x10), |group| {
        // 1. 启动时恢复上次会话
        let ws_restore = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Window),
            "Restore previous session",
            "Reopen tabs and windows from your previous session on startup",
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
            "Confirm before closing multiple tabs",
            "Ask for confirmation when closing a window with multiple open tabs",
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
            "Recently closed tab limit",
            format!("Keep up to {} recently closed tabs", ws.max_recent_tabs),
            hl("workspace.tab_sizing"),
            |right, _| {
                let options: Vec<String> = RECENT_TAB_LIMIT_PRESETS
                    .iter()
                    .map(|v| format!("{v} tabs"))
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
            "Tab minimum width",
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
            "Tab maximum width",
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

    col.settings_card_group(mix_key(mod_key, 0x20), |group| {
        // 5. 垂直标签页开关、固定与宽度
        let ws_vtab = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x106),
            SettingsIconSlot::fluent(FluentIcon::LayoutColumn),
            "Vertical tabs",
            "Place open tabs in a collapsible side rail",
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
            "Pin vertical tab rail",
            "Keep the vertical tab rail expanded instead of auto-collapsing",
            hl("workspace.vertical_tabs"),
            |right, _| {
                let k = mix_key(mod_key, 0x207);
                let mut next = ws_vpin.clone();
                next.vertical_tabs_pinned = !ws_vpin.vertical_tabs_pinned;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::WorkspaceChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", ws_vpin.vertical_tabs_pinned)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let ws_vw = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x108),
            SettingsIconSlot::fluent(FluentIcon::LayoutColumn),
            "Vertical tab rail width",
            format!("{} px", ws.vertical_tabs_width),
            hl("workspace.vertical_tabs"),
            |right, _| {
                let options: Vec<String> = VERTICAL_TAB_WIDTH_PRESETS
                    .iter()
                    .map(|v| format!("{v} px"))
                    .collect();
                let selected = VERTICAL_TAB_WIDTH_PRESETS
                    .iter()
                    .position(|&v| v == ws_vw.vertical_tabs_width)
                    .unwrap_or(2);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = ws_vw.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x208), desc, move |idx| {
                        let mut next = base.clone();
                        next.vertical_tabs_width =
                            VERTICAL_TAB_WIDTH_PRESETS.get(idx).copied().unwrap_or(240);
                        SettingsEvent::WorkspaceChanged(next)
                    });
                });
            },
        );

        // 6. 悬停/实时预览
        let ws_hover = ws.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x109),
            SettingsIconSlot::fluent(FluentIcon::Window),
            "Tab hover preview",
            "Show a summary card when hovering over inactive tabs",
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
            "Live content preview",
            "Render live content thumbnails inside tab hover cards",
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
            "Show welcome page on startup",
            "Open the onboarding welcome overview when launching a fresh workspace",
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
            "Page persistence policy",
            "Control how open pages are restored between launches",
            hl("workspace.welcome_and_persistence"),
            |right, _| {
                let options: Vec<String> = PERSISTENCE_POLICIES
                    .iter()
                    .map(|(_, label)| (*label).to_owned())
                    .collect();
                let selected = PERSISTENCE_POLICIES
                    .iter()
                    .position(|(p, _)| *p == ws_persist.page_persistence_policy)
                    .unwrap_or(0);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = ws_persist.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x20C), desc, move |idx| {
                        let mut next = base.clone();
                        next.page_persistence_policy = PERSISTENCE_POLICIES
                            .get(idx)
                            .map_or(PagePersistencePolicy::RestoreAll, |(p, _)| *p);
                        SettingsEvent::WorkspaceChanged(next)
                    });
                });
            },
        );
    });

    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Workspace),
        store,
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Workspace),
        store,
    );
}
