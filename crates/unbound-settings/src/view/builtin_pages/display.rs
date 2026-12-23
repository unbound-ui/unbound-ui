//! 显示与字体内置模块（UI 缩放比例、界面主字体、等宽字体与字号缩放）。

use unbound_app::mix_key;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_gpu::{PresentMode, PresentSyncMode};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_platform::{
    DEFAULT_DISPLAY_REFRESH_HZ, FrameRateCap, InteractiveFrameRateCap, RenderThrottleState,
    resolve_display_refresh_hz,
};
use unbound_settings_core::SettingsStore;
use unbound_text::TextStyle;
use unbound_theme::{FontSettings, typography};
use unbound_widgets::{AlertDesc, SelectDesc, Severity, SwitchDesc, TooltipDesc};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;
use crate::state::{store_clamped_ui_scale, store_font_settings, store_frame_pacing_config};

use super::super::keys::*;
use super::super::overlays::DisabledAwareWidget;
use super::super::{SettingsExtensionSlot, SettingsRenderHooks, SettingsViewConfig};

/// 将显示器刷新率格式化为简洁读数（整数刷新率省略小数位，小数保留两位，如 `144 Hz`、`59.94 Hz`）。
fn format_hz_readout(hz: f32) -> String {
    let clamped = resolve_display_refresh_hz(Some(hz));
    if (clamped - clamped.round()).abs() < 0.05 {
        format!("{} Hz", clamped.round() as u32)
    } else {
        format!("{clamped:.2} Hz")
    }
}

/// 返回常规与动画帧率上限预设的本地化文案。
fn format_base_frame_cap_label(cap: FrameRateCap, strings: &SettingsStrings) -> String {
    match cap {
        FrameRateCap::MatchDisplay => strings.frame_pacing_cap_match_display.to_owned(),
        FrameRateCap::Fixed(fps) => format!("{fps} FPS"),
        FrameRateCap::Unlimited => strings.frame_pacing_cap_unlimited.to_owned(),
    }
}

/// 返回主动交互频率上限预设的本地化文案。
fn format_interactive_frame_cap_label(
    cap: InteractiveFrameRateCap,
    strings: &SettingsStrings,
) -> String {
    match cap {
        InteractiveFrameRateCap::MatchDisplay => strings.frame_pacing_cap_match_display.to_owned(),
        InteractiveFrameRateCap::FollowInputWithCap(fps) => {
            strings.fmt_frame_pacing_interactive_follow_template(fps)
        }
        InteractiveFrameRateCap::Unlimited => strings.frame_pacing_cap_unlimited.to_owned(),
    }
}

/// 返回呈现同步模式对应的本地化文案。
const fn present_sync_mode_label(mode: PresentSyncMode, strings: &SettingsStrings) -> &'static str {
    match mode {
        PresentSyncMode::Auto => strings.frame_pacing_sync_auto,
        PresentSyncMode::StrictVSync => strings.frame_pacing_sync_strict_vsync,
        PresentSyncMode::LowLatencyTearing => strings.frame_pacing_sync_low_latency_tearing,
    }
}

/// 返回实际 Vulkan 呈现模式的标准技术名称（专有名词保留英文）。
const fn actual_present_mode_name(mode: PresentMode) -> &'static str {
    match mode {
        PresentMode::FifoLatestReady => "FifoLatestReady",
        PresentMode::Mailbox => "Mailbox",
        PresentMode::Fifo => "Fifo",
        PresentMode::Immediate => "Immediate",
    }
}

/// 返回后台失焦降帧预设的本地化文案。
fn format_unfocused_idle_label(fps: Option<u32>, strings: &SettingsStrings) -> String {
    match fps {
        None => strings.frame_pacing_unfocused_keep_active.to_owned(),
        Some(v) => format!("{v} FPS"),
    }
}

/// 定位常规帧率上限在预设列表中的精确索引；非预设值返回 `None` 以显式回显「自定义（当前值）」。
fn exact_base_cap_index(cap: FrameRateCap) -> Option<usize> {
    BASE_FRAME_RATE_CAP_PRESETS.iter().position(|&p| p == cap)
}

