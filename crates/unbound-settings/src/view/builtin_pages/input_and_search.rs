//! 输入与搜索内置模块（滚轮倍率、拖拽防抖、单击冷却、右键菜单模式与拼音/双拼/首字母检索）。

use unbound_app::mix_key;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::{
    ContextMenuMode, DragGuardPresetSetting, DragGuardSettings, SettingsStore, ShuangpinScheme,
};
use unbound_widgets::{ButtonDesc, SelectDesc, SwitchDesc, TooltipDesc};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;

use super::super::keys::SETTINGS_EXPANDER_DRAG_GUARD_KEY;
use super::super::overlays::DisabledAwareWidget;
use super::super::{SettingsExtensionSlot, SettingsRenderHooks};

const WHEEL_MULTIPLIER_PRESETS: [f32; 6] = [0.5, 0.75, 1.0, 1.5, 2.0, 3.0];
const CLICK_COOLDOWN_PRESETS: [u32; 5] = [0, 80, 150, 250, 400];
const DRAG_GUARD_START_DP_PRESETS: [f64; 6] = [5.0, 6.0, 8.0, 10.0, 12.0, 16.0];
const DRAG_GUARD_MIN_INTENT_MS_PRESETS: [u64; 6] = [120, 140, 200, 280, 360, 450];
const DRAG_GUARD_MUTATING_DWELL_MS_PRESETS: [u64; 6] = [40, 80, 120, 220, 300, 400];
const DRAG_GUARD_MUTATING_CHAIN_DWELL_MS_PRESETS: [u64; 6] = [40, 50, 80, 140, 180, 240];
const DRAG_GUARD_DESTRUCTIVE_HOLD_MS_PRESETS: [u64; 5] = [250, 350, 500, 700, 900];
const DRAG_GUARD_ORIGIN_CANCEL_RADIUS_DP_PRESETS: [f64; 5] = [8.0, 10.0, 14.0, 18.0, 24.0];

/// 防误拖拽高级参数折叠区稳定标识。
pub const DRAG_GUARD_ADVANCED_SECTION_ID: &str = "input_and_search.drag_guard.advanced";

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

fn drag_guard_preset_label(
    preset: DragGuardPresetSetting,
    strings: &SettingsStrings,
) -> &'static str {
    match preset {
        DragGuardPresetSetting::Relaxed => strings.drag_guard_preset_relaxed,
        DragGuardPresetSetting::Standard => strings.drag_guard_preset_standard,
        DragGuardPresetSetting::Strict => strings.drag_guard_preset_strict,
    }
}

fn exact_u64_preset_index(presets: &[u64], value: u64) -> Option<usize> {
    presets.iter().position(|&p| p == value)
}

fn exact_u32_preset_index(presets: &[u32], value: u32) -> Option<usize> {
    presets.iter().position(|&p| p == value)
}

fn exact_f32_preset_index(presets: &[f32], value: f32) -> Option<usize> {
    presets.iter().position(|&p| (p - value).abs() < 1e-3)
}

fn format_dp(value: f64) -> String {
    if (value - value.round()).abs() < 1e-6 {
        format!("{:.0} dp", value.round())
    } else {
        format!("{value:.1} dp")
    }
}

fn exact_f64_preset_index(presets: &[f64], value: f64) -> Option<usize> {
    presets.iter().position(|&p| (p - value).abs() < 1e-4)
}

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

