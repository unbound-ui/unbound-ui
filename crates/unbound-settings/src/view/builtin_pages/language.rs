//! 语言与区域内置模块（BCP-47 显示语言与日期时间四维格式配置）。

use unbound_app::i18n::Locale;
use unbound_app::mix_key;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::SettingsStore;
use unbound_text::TextStyle;
use unbound_theme::{
    DateFormatPreference, DateTimeFormatSettings, DateTimeRegionPolicy, ResolvedDateTimeFormat,
    SecondsOverride, TimeClockPreference, TimeSecondsPreference, typography,
};
use unbound_widgets::SelectDesc;

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::{BuiltinSettingsModule, SettingsRegistry};
use crate::state::store_date_time_format_settings;

use super::super::keys::*;
use super::super::{SettingsExtensionSlot, SettingsRenderHooks, SettingsViewConfig};

/// 返回日期格式预设对应的本地化标签。
const fn date_format_label(pref: DateFormatPreference, strings: &SettingsStrings) -> &'static str {
    match pref {
        DateFormatPreference::System => strings.date_format_system,
        DateFormatPreference::Iso8601 => strings.date_format_iso8601,
        DateFormatPreference::YmdSlash => strings.date_format_ymd_slash,
        DateFormatPreference::YmdDot => strings.date_format_ymd_dot,
        DateFormatPreference::MdySlash => strings.date_format_mdy_slash,
        DateFormatPreference::DmySlash => strings.date_format_dmy_slash,
        DateFormatPreference::DmyDot => strings.date_format_dmy_dot,
        DateFormatPreference::DmyDash => strings.date_format_dmy_dash,
        DateFormatPreference::LocalizedShort => strings.date_format_localized_short,
        DateFormatPreference::LocalizedMedium => strings.date_format_localized_medium,
        DateFormatPreference::LocalizedLong => strings.date_format_localized_long,
    }
}

/// 构造日期时间实时预览卡的来源摘要副标题（展示当前生效策略与底层区域标签/短日期模式）。
fn format_date_time_preview_source(
    resolved: &ResolvedDateTimeFormat,
    strings: &SettingsStrings,
) -> String {
    match resolved.settings().region_policy {
        DateTimeRegionPolicy::FollowSystem => {
            let snap = resolved.system_snapshot();
            let tag = if snap.locale_tag.trim().is_empty() {
                resolved.effective_locale().tag()
            } else {
                snap.locale_tag.trim()
            };
            if let Some(pat) = snap
                .short_date_pattern
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                format!(
                    "{} ({tag} · {pat})",
                    strings.date_time_preview_source_system
                )
            } else {
                format!("{} ({tag})", strings.date_time_preview_source_system)
            }
        }
        DateTimeRegionPolicy::FollowAppLanguage => {
            format!(
                "{} ({})",
                strings.date_time_preview_source_app,
                resolved.effective_locale().tag()
            )
        }
    }
}