/// 定位主动交互频率上限在预设列表中的精确索引；非预设值返回 `None` 以显式回显「自定义（当前值）」。
fn exact_interactive_cap_index(cap: InteractiveFrameRateCap) -> Option<usize> {
    INTERACTIVE_FRAME_RATE_CAP_PRESETS
        .iter()
        .position(|&p| p == cap)
}

/// 定位后台失焦降帧策略在预设列表中的精确索引；非预设值返回 `None` 以显式回显「自定义（当前值）」。
fn exact_unfocused_idle_index(fps: Option<u32>) -> Option<usize> {
    UNFOCUSED_IDLE_FPS_PRESETS.iter().position(|&p| p == fps)
}

/// 定位浮点预设列表中的精确索引（容差 `1e-3`）。
fn exact_f32_preset_index(presets: &[f32], current: f32) -> Option<usize> {
    presets.iter().position(|&p| (p - current).abs() < 1e-3)
}

pub(super) fn render_display_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0xd159_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    let current_scale = store_clamped_ui_scale(store);
    let scale_pct = (current_scale * 100.0).round() as u32;

    page.card_group(mix_key(mod_key, 0x10), |group| {
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Desktop),
            strings.ui_scale_label,
            format!("{scale_pct}%"),
            hl("display.ui_scale"),
            |right, _| {
                let mut options: Vec<String> = UI_SCALE_DROPDOWN_PRESETS
                    .iter()
                    .map(|&p| format!("{}%", (p * 100.0).round() as u32))
                    .collect();
                let selected =
                    if let Some(idx) = exact_f32_preset_index(&UI_SCALE_DROPDOWN_PRESETS, current_scale)
                    {
                        idx
                    } else {
                        options.push(format!(
                            "{} ({scale_pct}%)",
                            strings.outline_preset_custom
                        ));
                        options.len() - 1
                    };
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_UI_SCALE_KEY, desc, move |idx| {
                        let scale = UI_SCALE_DROPDOWN_PRESETS
                            .get(idx)
                            .copied()
                            .unwrap_or(current_scale);
                        SettingsEvent::UiScaleChanged(scale)
                    });
                });
            },
        );
    });

    // 字体与排版折叠卡：默认收起，搜索命中任一字体子项时自动展开。
    let font_settings = store_font_settings(store);
    let ui_font_name = font_settings
        .ui_font_family
        .as_deref()
        .unwrap_or(strings.system_default);
    let font_scale = font_settings.clamped_scale();
    let typography_subtitle = format!("{ui_font_name} · {font_scale:.2}x");
    let typography_expanded = view_state
        .is_section_expanded(BuiltinExpander::Typography.section_id())
        || view_state.highlighted_item_id.as_deref().is_some_and(|id| {
            matches!(
                id,
                "display.ui_font" | "display.mono_font" | "display.font_scale"
            )
        });

    page.custom_block(mix_key(mod_key, 0x18), |col| {
        col.unscoped(|ui| {
            ui.settings_expander_with_icon_slot(
                BuiltinExpander::Typography.action_key(),
                SettingsIconSlot::fluent(FluentIcon::FileText),
                strings.typography_label,
                typography_subtitle,
                typography_expanded,
                |card| {
                    card.row_highlighted(
                        mix_key(mod_key, 0x102),
                        strings.ui_font_label,
                        store_font_settings(store)
                            .ui_font_family
                            .as_deref()
                            .unwrap_or(strings.system_default),
                        hl("display.ui_font"),
                        |right, _| {
                            let options: Vec<String> = UI_FONT_PRESETS
                                .iter()
                                .map(|&p| p.unwrap_or(strings.system_default).to_owned())
                                .collect();
                            let selected = UI_FONT_PRESETS
                                .iter()
                                .position(|&p| {
                                    p == store_font_settings(store).ui_font_family.as_deref()
                                })
                                .unwrap_or(0);
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let base_font = store_font_settings(store);
                            right.unscoped(|u| {
                                u.select_action(SETTINGS_SELECT_UI_FONT_KEY, desc, move |idx| {
                                    let mut next_font = base_font.clone();
                                    next_font.ui_font_family = UI_FONT_PRESETS
                                        .get(idx)
                                        .copied()
                                        .flatten()
                                        .map(str::to_owned);
                                    SettingsEvent::FontChanged(next_font)
                                });
                            });
                        },
                    );
                    card.row_highlighted(
                        mix_key(mod_key, 0x103),
                        strings.mono_font_label,
                        store_font_settings(store)
                            .mono_font_family
                            .as_deref()
                            .unwrap_or(strings.system_default),
                        hl("display.mono_font"),
                        |right, _| {
                            let options: Vec<String> = MONO_FONT_PRESETS
                                .iter()
                                .map(|&p| p.unwrap_or(strings.system_default).to_owned())
                                .collect();
                            let selected = MONO_FONT_PRESETS
                                .iter()
                                .position(|&p| {
                                    p == store_font_settings(store).mono_font_family.as_deref()
                                })
                                .unwrap_or(0);
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let base_font = store_font_settings(store);
                            right.unscoped(|u| {
                                u.select_action(SETTINGS_SELECT_MONO_FONT_KEY, desc, move |idx| {
                                    let mut next_font = base_font.clone();
                                    next_font.mono_font_family = MONO_FONT_PRESETS
                                        .get(idx)
                                        .copied()
                                        .flatten()
                                        .map(str::to_owned);
                                    SettingsEvent::FontChanged(next_font)
                                });
                            });
                        },
                    );
                    card.row_highlighted(
                        mix_key(mod_key, 0x104),
                        strings.font_scale_label,
                        format!("{font_scale:.2}x"),
                        hl("display.font_scale"),
                        |right, _| {
                            let mut options: Vec<String> = FONT_SCALE_PRESETS
                                .iter()
                                .map(|&p| format!("{p:.2}x"))
                                .collect();
                            let selected = if let Some(idx) =
                                exact_f32_preset_index(&FONT_SCALE_PRESETS, font_scale)
                            {
                                idx
                            } else {
                                options.push(format!(
                                    "{} ({font_scale:.2}x)",
                                    strings.outline_preset_custom
                                ));
                                options.len() - 1
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let base_font = store_font_settings(store);
                            right.unscoped(|u| {
                                u.select_action(SETTINGS_SELECT_FONT_SCALE_KEY, desc, move |idx| {
                                    let scale = FONT_SCALE_PRESETS
                                        .get(idx)
                                        .copied()
                                        .unwrap_or(font_scale);
                                    SettingsEvent::FontChanged(FontSettings {
                                        font_scale: scale,
                                        ..base_font.clone()
                                    })
                                });
                            });
                        },
                    );
                },
            );
        });
    });

    // 帧率与呈现调度（ADR-0136）：使用标准 Win11 SettingsExpander 与显式单色图标槽位。
    let pacing = store_frame_pacing_config(store);
    let telemetry = config.frame_pacing_telemetry;
    let display_hz = resolve_display_refresh_hz(
        telemetry
            .map(|t| t.display_refresh_hz)
            .or(Some(DEFAULT_DISPLAY_REFRESH_HZ)),
    );
    let display_hz_text = format_hz_readout(display_hz);
    let base_cap_label = format_base_frame_cap_label(pacing.base_cap, strings);
    let sync_label = present_sync_mode_label(pacing.present_sync_mode, strings);
    let frame_pacing_subtitle = format!("{display_hz_text} · {base_cap_label} · {sync_label}");
    let frame_pacing_expanded = view_state.is_section_expanded("display.frame_pacing")
        || view_state.highlighted_item_id.as_deref().is_some_and(|id| {
            id == "display.frame_pacing" || id.starts_with("display.frame_pacing.")
        });

    // 实时解析当前生效上限读数（优先消费实时遥测，缺失时由配置与探测刷新率推算）。
    let effective_cap_text = if let Some(t) = telemetry {
        if t.throttle_state == RenderThrottleState::Suspended {
            strings.frame_pacing_suspended.to_owned()
        } else if let Some(cap) = t.effective_cap_hz {
            format_hz_readout(cap)
        } else {
            strings.frame_pacing_cap_unlimited.to_owned()
        }
    } else {
        let raw_base = match pacing.base_cap {
            FrameRateCap::MatchDisplay => Some(display_hz),
            FrameRateCap::Fixed(fps) => Some(fps as f32),
            FrameRateCap::Unlimited => None,
        };
        let clamped = if pacing.present_sync_mode == PresentSyncMode::StrictVSync {
            Some(raw_base.map_or(display_hz, |v| v.min(display_hz)))
        } else {
            raw_base
        };
        clamped.map_or_else(
            || strings.frame_pacing_cap_unlimited.to_owned(),
            format_hz_readout,
        )
    };
    let boost_status = if telemetry.is_some_and(|t| t.interactive_boost_active) {
        strings.frame_pacing_boost_active
    } else {
        strings.frame_pacing_boost_standby
    };
    let mut telemetry_parts = vec![
        format!(
            "{}: {display_hz_text}",
            strings.frame_pacing_display_refresh_label
        ),
        format!(
            "{}: {effective_cap_text}",
            strings.frame_pacing_effective_cap_label
        ),
    ];
    if let Some(t) = telemetry {
        if let Some(actual_mode) = t.actual_present_mode {
            telemetry_parts.push(format!(
                "{}: {}",
                strings.frame_pacing_actual_present_label,
                actual_present_mode_name(actual_mode)
            ));
        }
        if t.measured_present_fps > 0.0 && t.measured_present_fps.is_finite() {
            telemetry_parts.push(format!(
                "{}: {:.1} FPS",
                strings.frame_pacing_measured_fps_label, t.measured_present_fps
            ));
        }
    }
    telemetry_parts.push(boost_status.to_owned());
    let telemetry_summary = telemetry_parts.join(" · ");

    page.custom_block(mix_key(mod_key, 0x50), |col| {
        col.unscoped(|ui| {
            ui.settings_expander_with_icon_slot(
                SETTINGS_EXPANDER_FRAME_PACING_KEY,
                SettingsIconSlot::fluent(FluentIcon::Pulse),
                strings.frame_pacing_label,
                frame_pacing_subtitle,
                frame_pacing_expanded,
                |card| {
                    // 子行 1：显示器探测与实时遥测透明状态摘要。
                    card.custom_row_highlighted(
                        mix_key(mod_key, 0x201),
                        hl("display.frame_pacing"),
                        |row| {
                            row.col_stretch(mix_key(mod_key, 0x2010), 4.0, |inner| {
                                inner.text_primary(
                                    mix_key(mod_key, 0x2011),
                                    strings.frame_pacing_telemetry_label,
                                    typography::font_size::BODY,
                                    typography::weight::REGULAR,
                                );
                                inner.text_muted_wrap(
                                    mix_key(mod_key, 0x2012),
                                    telemetry_summary,
                                    TextStyle::sized(typography::font_size::CAPTION),
                                );
                            });
                        },
                    );

                    // 子行 2：常规与动画帧率上限（Base Cap）。
                    card.row_highlighted(
                        mix_key(mod_key, 0x202),
                        strings.frame_pacing_base_cap_label,
                        strings.frame_pacing_base_cap_description,
                        hl("display.frame_pacing.base_cap"),
                        |right, _| {
                            let mut options: Vec<String> = BASE_FRAME_RATE_CAP_PRESETS
                                .iter()
                                .map(|&cap| format_base_frame_cap_label(cap, strings))
                                .collect();
                            let selected = if let Some(idx) = exact_base_cap_index(pacing.base_cap)
                            {
                                idx
                            } else {
                                options.push(format!(
                                    "{} ({})",
                                    strings.outline_preset_custom,
                                    format_base_frame_cap_label(pacing.base_cap, strings)
                                ));
                                options.len() - 1
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            right.unscoped(|u| {
                                u.select_action(
                                    SETTINGS_SELECT_BASE_FRAME_CAP_KEY,
                                    desc,
                                    move |idx| {
                                        let mut next = pacing;
                                        next.base_cap = BASE_FRAME_RATE_CAP_PRESETS
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(pacing.base_cap);
                                        SettingsEvent::FramePacingChanged(next)
                                    },
                                );
                            });
                        },
                    );

                    // 子行 3：主动交互低延迟开关（Low-Latency Interaction Boost）。
                    card.row_highlighted(
                        mix_key(mod_key, 0x203),
                        strings.frame_pacing_low_latency_label,
                        strings.frame_pacing_low_latency_description,
                        hl("display.frame_pacing.low_latency_interaction"),
                        |right, _| {
                            let mut next = pacing;
                            next.low_latency_interaction = !pacing.low_latency_interaction;
                            right.unscoped(|u| {
                                u.bind_action(
                                    SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY,
                                    SettingsEvent::FramePacingChanged(next),
                                );
                                u.switch(
                                    SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY,
                                    SwitchDesc::labeled("", pacing.low_latency_interaction)
                                        .with_state_labels(strings.toggle_on, strings.toggle_off),
                                );
                            });
                        },
                    );

                    // 子行 4：主动交互频率上限（Interactive Cap；关闭低延迟开关时自动禁用）。
                    card.row_highlighted(
                        mix_key(mod_key, 0x204),
                        strings.frame_pacing_interactive_cap_label,
                        strings.frame_pacing_interactive_cap_description,
                        hl("display.frame_pacing.interactive_cap"),
                        |right, _| {
                            let mut options: Vec<String> = INTERACTIVE_FRAME_RATE_CAP_PRESETS
                                .iter()
                                .map(|&cap| format_interactive_frame_cap_label(cap, strings))
                                .collect();
                            let selected = if let Some(idx) =
                                exact_interactive_cap_index(pacing.interactive_cap)
                            {
                                idx
                            } else {
                                options.push(format!(
                                    "{} ({})",
                                    strings.outline_preset_custom,
                                    format_interactive_frame_cap_label(
                                        pacing.interactive_cap,
                                        strings
                                    )
                                ));
                                options.len() - 1
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            right.unscoped(|u| {
                                if pacing.low_latency_interaction {
                                    u.select_action(
                                        SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY,
                                        desc,
                                        move |idx| {
                                            let mut next = pacing;
                                            next.interactive_cap =
                                                INTERACTIVE_FRAME_RATE_CAP_PRESETS
                                                    .get(idx)
                                                    .copied()
                                                    .unwrap_or(pacing.interactive_cap);
                                            SettingsEvent::FramePacingChanged(next)
                                        },
                                    );
                                } else {
                                    for idx in 0..desc.options.len() {
                                        desc = desc.with_disabled_option_reason(
                                            idx,
                                            strings.frame_pacing_interactive_cap_disabled_reason,
                                        );
                                    }
                                    u.add(
                                        SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY,
                                        DisabledAwareWidget {
                                            inner: desc,
                                            disabled: true,
                                        },
                                    );
                                    u.tooltip_for(
                                        SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY,
                                        TooltipDesc::labeled(
                                            Rect::ZERO,
                                            Rect::ZERO,
                                            strings.frame_pacing_interactive_cap_disabled_reason,
                                        ),
                                    );
                                }
                            });
                        },
                    );

                    // 子行 5：呈现同步模式（PresentSyncMode）。
                    card.row_highlighted(
                        mix_key(mod_key, 0x205),
                        strings.frame_pacing_present_sync_label,
                        strings.frame_pacing_present_sync_description,
                        hl("display.frame_pacing.present_sync"),
                        |right, _| {
                            let options: Vec<String> = PRESENT_SYNC_MODE_PRESETS
                                .iter()
                                .map(|&mode| present_sync_mode_label(mode, strings).to_owned())
                                .collect();
                            let selected = PRESENT_SYNC_MODE_PRESETS
                                .iter()
                                .position(|&mode| mode == pacing.present_sync_mode)
                                .unwrap_or(0);
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let immediate_unsupported = config.supports_immediate_present
                                == Some(false)
                                || telemetry.is_some_and(|t| {
                                    t.present_sync_mode == PresentSyncMode::LowLatencyTearing
                                        && t.actual_present_mode
                                            .is_some_and(|mode| mode != PresentMode::Immediate)
                                });
                            if immediate_unsupported
                                && let Some(tearing_idx) = PRESENT_SYNC_MODE_PRESETS
                                    .iter()
                                    .position(|&mode| mode == PresentSyncMode::LowLatencyTearing)
                            {
                                desc = desc.with_disabled_option_reason(
                                    tearing_idx,
                                    strings.frame_pacing_immediate_unsupported_reason,
                                );
                            }
                            right.unscoped(|u| {
                                u.select_action(
                                    SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY,
                                    desc,
                                    move |idx| {
                                        let mut next = pacing;
                                        next.present_sync_mode = PRESENT_SYNC_MODE_PRESETS
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(PresentSyncMode::Auto);
                                        SettingsEvent::FramePacingChanged(next)
                                    },
                                );
                            });
                        },
                    );

                    // 条件提示：StrictVSync 下透明告知有效帧率受当前显示器刷新率硬件钳制。
                    if pacing.present_sync_mode == PresentSyncMode::StrictVSync {
                        let strict_notice = format!(
                            "{}{display_hz_text}{}",
                            strings.frame_pacing_strict_vsync_notice_prefix,
                            strings.frame_pacing_strict_vsync_notice_suffix
                        );
                        card.custom_row_highlighted(
                            mix_key(mod_key, 0x206),
                            hl("display.frame_pacing.present_sync"),
                            |row| {
                                row.unscoped(|u| {
                                    u.add(
                                        mix_key(mod_key, 0x2061),
                                        AlertDesc::new(
                                            Rect::ZERO,
                                            Severity::Info,
                                            strict_notice.as_str(),
                                        )
                                        .copyable(false),
                                    );
                                });
                            },
                        );
                    }

                    // 子行 6：后台失焦降帧策略（Unfocused Idle FPS）。
                    card.row_highlighted(
                        mix_key(mod_key, 0x207),
                        strings.frame_pacing_unfocused_idle_label,
                        strings.frame_pacing_unfocused_idle_description,
                        hl("display.frame_pacing.unfocused_idle"),
                        |right, _| {
                            let mut options: Vec<String> = UNFOCUSED_IDLE_FPS_PRESETS
                                .iter()
                                .map(|&fps| format_unfocused_idle_label(fps, strings))
                                .collect();
                            let selected = if let Some(idx) =
                                exact_unfocused_idle_index(pacing.unfocused_idle_fps)
                            {
                                idx
                            } else {
                                options.push(format!(
                                    "{} ({})",
                                    strings.outline_preset_custom,
                                    format_unfocused_idle_label(pacing.unfocused_idle_fps, strings)
                                ));
                                options.len() - 1
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            right.unscoped(|u| {
                                u.select_action(
                                    SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY,
                                    desc,
                                    move |idx| {
                                        let mut next = pacing;
                                        next.unfocused_idle_fps = UNFOCUSED_IDLE_FPS_PRESETS
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(pacing.unfocused_idle_fps);
                                        SettingsEvent::FramePacingChanged(next)
                                    },
                                );
                            });
                        },
                    );
                },
            );
        });
    });

    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Display),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Display),
        store,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_preset_helpers_return_none_for_custom_values() {
        assert_eq!(exact_base_cap_index(FrameRateCap::Fixed(137)), None);
        assert_eq!(
            exact_interactive_cap_index(InteractiveFrameRateCap::FollowInputWithCap(165)),
            None
        );
        assert_eq!(exact_unfocused_idle_index(Some(17)), None);
        assert_eq!(exact_f32_preset_index(&UI_SCALE_DROPDOWN_PRESETS, 1.33), None);
    }
}