/// 渲染可复用的防误拖拽设置卡片组（主开关 + 预设档位 + 可折叠高级参数与恢复默认）。
///
/// 供内置「输入与搜索」页与宿主自定义设置分区共源调用，避免同一页面并列重复的拖拽阈值控件。
pub fn render_drag_guard_settings_group(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
) {
    let group_key = mix_key(root_key, 0x195e_0300);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let cfg = &store.builtin().input_and_search;
    let dg = &cfg.drag_guard;
    let advanced_expanded = view_state.is_section_expanded(DRAG_GUARD_ADVANCED_SECTION_ID);

    page.card_group(mix_key(group_key, 0x10), |group| {
        // 1. 防误拖拽总开关（关闭时保留预设与高级微调值，且保留 DropCommitGrant / 自落 / Esc 取消底线）
        let base_enabled = cfg.clone();
        group.card_highlighted(
            mix_key(group_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Shield),
            strings.drag_guard_enabled_title,
            strings.drag_guard_enabled_desc,
            hl("input_and_search.drag_guard.enabled"),
            |right, _| {
                let k = mix_key(group_key, 0x201);
                let mut next = base_enabled.clone();
                next.drag_guard = next
                    .drag_guard
                    .with_enabled(!base_enabled.drag_guard.enabled);
                right.unscoped(|ui| {
                    ui.bind_action(k, SettingsEvent::InputAndSearchChanged(next));
                    ui.switch(
                        k,
                        SwitchDesc::labeled("", base_enabled.drag_guard.enabled)
                            .with_state_labels(strings.toggle_on, strings.toggle_off),
                    );
                });
            },
        );

        // 2. 防误拖拽预设档位（Relaxed / Standard / Strict）
        let base_preset = cfg.clone();
        group.card_highlighted(
            mix_key(group_key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Grid),
            strings.drag_guard_preset_title,
            strings.drag_guard_preset_desc,
            hl("input_and_search.drag_guard.preset"),
            |right, _| {
                let options: Vec<String> = DragGuardPresetSetting::ALL
                    .iter()
                    .map(|&preset| drag_guard_preset_label(preset, strings).to_owned())
                    .collect();
                let selected = DragGuardPresetSetting::ALL
                    .iter()
                    .position(|&p| p == base_preset.drag_guard.preset)
                    .unwrap_or(1);
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_preset.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(group_key, 0x202), desc, move |idx| {
                        let mut next = base.clone();
                        let preset = DragGuardPresetSetting::ALL
                            .get(idx)
                            .copied()
                            .unwrap_or(DragGuardPresetSetting::Standard);
                        next.drag_guard.apply_preset(preset);
                        SettingsEvent::InputAndSearchChanged(next)
                    });
                });
            },
        );
    });

    // 3. 可折叠高级参数与恢复默认
    page.custom_block(mix_key(group_key, 0x20), |col| {
        col.unscoped(|ui| {
            ui.settings_expander_with_icon_slot(
                SETTINGS_EXPANDER_DRAG_GUARD_KEY,
                SettingsIconSlot::fluent(FluentIcon::Settings),
                strings.drag_guard_advanced_title,
                strings.drag_guard_advanced_desc,
                advanced_expanded,
                |card| {
                    // 3.1 drag_start_dp
                    let base_start = cfg.clone();
                    card.row_highlighted(
                        mix_key(group_key, 0x301),
                        strings.drag_guard_start_dp_title,
                        format_dp(dg.drag_start_dp),
                        hl("input_and_search.drag_guard.drag_start_dp"),
                        |right, _| {
                            let cur = base_start.drag_guard.drag_start_dp;
                            let mut options: Vec<String> = DRAG_GUARD_START_DP_PRESETS
                                .iter()
                                .map(|&v| format_dp(v))
                                .collect();
                            let selected = if let Some(idx) =
                                exact_f64_preset_index(&DRAG_GUARD_START_DP_PRESETS, cur)
                            {
                                idx
                            } else {
                                options.push(format!(
                                    "{} ({})",
                                    strings.outline_preset_custom,
                                    format_dp(cur)
                                ));
                                options.len() - 1
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let base = base_start.clone();
                            right.unscoped(|u| {
                                u.select_action(mix_key(group_key, 0x401), desc, move |idx| {
                                    let mut next = base.clone();
                                    next.drag_guard.drag_start_dp = DRAG_GUARD_START_DP_PRESETS
                                        .get(idx)
                                        .copied()
                                        .unwrap_or(cur);
                                    next.drag_guard = next.drag_guard.sanitized();
                                    SettingsEvent::InputAndSearchChanged(next)
                                });
                            });
                        },
                    );

                    // 3.2 min_intent_ms
                    let base_intent = cfg.clone();
                    card.row_highlighted(
                        mix_key(group_key, 0x302),
                        strings.drag_guard_min_intent_ms_title,
                        format!("{} ms", dg.min_intent_ms),
                        hl("input_and_search.drag_guard.min_intent_ms"),
                        |right, _| {
                            let cur = base_intent.drag_guard.min_intent_ms;
                            let mut options: Vec<String> = DRAG_GUARD_MIN_INTENT_MS_PRESETS
                                .iter()
                                .map(|&v| format!("{v} ms"))
                                .collect();
                            let selected = if let Some(idx) =
                                exact_u64_preset_index(&DRAG_GUARD_MIN_INTENT_MS_PRESETS, cur)
                            {
                                idx
                            } else {
                                options.push(format!(
                                    "{} ({cur} ms)",
                                    strings.outline_preset_custom
                                ));
                                options.len() - 1
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let base = base_intent.clone();
                            right.unscoped(|u| {
                                u.select_action(mix_key(group_key, 0x402), desc, move |idx| {
                                    let mut next = base.clone();
                                    next.drag_guard.min_intent_ms =
                                        DRAG_GUARD_MIN_INTENT_MS_PRESETS
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(cur);
                                    next.drag_guard = next.drag_guard.sanitized();
                                    SettingsEvent::InputAndSearchChanged(next)
                                });
                            });
                        },
                    );

                    // 3.3 mutating_dwell_ms
                    let base_mut_dwell = cfg.clone();
                    card.row_highlighted(
                        mix_key(group_key, 0x303),
                        strings.drag_guard_mutating_dwell_ms_title,
                        format!("{} ms", dg.mutating_dwell_ms),
                        hl("input_and_search.drag_guard.mutating_dwell_ms"),
                        |right, _| {
                            let cur = base_mut_dwell.drag_guard.mutating_dwell_ms;
                            let mut options: Vec<String> = DRAG_GUARD_MUTATING_DWELL_MS_PRESETS
                                .iter()
                                .map(|&v| format!("{v} ms"))
                                .collect();
                            let selected = if let Some(idx) =
                                exact_u64_preset_index(&DRAG_GUARD_MUTATING_DWELL_MS_PRESETS, cur)
                            {
                                idx
                            } else {
                                options.push(format!(
                                    "{} ({cur} ms)",
                                    strings.outline_preset_custom
                                ));
                                options.len() - 1
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let base = base_mut_dwell.clone();
                            right.unscoped(|u| {
                                u.select_action(mix_key(group_key, 0x403), desc, move |idx| {
                                    let mut next = base.clone();
                                    next.drag_guard.mutating_dwell_ms =
                                        DRAG_GUARD_MUTATING_DWELL_MS_PRESETS
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(cur);
                                    next.drag_guard = next.drag_guard.sanitized();
                                    SettingsEvent::InputAndSearchChanged(next)
                                });
                            });
                        },
                    );

                    // 3.4 mutating_chain_dwell_ms
                    let base_mut_chain = cfg.clone();
                    card.row_highlighted(
                        mix_key(group_key, 0x304),
                        strings.drag_guard_mutating_chain_dwell_ms_title,
                        format!("{} ms", dg.mutating_chain_dwell_ms),
                        hl("input_and_search.drag_guard.mutating_chain_dwell_ms"),
                        |right, _| {
                            let cur = base_mut_chain.drag_guard.mutating_chain_dwell_ms;
                            let mut options: Vec<String> =
                                DRAG_GUARD_MUTATING_CHAIN_DWELL_MS_PRESETS
                                    .iter()
                                    .map(|&v| format!("{v} ms"))
                                    .collect();
                            let selected = if let Some(idx) = exact_u64_preset_index(
                                &DRAG_GUARD_MUTATING_CHAIN_DWELL_MS_PRESETS,
                                cur,
                            ) {
                                idx
                            } else {
                                options.push(format!(
                                    "{} ({cur} ms)",
                                    strings.outline_preset_custom
                                ));
                                options.len() - 1
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let base = base_mut_chain.clone();
                            right.unscoped(|u| {
                                u.select_action(mix_key(group_key, 0x404), desc, move |idx| {
                                    let mut next = base.clone();
                                    next.drag_guard.mutating_chain_dwell_ms =
                                        DRAG_GUARD_MUTATING_CHAIN_DWELL_MS_PRESETS
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(cur);
                                    next.drag_guard = next.drag_guard.sanitized();
                                    SettingsEvent::InputAndSearchChanged(next)
                                });
                            });
                        },
                    );

                    // 3.5 destructive_hold_ms
                    let base_dest = cfg.clone();
                    card.row_highlighted(
                        mix_key(group_key, 0x305),
                        strings.drag_guard_destructive_hold_ms_title,
                        format!("{} ms", dg.destructive_hold_ms),
                        hl("input_and_search.drag_guard.destructive_hold_ms"),
                        |right, _| {
                            let cur = base_dest.drag_guard.destructive_hold_ms;
                            let mut options: Vec<String> = DRAG_GUARD_DESTRUCTIVE_HOLD_MS_PRESETS
                                .iter()
                                .map(|&v| format!("{v} ms"))
                                .collect();
                            let selected = if let Some(idx) =
                                exact_u64_preset_index(&DRAG_GUARD_DESTRUCTIVE_HOLD_MS_PRESETS, cur)
                            {
                                idx
                            } else {
                                options.push(format!(
                                    "{} ({cur} ms)",
                                    strings.outline_preset_custom
                                ));
                                options.len() - 1
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let base = base_dest.clone();
                            right.unscoped(|u| {
                                u.select_action(mix_key(group_key, 0x405), desc, move |idx| {
                                    let mut next = base.clone();
                                    next.drag_guard.destructive_hold_ms =
                                        DRAG_GUARD_DESTRUCTIVE_HOLD_MS_PRESETS
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(cur);
                                    next.drag_guard = next.drag_guard.sanitized();
                                    SettingsEvent::InputAndSearchChanged(next)
                                });
                            });
                        },
                    );

                    // 3.6 origin_cancel_radius_dp
                    let base_origin = cfg.clone();
                    card.row_highlighted(
                        mix_key(group_key, 0x306),
                        strings.drag_guard_origin_cancel_radius_dp_title,
                        format_dp(dg.origin_cancel_radius_dp),
                        hl("input_and_search.drag_guard.origin_cancel_radius_dp"),
                        |right, _| {
                            let cur = base_origin.drag_guard.origin_cancel_radius_dp;
                            let mut options: Vec<String> =
                                DRAG_GUARD_ORIGIN_CANCEL_RADIUS_DP_PRESETS
                                    .iter()
                                    .map(|&v| format_dp(v))
                                    .collect();
                            let selected = if let Some(idx) = exact_f64_preset_index(
                                &DRAG_GUARD_ORIGIN_CANCEL_RADIUS_DP_PRESETS,
                                cur,
                            ) {
                                idx
                            } else {
                                options.push(format!(
                                    "{} ({})",
                                    strings.outline_preset_custom,
                                    format_dp(cur)
                                ));
                                options.len() - 1
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let base = base_origin.clone();
                            right.unscoped(|u| {
                                u.select_action(mix_key(group_key, 0x406), desc, move |idx| {
                                    let mut next = base.clone();
                                    next.drag_guard.origin_cancel_radius_dp =
                                        DRAG_GUARD_ORIGIN_CANCEL_RADIUS_DP_PRESETS
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(cur);
                                    next.drag_guard = next.drag_guard.sanitized();
                                    SettingsEvent::InputAndSearchChanged(next)
                                });
                            });
                        },
                    );

                    // 3.7 恢复默认（当前已是默认配置时禁用按钮并提示原因，避免空操作）
                    let is_default = *dg == DragGuardSettings::default();
                    let base_reset = cfg.clone();
                    card.row_highlighted(
                        mix_key(group_key, 0x307),
                        strings.drag_guard_reset_default_title,
                        strings.drag_guard_preset_standard,
                        hl("input_and_search.drag_guard.reset"),
                        |right, _| {
                            let k = mix_key(group_key, 0x407);
                            let mut next = base_reset.clone();
                            next.drag_guard = DragGuardSettings::default();
                            let btn = ButtonDesc::label(strings.drag_guard_reset_default_action);
                            right.unscoped(|u| {
                                if is_default {
                                    u.add(
                                        k,
                                        DisabledAwareWidget {
                                            inner: btn,
                                            disabled: true,
                                        },
                                    );
                                    u.tooltip_for(
                                        k,
                                        TooltipDesc::labeled(
                                            Rect::ZERO,
                                            Rect::ZERO,
                                            strings.drag_guard_preset_standard,
                                        ),
                                    );
                                } else {
                                    u.bind_action(k, SettingsEvent::InputAndSearchChanged(next));
                                    u.button(k, btn);
                                }
                            });
                        },
                    );
                },
            );
        });
    });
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

    render_drag_guard_settings_group(page, mod_key, store, view_state, strings);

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
                let cur = base_wheel.wheel_scroll_multiplier;
                let mut options: Vec<String> = WHEEL_MULTIPLIER_PRESETS
                    .iter()
                    .map(|&v| format!("{v:.2}x"))
                    .collect();
                let selected =
                    if let Some(idx) = exact_f32_preset_index(&WHEEL_MULTIPLIER_PRESETS, cur) {
                        idx
                    } else {
                        options.push(format!("{} ({cur:.2}x)", strings.outline_preset_custom));
                        options.len() - 1
                    };
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_wheel.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x201), desc, move |idx| {
                        let mut next = base.clone();
                        next.wheel_scroll_multiplier =
                            WHEEL_MULTIPLIER_PRESETS.get(idx).copied().unwrap_or(cur);
                        SettingsEvent::InputAndSearchChanged(next)
                    });
                });
            },
        );

        // 2. 单击误触冷却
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
                let cur = base_click.single_click_cooldown_ms;
                let mut options: Vec<String> = CLICK_COOLDOWN_PRESETS
                    .iter()
                    .map(|&v| {
                        if v == 0 {
                            strings.input_click_cooldown_off.to_owned()
                        } else {
                            format!("{v} ms")
                        }
                    })
                    .collect();
                let selected =
                    if let Some(idx) = exact_u32_preset_index(&CLICK_COOLDOWN_PRESETS, cur) {
                        idx
                    } else {
                        options.push(format!("{} ({cur} ms)", strings.outline_preset_custom));
                        options.len() - 1
                    };
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                let base = base_click.clone();
                right.unscoped(|ui| {
                    ui.select_action(mix_key(mod_key, 0x203), desc, move |idx| {
                        let mut next = base.clone();
                        next.single_click_cooldown_ms =
                            CLICK_COOLDOWN_PRESETS.get(idx).copied().unwrap_or(cur);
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
                let k = mix_key(mod_key, 0x208);
                right.unscoped(|ui| {
                    if base_scheme.search_shuangpin_enabled {
                        ui.select_action(k, desc, move |idx| {
                            let mut next = base.clone();
                            next.search_shuangpin_scheme = SHUANGPIN_SCHEME_VARIANTS
                                .get(idx)
                                .copied()
                                .unwrap_or(ShuangpinScheme::Microsoft);
                            SettingsEvent::InputAndSearchChanged(next)
                        });
                    } else {
                        for idx in 0..desc.options.len() {
                            desc = desc
                                .with_disabled_option_reason(idx, strings.input_shuangpin_desc);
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
                                strings.input_shuangpin_desc,
                            ),
                        );
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_preset_helpers_detect_custom_values() {
        assert_eq!(exact_f32_preset_index(&WHEEL_MULTIPLIER_PRESETS, 1.37), None);
        assert_eq!(exact_u32_preset_index(&CLICK_COOLDOWN_PRESETS, 123), None);
        assert_eq!(
            exact_f64_preset_index(&DRAG_GUARD_START_DP_PRESETS, 7.5),
            None
        );
        assert_eq!(
            exact_u64_preset_index(&DRAG_GUARD_MIN_INTENT_MS_PRESETS, 233),
            None
        );
    }
}
