//! 输入与搜索内置模块（滚轮倍率、拖拽防抖、单击冷却、右键菜单模式与拼音/双拼/首字母检索）。

use unbound_app::settings::SettingsIconSlot;
use unbound_app::{ViewBuilder, mix_key};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::{ContextMenuMode, SettingsStore, ShuangpinScheme};
use unbound_widgets::{SelectDesc, SwitchDesc};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;

use super::super::keys::nearest_preset_index;
use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

const WHEEL_MULTIPLIER_PRESETS: [f32; 6] = [0.5, 0.75, 1.0, 1.5, 2.0, 3.0];
const DRAG_THRESHOLD_PRESETS: [u32; 5] = [2, 4, 6, 8, 12];
const CLICK_COOLDOWN_PRESETS: [u32; 5] = [0, 80, 150, 250, 400];
const CONTEXT_MENU_MODES: [(ContextMenuMode, &str); 2] = [
    (ContextMenuMode::Compact, "Compact"),
    (ContextMenuMode::Full, "Full"),
];
const SHUANGPIN_LABELS: [(ShuangpinScheme, &str); 6] = [
    (ShuangpinScheme::Microsoft, "Microsoft"),
    (ShuangpinScheme::Xiaohe, "Xiaohe"),
    (ShuangpinScheme::Ziranma, "Ziranma"),
    (ShuangpinScheme::Sogou, "Sogou"),
    (ShuangpinScheme::SmartAbc, "Smart ABC"),
    (ShuangpinScheme::Ziguang, "Ziguang"),
];

