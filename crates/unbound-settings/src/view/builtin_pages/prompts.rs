//! 提示与行为内置模块（已记忆弹窗决策、主窗口关闭行为、加载延迟防闪烁与 DevTools 策略）。

use unbound_abi::{Align, Dim, RawNodeDesc};
use unbound_app::DevToolsPolicy;
use unbound_app::prompt_decisions::{
    PROMPT_ACTION_WINDOW_CLOSE_EXIT, PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
};
use unbound_app::settings::SettingsIconSlot;
use unbound_app::{ViewBuilder, mix_key};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::SettingsStore;
use unbound_theme::typography;
use unbound_widgets::{BadgeDesc, ButtonDesc, ButtonSize, ButtonVariant, SelectDesc, SliderDesc};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::{BuiltinSettingsModule, SettingsRegistry};
use crate::state::{store_devtools_policy, store_loading_feedback, store_prompt_decision_store};

use super::super::keys::*;
use super::super::overlays::DisabledAwareWidget;
use super::super::{SettingsExtensionSlot, SettingsRenderHooks, SettingsViewConfig};

#[expect(clippy::too_many_arguments)]
pub(super) fn render_prompts_and_behavior_module(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x0010_8200);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let prompt_reg = registry.prompt_decisions();
    let merged_decisions = store_prompt_decision_store(store, &view_state.session_prompt_decisions);
    let generic_entries = merged_decisions.generic_list_entries(prompt_reg);
    let generic_count = generic_entries.len();

    // ── 分节 1：已记忆弹窗决策（所见即所清，绝不包含 DedicatedControl 项）──
    col.col_stretch(
        mix_key(mod_key, 0x10),
        typography::geometry::SETTINGS_SECTION_HEADER_GAP,
        |sec| {
            // 分节标题行：标题 + 通用列表计数徽标 + 「清空全部决策」按钮。
            let mut hdr_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .gap(8.0)
                .align(Align::Center);
            hdr_desc.flex_shrink = 0.0;
            sec.container(mix_key(mod_key, 0x11), hdr_desc, |hdr| {
                hdr.text_primary(
                    mix_key(mod_key, 0x12),
                    strings.prompts_section_remembered_title,
                    typography::font_size::BODY_STRONG,
                    typography::weight::SEMIBOLD,
                );
                hdr.badge(
                    mix_key(mod_key, 0x13),
                    BadgeDesc::new(Rect::ZERO, generic_count.to_string()),
                );
                hdr.spacer(mix_key(mod_key, 0x14));
                let clear_btn = ButtonDesc::label(strings.prompts_btn_clear_all)
                    .variant(ButtonVariant::Subtle)
                    .size(ButtonSize::Sm)
                    .shell_icon(FluentIcon::Trash);
                if generic_entries.is_empty() {
                    hdr.unscoped(|ui| {
                        ui.add(
                            SETTINGS_PROMPT_CLEAR_ALL_KEY,
                            DisabledAwareWidget {
                                inner: clear_btn,
                                disabled: true,
                            },
                        );
                    });
                } else {
                    let prompt_ids: Vec<String> = generic_entries
                        .iter()
                        .map(|rec| rec.prompt_id.clone())
                        .collect();
                    hdr.unscoped(|ui| {
                        ui.button_action(
                            SETTINGS_PROMPT_CLEAR_ALL_KEY,
                            clear_btn,
                            SettingsEvent::PromptDecisionsCleared { prompt_ids },
                        );
                    });
                }
            });

            if generic_entries.is_empty() {
                sec.settings_card(mix_key(mod_key, 0x15), |card| {
                    card.row_with_icon_highlighted(
                        mix_key(mod_key, 0x16),
                        FluentIcon::Info,
                        strings.prompts_empty_state,
                        strings.prompts_section_remembered_subtitle,
                        hl("prompts_and_behavior.remembered_decisions"),
                        |_, _| {},
                    );
                });
            } else {
                sec.settings_card_group(mix_key(mod_key, 0x17), |group| {
                    for (row_idx, rec) in generic_entries.iter().enumerate() {
                        let row_key = mix_key(mod_key, 0x100 + (row_idx as u64));
                        let row_item_id =
                            format!("prompts_and_behavior.decision.{}", rec.prompt_id);
                        let is_hl =
                            hl("prompts_and_behavior.remembered_decisions") || hl(&row_item_id);

                        if let Some(desc) = prompt_reg.get(&rec.prompt_id) {
                            if !desc.actions.is_empty() {
                                let title = desc.title_for(config.locale).to_owned();
                                let raw_desc = desc.description_for(config.locale);
                                let subtitle = if rec.scope.is_session_only() {
                                    if raw_desc.is_empty() {
                                        strings.prompts_badge_session_only.to_owned()
                                    } else {
                                        format!(
                                            "{raw_desc} · {}",
                                            strings.prompts_badge_session_only
                                        )
                                    }
                                } else {
                                    raw_desc.to_owned()
                                };
                                let mut options: Vec<String> = desc
                                    .actions
                                    .iter()
                                    .map(|opt| opt.label_for(config.locale).to_owned())
                                    .collect();
                                options.push(strings.prompts_action_ask_every_time.to_owned());

                                let action_ids: Vec<String> = desc
                                    .actions
                                    .iter()
                                    .map(|opt| opt.action_id.clone())
                                    .collect();
                                let selected =
                                    action_ids.iter().position(|id| id == &rec.action_id);
                                let prompt_id = rec.prompt_id.clone();
                                let scope = desc.scope;
                                let select_key = settings_prompt_decision_select_key(row_idx);

                                group.card_highlighted(
                                    row_key,
                                    SettingsIconSlot::fluent(FluentIcon::Info),
                                    title,
                                    subtitle,
                                    is_hl,
                                    |right, _| {
                                        let mut select_desc = SelectDesc::new(Rect::ZERO, options);
                                        select_desc.initial_selection = selected;
                                        right.unscoped(|ui| {
                                            ui.select_action(select_key, select_desc, move |idx| {
                                                if let Some(action_id) = action_ids.get(idx) {
                                                    SettingsEvent::PromptDecisionChanged {
                                                        prompt_id: prompt_id.clone(),
                                                        action_id: action_id.clone(),
                                                        scope,
                                                    }
                                                } else {
                                                    SettingsEvent::PromptDecisionForgotten(
                                                        prompt_id.clone(),
                                                    )
                                                }
                                            });
                                        });
                                    },
                                );
                                continue;
                            }
                        }

                        // 未注册残留旧键（或无合法动作列表）：回退只读文案 + 「清除」按钮（副标题已含 action_id，不再重复挂 Neutral 胶囊）。
                        let orphan_title = rec.prompt_id.clone();
                        let orphan_subtitle =
                            format!("{} · {}", strings.prompts_badge_unregistered, rec.action_id);
                        let orphan_prompt_id = rec.prompt_id.clone();
                        let clear_key = settings_prompt_decision_clear_key(row_idx);

                        group.card_highlighted(
                            row_key,
                            SettingsIconSlot::fluent(FluentIcon::Warning),
                            orphan_title,
                            orphan_subtitle,
                            is_hl,
                            |right, _| {
                                right.unscoped(|ui| {
                                    ui.button_action(
                                        clear_key,
                                        ButtonDesc::label(strings.prompts_btn_clear_one)
                                            .variant(ButtonVariant::Secondary)
                                            .size(ButtonSize::Sm)
                                            .shell_icon(FluentIcon::Trash),
                                        SettingsEvent::PromptDecisionForgotten(orphan_prompt_id),
                                    );
                                });
                            },
                        );
                    }
                });
            }
        },
    );

    // ── 分节 2：窗口与调试行为（全部使用 Select 下拉控件）──
    col.settings_section(
        mix_key(mod_key, 0x20),
        strings.prompts_section_behavior_title,
        |section| {
            // 2.1 关闭主窗口行为（仅当宿主声明支持托盘/关窗策略时展示，直连 PROMPT_ID_WINDOW_CLOSE SSOT）。
            if config.supports_window_close_policy {
                let current_close = merged_decisions.window_close_action();
                let close_selected = match current_close {
                    Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY) => 1,
                    Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT) => 2,
                    _ => 0,
                };
                section.card_highlighted(
                    mix_key(mod_key, 0x21),
                    SettingsIconSlot::fluent(FluentIcon::Window),
                    strings.prompts_window_close_label,
                    strings.prompts_window_close_description,
                    hl("prompts_and_behavior.window_close"),
                    |right, _| {
                        let options = vec![
                            strings.prompts_window_close_ask.to_owned(),
                            strings.prompts_window_close_minimize_to_tray.to_owned(),
                            strings.prompts_window_close_exit.to_owned(),
                        ];
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(close_selected);
                        right.unscoped(|ui| {
                            ui.select_action(SETTINGS_SELECT_WINDOW_CLOSE_KEY, desc, |idx| {
                                let action = match idx {
                                    1 => {
                                        Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY.to_owned())
                                    }
                                    2 => Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT.to_owned()),
                                    _ => None,
                                };
                                SettingsEvent::WindowCloseBehaviorChanged(action)
                            });
                        });
                    },
                );
            }

            // 2.2 UI 调试工具（DevTools）策略下拉 + 非禁用态轻量「打开 (F12)」按钮。
            let policy = store_devtools_policy(store);
            let devtools_selected = match policy {
                DevToolsPolicy::Enabled => 0,
                DevToolsPolicy::HotkeyOnly => 1,
                DevToolsPolicy::Disabled => 2,
            };
            section.card_highlighted(
                mix_key(mod_key, 0x22),
                SettingsIconSlot::fluent(FluentIcon::Terminal),
                strings.prompts_devtools_label,
                strings.prompts_devtools_description,
                hl("prompts_and_behavior.devtools"),
                |right, _| {
                    right.row_start(mix_key(mod_key, 0x23), 8.0, |ctrls| {
                        let options = vec![
                            strings.prompts_devtools_enabled.to_owned(),
                            strings.prompts_devtools_hotkey_only.to_owned(),
                            strings.prompts_devtools_disabled.to_owned(),
                        ];
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(devtools_selected);
                        ctrls.unscoped(|ui| {
                            ui.select_action(SETTINGS_SELECT_DEVTOOLS_POLICY_KEY, desc, |idx| {
                                let next = match idx {
                                    1 => DevToolsPolicy::HotkeyOnly,
                                    2 => DevToolsPolicy::Disabled,
                                    _ => DevToolsPolicy::Enabled,
                                };
                                SettingsEvent::DevToolsPolicyChanged(next)
                            });
                            if policy != DevToolsPolicy::Disabled {
                                ui.button_action(
                                    SETTINGS_DEVTOOLS_OPEN_KEY,
                                    ButtonDesc::label(strings.prompts_devtools_btn_open)
                                        .variant(ButtonVariant::Subtle)
                                        .size(ButtonSize::Sm)
                                        .shell_icon(FluentIcon::Code),
                                    SettingsEvent::DevToolsOpenRequested,
                                );
                            }
                        });
                    });
                },
            );

            // 2.3 全局加载占位延迟（单一控件 0..=1000ms，步进 50ms，默认 250ms；不受动画总开关锁死）。
            let effective_delay_ms = store_loading_feedback(store).clamped_delay_ms();
            let slider_delay_ms = effective_delay_ms.min(MAX_LOADING_DELAY_UI_MS) as f32;
            section.card_highlighted(
                mix_key(mod_key, 0x24),
                SettingsIconSlot::fluent(FluentIcon::Clock),
                strings.prompts_loading_delay_label,
                strings.prompts_loading_delay_description,
                hl("prompts_and_behavior.loading_delay"),
                |right, _| {
                    right.row_start(mix_key(mod_key, 0x25), 8.0, |ctrls| {
                        ctrls.text_muted(
                            mix_key(mod_key, 0x26),
                            format!("{effective_delay_ms} ms"),
                            typography::font_size::BODY,
                        );
                        ctrls.unscoped(|u| {
                            let slider = SliderDesc::new(
                                Rect::new(0.0, 0.0, 180.0, 32.0),
                                "",
                                slider_delay_ms,
                                0.0,
                                MAX_LOADING_DELAY_UI_MS as f32,
                            )
                            .with_step(LOADING_DELAY_UI_STEP_MS as f32);
                            u.slider(SETTINGS_SLIDER_LOADING_DELAY_KEY, slider);
                        });
                    });
                },
            );
        },
    );

    // 3. 宿主扩展插槽（额外行为行与底部扩展区块）。
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::PromptsAndBehavior),
        store,
    );
    hooks.render_slot(
        col,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::PromptsAndBehavior),
        store,
    );
}
