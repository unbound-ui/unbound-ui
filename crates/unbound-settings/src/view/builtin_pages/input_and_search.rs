//! 输入与搜索内置模块（滚轮倍率、拖拽防抖、单击冷却、右键菜单模式与拼音/双拼/首字母检索）。

use unbound_app::mix_key;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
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
const CONTEXT_MENU_MODE_VARIANTS: [ContextMenuMode; 2] =
    [ContextMenuMode::Compact, ContextMenuMode::Full];
const SHUANGPIN_SCHEME_VARIANTS: [ShuangpinScheme; 6] = [
    ShuangpinScheme::Microsoft,
    ShuangpinScheme::Xiaohe,
    ShuangpinScheme::Ziranma,
    ShuangpinScheme::Sogou,
    ShuangpinScheme::SmartAbc,
    ShuangpinScheme::Ziguang,
];

fn context_menu_mode_label(mode: ContextMenuMode, strings: &SettingsStrings) -> &'static str {
    match mode {
        ContextMenuMode::Compact => strings.input_context_menu_compact,
        ContextMenuMode::Full => strings.input_context_menu_full,
    }
}

fn shuangpin_scheme_label(scheme: ShuangpinScheme, strings: &SettingsStrings) -> &'static str {
    match scheme {
        ShuangpinScheme::Microsoft => strings.input_shuangpin_microsoft,
        ShuangpinScheme::Xiaohe => strings.input_shuangpin_xiaohe,
        ShuangpinScheme::Ziranma => strings.input_shuangpin_ziranma,
        ShuangpinScheme::Sogou => strings.input_shuangpin_sogou,
        ShuangpinScheme::SmartAbc => strings.input_shuangpin_smart_abc,
        ShuangpinScheme::Ziguang => strings.input_shuangpin_ziguang,
    }
}

pub(super) fn render_input_and_search_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x195e_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let cfg = &store.builtin().input_and_search;

    page.card_group(mix_key(mod_key, 0x10), |group| {
        // 1. 滚轮倍率
        let base_wheel = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Settings),
            strings.input_wheel_multiplier_title,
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
            strings.input_drag_threshold_title,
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
            strings.input_click_cooldown_title,
            if cfg.single_click_cooldown_ms == 0 {
                strings.input_click_cooldown_disabled.to_owned()
            } else {
                format!("{} ms", cfg.single_click_cooldown_ms)
            },
            hl("input_and_search.pointer"),
            |right, _| {
                let options: Vec<String> = CLICK_COOLDOWN_PRESETS
                    .iter()
                    .map(|&v| {
                        if v == 0 {
                            strings.input_click_cooldown_off.to_owned()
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
            strings.input_context_menu_title,
            strings.input_context_menu_desc,
            hl("input_and_search.menus_and_dropdown"),
            |right, _| {
                let options: Vec<String> = CONTEXT_MENU_MODE_VARIANTS
                    .iter()
                    .map(|&mode| context_menu_mode_label(mode, strings).to_owned())
                    .collect();
                let selected = CONTEXT_MENU_MODE_VARIANTS
                    .iter()
                    .position(|&m| m == base_menu.default_context_menu_mode)
                    .unwrap_or(0);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_menu.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x204), desc, move |idx| {
                        let mut next = base.clone();
                        next.default_context_menu_mode = CONTEXT_MENU_MODE_VARIANTS
                            .get(idx)
                            .copied()
                            .unwrap_or(ContextMenuMode::Compact);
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
            strings.input_dropdown_footer_title,
            strings.input_dropdown_footer_desc,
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
    page.card_group(mix_key(mod_key, 0x20), |group| {
        let base_qp = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x106),
            SettingsIconSlot::fluent(FluentIcon::Search),
            strings.input_quanpin_title,
            strings.input_quanpin_desc,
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
            strings.input_shuangpin_title,
            strings.input_shuangpin_desc,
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
            strings.input_shuangpin_scheme_title,
            strings.input_shuangpin_scheme_desc,
            hl("input_and_search.pinyin_search"),
            |right, _| {
                let options: Vec<String> = SHUANGPIN_SCHEME_VARIANTS
                    .iter()
                    .map(|&scheme| shuangpin_scheme_label(scheme, strings).to_owned())
                    .collect();
                let selected = SHUANGPIN_SCHEME_VARIANTS
                    .iter()
                    .position(|&s| s == base_scheme.search_shuangpin_scheme)
                    .unwrap_or(0);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_scheme.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x208), desc, move |idx| {
                        let mut next = base.clone();
                        next.search_shuangpin_scheme = SHUANGPIN_SCHEME_VARIANTS
                            .get(idx)
                            .copied()
                            .unwrap_or(ShuangpinScheme::Microsoft);
                        SettingsEvent::InputAndSearchChanged(next)
                    });
                });
            },
        );

        let base_init = cfg.clone();
        group.card_highlighted(
            mix_key(mod_key, 0x109),
            SettingsIconSlot::fluent(FluentIcon::Search),
            strings.input_initials_title,
            strings.input_initials_desc,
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
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::InputAndSearch),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::InputAndSearch),
        store,
    );
}