pub(super) fn render_input_and_search_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x195e_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let cfg = &store.builtin().input_and_search;

    col.settings_card_group(mix_key(mod_key, 0x10), |group| {
        // 1. 滚轮倍率
        let base_wheel = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Settings),
            "Wheel scroll multiplier",
            format!("{:.2}x", cfg.wheel_scroll_multiplier),
            hl("input_and_search.pointer"),
            |right, _| {
                let options: Vec<String> = WHEEL_MULTIPLIER_PRESETS
                    .iter()
                    .map(|&v| format!("{v:.2}x"))
                    .collect();
                let selected = nearest_preset_index(
                    &WHEEL_MULTIPLIER_PRESETS,
                    base_wheel.wheel_scroll_multiplier,
                );
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_wheel.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x201), desc, move |idx| {
                        let mut next = base.clone();
                        next.wheel_scroll_multiplier =
                            WHEEL_MULTIPLIER_PRESETS.get(idx).copied().unwrap_or(1.0);
                        SettingsEvent::InputAndSearchChanged(next)
                    });
                });
            },
        );

        // 2. 鼠标拖拽防抖阈值
        let base_drag = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Grid),
            "Mouse drag debounce threshold",
            format!("{} px", cfg.mouse_drag_threshold_px),
            hl("input_and_search.pointer"),
            |right, _| {
                let options: Vec<String> = DRAG_THRESHOLD_PRESETS
                    .iter()
                    .map(|&v| format!("{v} px"))
                    .collect();
                let selected = DRAG_THRESHOLD_PRESETS
                    .iter()
                    .position(|&v| v == base_drag.mouse_drag_threshold_px)
                    .unwrap_or(1);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_drag.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x202), desc, move |idx| {
                        let mut next = base.clone();
                        next.mouse_drag_threshold_px =
                            DRAG_THRESHOLD_PRESETS.get(idx).copied().unwrap_or(4);
                        SettingsEvent::InputAndSearchChanged(next)
                    });
                });
            },
        );

        // 3. 单击误触冷却
        let base_click = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::Pulse),
            "Single-click accidental cooldown",
            if cfg.single_click_cooldown_ms == 0 {
                "Disabled (0 ms)".to_owned()
            } else {
                format!("{} ms", cfg.single_click_cooldown_ms)
            },
            hl("input_and_search.pointer"),
            |right, _| {
                let options: Vec<String> = CLICK_COOLDOWN_PRESETS
                    .iter()
                    .map(|&v| {
                        if v == 0 {
                            "Off".to_owned()
                        } else {
                            format!("{v} ms")
                        }
                    })
                    .collect();
                let selected = CLICK_COOLDOWN_PRESETS
                    .iter()
                    .position(|&v| v == base_click.single_click_cooldown_ms)
                    .unwrap_or(0);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_click.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x203), desc, move |idx| {
                        let mut next = base.clone();
                        next.single_click_cooldown_ms =
                            CLICK_COOLDOWN_PRESETS.get(idx).copied().unwrap_or(0);
                        SettingsEvent::InputAndSearchChanged(next)
                    });
                });
            },
        );

        // 4. 默认右键菜单模式
        let base_menu = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x104),
            SettingsIconSlot::fluent(FluentIcon::LayoutRow),
            "Default context menu mode",
            "Choose compact modern menus or full classic context menus",
            hl("input_and_search.menus_and_dropdown"),
            |right, _| {
                let options: Vec<String> = CONTEXT_MENU_MODES
                    .iter()
                    .map(|(_, label)| (*label).to_owned())
                    .collect();
                let selected = CONTEXT_MENU_MODES
                    .iter()
                    .position(|(m, _)| *m == base_menu.default_context_menu_mode)
                    .unwrap_or(0);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_menu.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x204), desc, move |idx| {
                        let mut next = base.clone();
                        next.default_context_menu_mode = CONTEXT_MENU_MODES
                            .get(idx)
                            .map_or(ContextMenuMode::Compact, |(m, _)| *m);
                        SettingsEvent::InputAndSearchChanged(next)
                    });
                });
            },
        );

        // 5. 输入下拉快捷键提示页脚
        let base_footer = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x105),
            SettingsIconSlot::fluent(FluentIcon::Keyboard),
            "Dropdown shortcut hint footer",
            "Display keyboard navigation hints at the bottom of input dropdowns",
            hl("input_and_search.menus_and_dropdown"),
            |right, _| {
                let k = mix_key(mod_key, 0x205);
                let mut next = base_footer.clone();
                next.show_dropdown_shortcut_footer = !base_footer.show_dropdown_shortcut_footer;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::InputAndSearchChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_footer.show_dropdown_shortcut_footer)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );
    });

    // 6. 拼音 / 6 套双拼 / 首字母检索配置（直接赋能 SettingsSearchIndex）
    col.settings_card_group(mix_key(mod_key, 0x20), |group| {
        let base_qp = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x106),
            SettingsIconSlot::fluent(FluentIcon::Search),
            "Quanpin search matching",
            "Match Chinese setting titles and keywords using full Pinyin",
            hl("input_and_search.pinyin_search"),
            |right, _| {
                let k = mix_key(mod_key, 0x206);
                let mut next = base_qp.clone();
                next.search_quanpin_enabled = !base_qp.search_quanpin_enabled;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::InputAndSearchChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_qp.search_quanpin_enabled)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let base_sp = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x107),
            SettingsIconSlot::fluent(FluentIcon::Keyboard),
            "Shuangpin search matching",
            "Match Chinese setting items using double-pinyin keystrokes",
            hl("input_and_search.pinyin_search"),
            |right, _| {
                let k = mix_key(mod_key, 0x207);
                let mut next = base_sp.clone();
                next.search_shuangpin_enabled = !base_sp.search_shuangpin_enabled;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::InputAndSearchChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_sp.search_shuangpin_enabled)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        let base_scheme = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x108),
            SettingsIconSlot::fluent(FluentIcon::Settings),
            "Shuangpin keyboard scheme",
            "Select one of the 6 supported Shuangpin layouts for settings search",
            hl("input_and_search.pinyin_search"),
            |right, _| {
                let options: Vec<String> = SHUANGPIN_LABELS
                    .iter()
                    .map(|(_, label)| (*label).to_owned())
                    .collect();
                let selected = SHUANGPIN_LABELS
                    .iter()
                    .position(|(s, _)| *s == base_scheme.search_shuangpin_scheme)
                    .unwrap_or(0);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_scheme.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x208), desc, move |idx| {
                        let mut next = base.clone();
                        next.search_shuangpin_scheme = SHUANGPIN_LABELS
                            .get(idx)
                            .map_or(ShuangpinScheme::Microsoft, |(s, _)| *s);
                        SettingsEvent::InputAndSearchChanged(next)
                    });
                });
            },
        );

        let base_init = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x109),
            SettingsIconSlot::fluent(FluentIcon::Search),
            "Pinyin initials matching",
            "Match Chinese setting names by their Pinyin first letters",
            hl("input_and_search.pinyin_search"),
            |right, _| {
                let k = mix_key(mod_key, 0x209);
                let mut next = base_init.clone();
                next.search_initials_enabled = !base_init.search_initials_enabled;
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::InputAndSearchChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_init.search_initials_enabled)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );
    });

    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::InputAndSearch),
        store,
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::InputAndSearch),
        store,
    );
}