/// 渲染「语言与区域（Language）」内置模块：顶节「显示语言」+「日期与时间格式」分节（实时预览 + 四维配置卡）。
#[expect(clippy::too_many_arguments)]
pub(super) fn render_language_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0x1a19_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);

    // 顶节：显示语言卡组（L3 单色 Globe 图标，静态承载卡）。
    page.card_group(mix_key(mod_key, 0x10), |group| {
        let locales = registry.locales();
        let options: Vec<String> = locales
            .iter()
            .map(|opt| {
                if opt
                    .tag
                    .eq_ignore_ascii_case(unbound_app::i18n::AUTO_LOCALE_TAG)
                {
                    strings.language_follow_system.to_owned()
                } else {
                    format!("{} ({})", opt.native_name, opt.tag)
                }
            })
            .collect();
        let selected = locales
            .iter()
            .position(|opt| {
                opt.tag
                    .eq_ignore_ascii_case(&store.builtin().language.locale)
            })
            .unwrap_or(0);
        let tags: Vec<String> = locales.iter().map(|opt| opt.tag.clone()).collect();
        group.card_highlighted(
            mix_key(mod_key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Globe),
            strings.display_language_label,
            "",
            hl("language.locale"),
            |right, _| {
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                right.unscoped(|ui| {
                    ui.select_action(SETTINGS_SELECT_LOCALE_KEY, desc, move |idx| {
                        let tag = tags
                            .get(idx)
                            .cloned()
                            .unwrap_or_else(|| crate::state::DEFAULT_LOCALE_TAG.to_owned());
                        SettingsEvent::LocaleChanged(tag)
                    });
                });
            },
        );
    });

    // 第二节：日期与时间格式（顶部 L4 无图标实时预览摘要卡 + 下方 4 张 L3 单色静态承载卡）。
    let app_locale = if store
        .builtin()
        .language
        .locale
        .eq_ignore_ascii_case(unbound_app::i18n::AUTO_LOCALE_TAG)
    {
        config.locale
    } else {
        Locale::resolve_tag_or_system(&store.builtin().language.locale)
    };
    let system_snapshot = if let Some(snapshot) = config.system_date_time_format.clone() {
        snapshot
    } else if unbound_app::is_global_date_time_format_initialized() {
        unbound_app::global_date_time_format()
            .system_snapshot()
            .clone()
    } else {
        unbound_app::probe_system_date_time_format()
    };
    let dt_settings = store_date_time_format_settings(store);
    let resolved =
        ResolvedDateTimeFormat::resolve(dt_settings, app_locale, system_snapshot.clone());
    let formatter = resolved.formatter();
    let preview_parts = config
        .preview_date_time
        .unwrap_or_else(unbound_app::current_local_date_time);
    let formatted_date = formatter.format_date(preview_parts.date);
    let formatted_time =
        formatter.format_time(preview_parts.time, SecondsOverride::FollowPreference);
    let formatted_full =
        formatter.format_date_time(preview_parts, SecondsOverride::FollowPreference);
    let source_summary = format_date_time_preview_source(&resolved, strings);

    page.section(
        mix_key(mod_key, 0x20),
        strings.date_time_section_title,
        |sec| {
            // 顶部 L4 无图标实时预览摘要卡（严格遵守 ui-design L2（win11-settings-design），无空白图标缩进）。
            sec.full_width_card(
                mix_key(mod_key, 0x200),
                SettingsIconSlot::ExplicitlyIconless,
                strings.date_time_preview_title,
                source_summary,
                |body, body_key| {
                    body.col_stretch(mix_key(body_key, 0x01), 4.0, |rows| {
                        rows.text_primary_wrap(
                            mix_key(body_key, 0x02),
                            format!("{}: {formatted_full}", strings.date_time_preview_full_label),
                            TextStyle::sized(typography::font_size::BODY),
                        );
                        rows.text_muted_wrap(
                            mix_key(body_key, 0x03),
                            format!(
                                "{}: {formatted_date}  ·  {}: {formatted_time}",
                                strings.date_time_preview_date_label,
                                strings.date_time_preview_time_label,
                            ),
                            TextStyle::sized(typography::font_size::CAPTION),
                        );
                    });
                },
            );

            // 1. 区域格式策略（跟随系统 / 跟随应用语言）。
            let region_options = vec![
                strings.date_time_region_follow_system.to_owned(),
                strings.date_time_region_follow_app.to_owned(),
            ];
            let region_selected = dt_settings.region_policy.index();
            sec.card_highlighted(
                mix_key(mod_key, 0x201),
                SettingsIconSlot::fluent(FluentIcon::Globe),
                strings.date_time_region_policy_label,
                strings.date_time_region_policy_description,
                hl("language.date_time.region_policy"),
                |right, _| {
                    let mut desc = SelectDesc::new(Rect::ZERO, region_options);
                    desc.initial_selection = Some(region_selected);
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_DATE_TIME_REGION_KEY, desc, move |idx| {
                            let mut next = dt_settings;
                            next.region_policy = DateTimeRegionPolicy::from_index(idx);
                            SettingsEvent::DateTimeFormatChanged(next)
                        });
                    });
                },
            );

            // 2. 日期格式（11 个预设，每个下拉项附当前生效区域下与顶部预览一致的示例）。
            let date_options: Vec<String> = DateFormatPreference::ALL
                .into_iter()
                .map(|pref| {
                    let candidate = DateTimeFormatSettings {
                        date_format: pref,
                        ..dt_settings
                    };
                    let sample = ResolvedDateTimeFormat::resolve(
                        candidate,
                        app_locale,
                        system_snapshot.clone(),
                    )
                    .formatter()
                    .format_date(preview_parts.date);
                    format!("{} ({sample})", date_format_label(pref, strings))
                })
                .collect();
            let date_selected = dt_settings.date_format.index();
            sec.card_highlighted(
                mix_key(mod_key, 0x202),
                SettingsIconSlot::fluent(FluentIcon::Calendar),
                strings.date_time_date_format_label,
                strings.date_time_date_format_description,
                hl("language.date_time.date_format"),
                |right, _| {
                    let mut desc = SelectDesc::new(Rect::ZERO, date_options);
                    desc.initial_selection = Some(date_selected);
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_DATE_FORMAT_KEY, desc, move |idx| {
                            let mut next = dt_settings;
                            next.date_format = DateFormatPreference::from_index(idx);
                            SettingsEvent::DateTimeFormatChanged(next)
                        });
                    });
                },
            );

            // 3. 时间制式（跟随系统 / 24 小时制 / 12 小时制，附与顶部预览一致的示例）。
            let clock_options: Vec<String> = TimeClockPreference::ALL
                .into_iter()
                .map(|pref| {
                    let label = match pref {
                        TimeClockPreference::System => strings.clock_format_system,
                        TimeClockPreference::Hour24 => strings.clock_format_24h,
                        TimeClockPreference::Hour12 => strings.clock_format_12h,
                    };
                    let candidate = DateTimeFormatSettings {
                        clock_format: pref,
                        ..dt_settings
                    };
                    let sample = ResolvedDateTimeFormat::resolve(
                        candidate,
                        app_locale,
                        system_snapshot.clone(),
                    )
                    .formatter()
                    .format_time(preview_parts.time, SecondsOverride::ForceHide);
                    format!("{label} ({sample})")
                })
                .collect();
            let clock_selected = dt_settings.clock_format.index();
            sec.card_highlighted(
                mix_key(mod_key, 0x203),
                SettingsIconSlot::fluent(FluentIcon::Clock),
                strings.date_time_clock_format_label,
                strings.date_time_clock_format_description,
                hl("language.date_time.clock_format"),
                |right, _| {
                    let mut desc = SelectDesc::new(Rect::ZERO, clock_options);
                    desc.initial_selection = Some(clock_selected);
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_CLOCK_FORMAT_KEY, desc, move |idx| {
                            let mut next = dt_settings;
                            next.clock_format = TimeClockPreference::from_index(idx);
                            SettingsEvent::DateTimeFormatChanged(next)
                        });
                    });
                },
            );

            // 4. 秒数显示（跟随系统 / 显示秒数 / 隐藏秒数；「跟随系统」直接标注解析后的显隐状态，避免误显示无秒数时刻）。
            let seconds_options: Vec<String> = TimeSecondsPreference::ALL
                .into_iter()
                .map(|pref| {
                    let label = match pref {
                        TimeSecondsPreference::System => strings.seconds_display_system,
                        TimeSecondsPreference::Show => strings.seconds_display_show,
                        TimeSecondsPreference::Hide => strings.seconds_display_hide,
                    };
                    let candidate = DateTimeFormatSettings {
                        seconds_display: pref,
                        ..dt_settings
                    };
                    let resolved_candidate = ResolvedDateTimeFormat::resolve(
                        candidate,
                        app_locale,
                        system_snapshot.clone(),
                    );
                    match pref {
                        TimeSecondsPreference::System => {
                            let state_label = if resolved_candidate.show_seconds() {
                                strings.seconds_display_show
                            } else {
                                strings.seconds_display_hide
                            };
                            format!("{label} ({state_label})")
                        }
                        TimeSecondsPreference::Show | TimeSecondsPreference::Hide => {
                            let sample = resolved_candidate
                                .formatter()
                                .format_time(preview_parts.time, SecondsOverride::FollowPreference);
                            format!("{label} ({sample})")
                        }
                    }
                })
                .collect();
            let seconds_selected = dt_settings.seconds_display.index();
            sec.card_highlighted(
                mix_key(mod_key, 0x204),
                SettingsIconSlot::fluent(FluentIcon::History),
                strings.date_time_seconds_display_label,
                strings.date_time_seconds_display_description,
                hl("language.date_time.seconds_display"),
                |right, _| {
                    let mut desc = SelectDesc::new(Rect::ZERO, seconds_options);
                    desc.initial_selection = Some(seconds_selected);
                    right.unscoped(|ui| {
                        ui.select_action(SETTINGS_SELECT_SECONDS_DISPLAY_KEY, desc, move |idx| {
                            let mut next = dt_settings;
                            next.seconds_display = TimeSecondsPreference::from_index(idx);
                            SettingsEvent::DateTimeFormatChanged(next)
                        });
                    });
                },
            );
        },
    );

    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Language),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Language),
        store,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_format_labels_are_non_empty() {
        let strings = &SettingsStrings::EN;
        for pref in DateFormatPreference::ALL {
            assert!(!date_format_label(pref, strings).is_empty());
        }
    }
}
