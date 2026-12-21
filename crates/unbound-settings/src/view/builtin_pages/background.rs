//! 个性化背景内置模块（跟随桌面材质、单图、纯色、幻灯片、动态视频与页面背景模式）。

use unbound_app::mix_key;
use unbound_app::settings::{SettingsExpanderBody, SettingsIconSlot, SettingsPage};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::SettingsStore;
use unbound_theme::{
    BackgroundFit, BackgroundMode, PageBackgroundMode, ThemeKind, WIN11_SOLID_BACKGROUND_PALETTE,
    typography,
};
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonVariant, PathPickerDesc, SelectDesc, SliderDesc, SwitchDesc,
    TextInputDesc,
};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;
use crate::state::{
    BackdropPreference, store_backdrop_preference, store_background_settings,
    store_effective_backdrop_strength, store_effective_theme_kind, store_page_background_mode,
};

use super::super::keys::*;
use super::super::overlays::HexColorSwatchWidget;
use super::super::{SettingsExtensionSlot, SettingsRenderHooks, SettingsViewConfig};
use super::render_settings_preview_card;

/// 返回「个性化设置背景」复合折叠卡头部的实时动态摘要。
fn format_background_style_summary(store: &SettingsStore, strings: &SettingsStrings) -> String {
    let bg = store_background_settings(store);
    match bg.mode {
        BackgroundMode::FollowDesktop => match store_backdrop_preference(store) {
            BackdropPreference::None | BackdropPreference::Transparent => {
                strings.backdrop_none.to_owned()
            }
            kind => {
                let material_name = match kind {
                    BackdropPreference::Mica | BackdropPreference::System => strings.backdrop_mica,
                    BackdropPreference::Tabbed => strings.backdrop_tabbed,
                    BackdropPreference::Acrylic => strings.backdrop_acrylic,
                    BackdropPreference::None | BackdropPreference::Transparent => {
                        strings.backdrop_none
                    }
                };
                let strength_pct = (store_effective_backdrop_strength(store) * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u32;
                format!("{material_name} · {strength_pct}%")
            }
        },
        BackgroundMode::Picture => bg
            .picture_path
            .as_deref()
            .filter(|p| !p.is_empty())
            .and_then(|p| p.rsplit(['/', '\\']).next())
            .filter(|name| !name.is_empty())
            .unwrap_or(strings.background_no_picture_selected)
            .to_owned(),
        BackgroundMode::SolidColor => format_hex_rgb(bg.solid_color),
        BackgroundMode::Slideshow => {
            if let Some(folder_name) = bg
                .slideshow_folder
                .as_deref()
                .filter(|p| !p.is_empty())
                .and_then(|p| p.rsplit(['/', '\\']).next())
                .filter(|name| !name.is_empty())
            {
                folder_name.to_owned()
            } else {
                SLIDESHOW_INTERVAL_PRESETS
                    .iter()
                    .find(|(secs, _)| *secs == bg.slideshow_interval_secs)
                    .map_or(strings.background_no_album_folder_selected, |(_, label)| {
                        *label
                    })
                    .to_owned()
            }
        }
        BackgroundMode::Video => bg
            .video_path
            .as_deref()
            .filter(|p| !p.is_empty())
            .and_then(|p| p.rsplit(['/', '\\']).next())
            .filter(|name| !name.is_empty())
            .unwrap_or(strings.background_no_video_selected)
            .to_owned(),
    }
}

pub(super) fn render_background_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0xbac4_0000);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    if config.show_preview_card {
        page.custom_block(mix_key(mod_key, 0x04), |col| {
            render_settings_preview_card(col, mod_key, config, store);
        });
    }

    let background_style_expanded = view_state
        .is_section_expanded(BuiltinExpander::BackgroundStyle.section_id())
        || view_state.highlighted_item_id.as_deref().is_some_and(|id| {
            matches!(
                id,
                "background.mode"
                    | "appearance.backdrop"
                    | "appearance.backdrop_strength"
                    | "background.picture"
                    | "background.solid_color"
                    | "background.slideshow"
                    | "background.video"
                    | "background.fit"
                    | "background.blur"
                    | "background.opacity"
                    | "background.scrim"
            )
        });
    let background_style_summary = format_background_style_summary(store, strings);

    page.card_group(mix_key(mod_key, 0x0F), |group| {
        // 复合折叠卡：头卡内置背景模式下拉框与动态摘要，展开体内收拢全部对应细项。
        group.custom_row(mix_key(mod_key, 0x11), |col| {
            col.unscoped(|ui| {
                ui.settings_expander_with_header_control_and_icon_slot(
                    BuiltinExpander::BackgroundStyle.action_key(),
                    SettingsIconSlot::fluent(FluentIcon::Image),
                    strings.background_mode_label,
                    background_style_summary,
                    background_style_expanded,
                    |header_right| {
                        let options = vec![
                            strings.background_follow_desktop.to_owned(),
                            strings.background_picture.to_owned(),
                            strings.background_solid_color.to_owned(),
                            strings.background_slideshow.to_owned(),
                            strings.background_video.to_owned(),
                        ];
                        let selected = match store_background_settings(store).mode {
                            BackgroundMode::FollowDesktop => 0,
                            BackgroundMode::Picture => 1,
                            BackgroundMode::SolidColor => 2,
                            BackgroundMode::Slideshow => 3,
                            BackgroundMode::Video => 4,
                        };
                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                        desc.initial_selection = Some(selected);
                        let base_bg = store_background_settings(store);
                        header_right.unscoped(|u| {
                            u.select_action(SETTINGS_SELECT_BG_MODE_KEY, desc, move |idx| {
                                let mut next_bg = base_bg.clone();
                                next_bg.mode = match idx {
                                    1 => BackgroundMode::Picture,
                                    2 => BackgroundMode::SolidColor,
                                    3 => BackgroundMode::Slideshow,
                                    4 => BackgroundMode::Video,
                                    _ => BackgroundMode::FollowDesktop,
                                };
                                SettingsEvent::BackgroundChanged(next_bg)
                            });
                        });
                    },
                    |card| match store_background_settings(store).mode {
                        BackgroundMode::FollowDesktop => {
                            card.row_highlighted(
                                mix_key(mod_key, 0x20),
                                strings.backdrop_label,
                                strings.backdrop_description,
                                hl("appearance.backdrop"),
                                |right, _| {
                                    let options = vec![
                                        strings.backdrop_mica.to_owned(),
                                        strings.backdrop_tabbed.to_owned(),
                                        strings.backdrop_acrylic.to_owned(),
                                        strings.backdrop_none.to_owned(),
                                    ];
                                    let selected = match store_backdrop_preference(store) {
                                        BackdropPreference::Mica | BackdropPreference::System => 0,
                                        BackdropPreference::Tabbed => 1,
                                        BackdropPreference::Acrylic => 2,
                                        BackdropPreference::None
                                        | BackdropPreference::Transparent => 3,
                                    };
                                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                                    desc.initial_selection = Some(selected);
                                    let effective_theme =
                                        store_effective_theme_kind(store, config.system_dark);
                                    let backdrop_disabled_reason =
                                        if !config.supports_window_backdrop {
                                            Some(strings.backdrop_disabled_unsupported_platform)
                                        } else if effective_theme == ThemeKind::HighContrast {
                                            Some(strings.backdrop_disabled_high_contrast)
                                        } else if !config.system_transparency_enabled {
                                            Some(strings.backdrop_disabled_transparency_off)
                                        } else {
                                            None
                                        };
                                    if let Some(reason) = backdrop_disabled_reason {
                                        // 仅禁用依赖透明/DWM 的云母、标签云母与亚克力，保留「无」始终可选。
                                        for idx in 0..3 {
                                            desc = desc.with_disabled_option_reason(idx, reason);
                                        }
                                    }
                                    right.unscoped(|u| {
                                        u.select_action(
                                            SETTINGS_SELECT_BACKDROP_KEY,
                                            desc,
                                            |idx| {
                                                let kind = match idx {
                                                    1 => BackdropPreference::Tabbed,
                                                    2 => BackdropPreference::Acrylic,
                                                    3 => BackdropPreference::None,
                                                    _ => BackdropPreference::Mica,
                                                };
                                                SettingsEvent::BackdropChanged(kind)
                                            },
                                        );
                                    });
                                },
                            );

                            let effective_theme =
                                store_effective_theme_kind(store, config.system_dark);
                            if store_backdrop_preference(store) != BackdropPreference::None
                                && effective_theme != ThemeKind::HighContrast
                            {
                                let strength = store_effective_backdrop_strength(store);
                                let strength_pct =
                                    (strength * 100.0).round().clamp(0.0, 100.0) as u32;
                                card.row_highlighted(
                                    mix_key(mod_key, 0x21),
                                    strings.backdrop_strength_label,
                                    strings.backdrop_strength_description,
                                    hl("appearance.backdrop_strength"),
                                    |right, _| {
                                        right.text_muted(
                                            mix_key(mod_key, 0x22),
                                            format!("{strength_pct}%"),
                                            typography::font_size::BODY,
                                        );
                                        right.unscoped(|u| {
                                            let slider =
                                                SliderDesc::new(Rect::ZERO, "", strength, 0.0, 1.0)
                                                    .with_step(0.01);
                                            u.slider(SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY, slider);
                                        });
                                    },
                                );
                            }
                        }
                        BackgroundMode::Picture => {
                            let effective_pic =
                                if !view_state.background_picture_path_input.is_empty() {
                                    view_state.background_picture_path_input.clone()
                                } else {
                                    store_background_settings(store)
                                        .picture_path
                                        .clone()
                                        .unwrap_or_default()
                                };
                            let picker_desc = PathPickerDesc::file(effective_pic)
                                .with_placeholder(strings.background_no_picture_selected)
                                .with_browse_tooltip(strings.background_browse_picture)
                                .with_allow_empty(true);
                            render_background_path_picker_row(
                                card,
                                mix_key(mod_key, 0x30),
                                strings.background_picture,
                                SETTINGS_BG_PICTURE_PICKER_KEY,
                                picker_desc,
                                SettingsEvent::BrowsePictureRequested,
                                hl("background.picture"),
                            );

                            if !store_background_settings(store).recent_pictures.is_empty() {
                                card.custom_row(mix_key(mod_key, 0x31), |inner| {
                                    inner.row_wrap(mix_key(mod_key, 0x310), 6.0, |wrap| {
                                        for (idx, path) in store_background_settings(store)
                                            .recent_pictures
                                            .iter()
                                            .enumerate()
                                        {
                                            let selected = store_background_settings(store)
                                                .picture_path
                                                .as_deref()
                                                == Some(path.as_str());
                                            let k = encode_action_key(
                                                KIND_BG_RECENT_PICTURE,
                                                idx as u32,
                                            );
                                            let short_name = path
                                                .rsplit(['/', '\\'])
                                                .next()
                                                .unwrap_or(path.as_str());
                                            let mut next_bg = store_background_settings(store);
                                            next_bg.mode = BackgroundMode::Picture;
                                            next_bg.picture_path = Some(path.clone());
                                            next_bg.push_recent_picture(path.clone());
                                            wrap.unscoped(|u| {
                                                u.button_action(
                                                    k,
                                                    segment_button(short_name, selected),
                                                    SettingsEvent::BackgroundChanged(next_bg),
                                                );
                                            });
                                        }
                                    });
                                });
                            }

                            render_fit_row(
                                card,
                                mix_key(mod_key, 0x32),
                                store,
                                strings,
                                hl("background.fit"),
                            );
                            render_blur_row(
                                card,
                                mix_key(mod_key, 0x35),
                                store,
                                strings,
                                hl("background.blur"),
                            );
                            render_opacity_row(
                                card,
                                mix_key(mod_key, 0x33),
                                store,
                                strings,
                                hl("background.opacity"),
                            );
                            render_scrim_row(
                                card,
                                mix_key(mod_key, 0x34),
                                store,
                                strings,
                                hl("background.scrim"),
                            );
                        }
                        BackgroundMode::SolidColor => {
                            // 24 色 Win11 纯色背景色板（响应式流式换行，窄屏自动折列、宽屏自然展开）。
                            card.custom_row_highlighted(
                                mix_key(mod_key, 0x40),
                                hl("background.solid_color"),
                                |inner| {
                                    inner.row_wrap(mix_key(mod_key, 0x400), 6.0, |wrap| {
                                        for (idx, &rgb) in
                                            WIN11_SOLID_BACKGROUND_PALETTE.iter().enumerate()
                                        {
                                            let selected =
                                                store_background_settings(store).solid_color == rgb;
                                            let k = encode_action_key(
                                                KIND_BG_SOLID_PALETTE,
                                                idx as u32,
                                            );
                                            let mut next_bg = store_background_settings(store);
                                            next_bg.mode = BackgroundMode::SolidColor;
                                            next_bg.solid_color = rgb;
                                            wrap.unscoped(|u| {
                                                u.bind_action(
                                                    k,
                                                    SettingsEvent::BackgroundChanged(next_bg),
                                                );
                                                u.add(
                                                    k,
                                                    HexColorSwatchWidget::new(
                                                        rgb,
                                                        32.0,
                                                        selected,
                                                        format_hex_rgb(rgb),
                                                    ),
                                                );
                                            });
                                        }
                                    });
                                },
                            );

                            card.row_highlighted(
                                mix_key(mod_key, 0x41),
                                strings.accent_custom,
                                format_hex_rgb(store_background_settings(store).solid_color),
                                hl("background.solid_color"),
                                |right, _| {
                                    right.unscoped(|u| {
                                        u.text_input(
                                            SETTINGS_BG_HEX_INPUT_KEY,
                                            TextInputDesc::new(Rect::ZERO).placeholder("#202020"),
                                        );
                                        let apply_key =
                                            encode_action_key(KIND_BG_SOLID_HEX_APPLY, 0);
                                        let apply_btn = ButtonDesc::label(strings.action_apply)
                                            .variant(ButtonVariant::Primary)
                                            .size(ButtonSize::Sm);
                                        if let Some(rgb) = parse_hex_rgb(&view_state.bg_hex_input) {
                                            let mut next_bg = store_background_settings(store);
                                            next_bg.mode = BackgroundMode::SolidColor;
                                            next_bg.solid_color = rgb;
                                            u.button_action(
                                                apply_key,
                                                apply_btn,
                                                SettingsEvent::BackgroundChanged(next_bg),
                                            );
                                        } else {
                                            u.button(apply_key, apply_btn);
                                        }
                                    });
                                },
                            );
                        }
                        BackgroundMode::Slideshow => {
                            let effective_folder =
                                if !view_state.background_slideshow_folder_input.is_empty() {
                                    view_state.background_slideshow_folder_input.clone()
                                } else {
                                    store_background_settings(store)
                                        .slideshow_folder
                                        .unwrap_or_default()
                                };
                            let picker_desc = PathPickerDesc::directory(effective_folder)
                                .with_placeholder(strings.background_no_album_folder_selected)
                                .with_browse_tooltip(strings.background_browse_folder)
                                .with_allow_empty(true);
                            render_background_path_picker_row(
                                card,
                                mix_key(mod_key, 0x50),
                                strings.background_slideshow,
                                SETTINGS_BG_SLIDESHOW_PICKER_KEY,
                                picker_desc,
                                SettingsEvent::BrowseSlideshowFolderRequested,
                                hl("background.slideshow"),
                            );

                            card.row_highlighted(
                                mix_key(mod_key, 0x51),
                                strings.background_slideshow_interval_label,
                                "",
                                hl("background.slideshow"),
                                |right, _| {
                                    let options: Vec<String> = SLIDESHOW_INTERVAL_PRESETS
                                        .iter()
                                        .map(|(_, label)| (*label).to_owned())
                                        .collect();
                                    let selected = SLIDESHOW_INTERVAL_PRESETS
                                        .iter()
                                        .position(|(secs, _)| {
                                            *secs
                                                == store_background_settings(store)
                                                    .slideshow_interval_secs
                                        })
                                        .unwrap_or(2);
                                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                                    desc.initial_selection = Some(selected);
                                    let base_bg = store_background_settings(store);
                                    right.unscoped(|u| {
                                        u.select_action(
                                            SETTINGS_SELECT_SLIDESHOW_INTERVAL_KEY,
                                            desc,
                                            move |idx| {
                                                let mut next_bg = base_bg.clone();
                                                if let Some(&(secs, _)) =
                                                    SLIDESHOW_INTERVAL_PRESETS.get(idx)
                                                {
                                                    next_bg.slideshow_interval_secs = secs;
                                                }
                                                SettingsEvent::BackgroundChanged(next_bg)
                                            },
                                        );
                                    });
                                },
                            );

                            card.row_highlighted(
                                mix_key(mod_key, 0x52),
                                strings.background_slideshow_shuffle_label,
                                "",
                                hl("background.slideshow"),
                                |right, _| {
                                    let k = encode_action_key(KIND_BG_SLIDESHOW_SHUFFLE, 0);
                                    let mut next_bg = store_background_settings(store);
                                    next_bg.slideshow_shuffle = !next_bg.slideshow_shuffle;
                                    right.unscoped(|u| {
                                        u.bind_action(k, SettingsEvent::BackgroundChanged(next_bg));
                                        u.switch(
                                            k,
                                            SwitchDesc::labeled(
                                                "",
                                                store_background_settings(store).slideshow_shuffle,
                                            )
                                            .with_state_labels(
                                                strings.toggle_on,
                                                strings.toggle_off,
                                            ),
                                        );
                                    });
                                },
                            );

                            render_fit_row(
                                card,
                                mix_key(mod_key, 0x53),
                                store,
                                strings,
                                hl("background.fit"),
                            );
                            render_blur_row(
                                card,
                                mix_key(mod_key, 0x54),
                                store,
                                strings,
                                hl("background.blur"),
                            );
                            render_opacity_row(
                                card,
                                mix_key(mod_key, 0x55),
                                store,
                                strings,
                                hl("background.opacity"),
                            );
                            render_scrim_row(
                                card,
                                mix_key(mod_key, 0x56),
                                store,
                                strings,
                                hl("background.scrim"),
                            );
                        }
                        BackgroundMode::Video => {
                            let effective_video =
                                if !view_state.background_video_path_input.is_empty() {
                                    view_state.background_video_path_input.clone()
                                } else {
                                    store_background_settings(store)
                                        .video_path
                                        .clone()
                                        .unwrap_or_default()
                                };
                            let picker_desc = PathPickerDesc::file(effective_video)
                                .with_placeholder(strings.background_no_video_selected)
                                .with_browse_tooltip(strings.background_browse_video)
                                .with_allow_empty(true);
                            render_background_path_picker_row(
                                card,
                                mix_key(mod_key, 0x60),
                                strings.background_video,
                                SETTINGS_BG_VIDEO_PICKER_KEY,
                                picker_desc,
                                SettingsEvent::BrowseVideoRequested,
                                hl("background.video"),
                            );
                            render_fit_row(
                                card,
                                mix_key(mod_key, 0x61),
                                store,
                                strings,
                                hl("background.fit"),
                            );
                            render_blur_row(
                                card,
                                mix_key(mod_key, 0x64),
                                store,
                                strings,
                                hl("background.blur"),
                            );
                            render_opacity_row(
                                card,
                                mix_key(mod_key, 0x62),
                                store,
                                strings,
                                hl("background.opacity"),
                            );
                            render_scrim_row(
                                card,
                                mix_key(mod_key, 0x63),
                                store,
                                strings,
                                hl("background.scrim"),
                            );
                        }
                    },
                );
            });
        });

        // 紧随其后的标准设置卡：页面背景模式（跟随窗口 / 纯色）。
        group.card_highlighted(
            mix_key(mod_key, 0x70),
            SettingsIconSlot::fluent(FluentIcon::Layers),
            strings.page_background_mode_label,
            strings.page_background_mode_description,
            hl("appearance.page_background_mode"),
            |right, _| {
                let options = vec![
                    strings.page_background_follow_window.to_owned(),
                    strings.page_background_solid.to_owned(),
                ];
                let selected = match store_page_background_mode(store) {
                    PageBackgroundMode::FollowWindow => 0,
                    PageBackgroundMode::Solid => 1,
                };
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                right.unscoped(|u| {
                    u.select_action(SETTINGS_SELECT_PAGE_BG_MODE_KEY, desc, |idx| {
                        let mode = match idx {
                            1 => PageBackgroundMode::Solid,
                            _ => PageBackgroundMode::FollowWindow,
                        };
                        SettingsEvent::PageBackgroundModeChanged(mode)
                    });
                });
            },
        );
    });

    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Background),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Background),
        store,
    );
}

/// 渲染折叠体内的自定义背景（图片 / 幻灯片文件夹 / 视频）路径选择器子行。
///
/// 恪守 ADR-0062 / ADR-0079 零磁盘 I/O 红线：仅渲染响应式 `PathPicker` 并将浏览点击
/// 绑定为纯意图 `SettingsEvent`，不直接在设置视图层唤起磁盘 I/O。
fn render_background_path_picker_row(
    card: &mut SettingsExpanderBody<'_, '_>,
    row_key: u64,
    title: &str,
    picker_key: u64,
    picker_desc: PathPickerDesc,
    browse_event: SettingsEvent,
    highlighted: bool,
) {
    card.row_highlighted(row_key, title, "", highlighted, |right, _| {
        right.unscoped(|u| {
            u.bind_action(PathPickerDesc::browse_key(picker_key), browse_event);
            u.path_picker(picker_key, picker_desc);
        });
    });
}

/// 渲染折叠体内的背景图片适应模式子行。
fn render_fit_row(
    card: &mut SettingsExpanderBody<'_, '_>,
    row_key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    card.row_highlighted(
        row_key,
        strings.background_fit_label,
        "",
        highlighted,
        |right, _| {
            let options = vec![
                strings.background_fit_fill.to_owned(),
                strings.background_fit_fit.to_owned(),
                strings.background_fit_stretch.to_owned(),
                strings.background_fit_tile.to_owned(),
                strings.background_fit_center.to_owned(),
                strings.background_fit_span.to_owned(),
            ];
            let selected = match store_background_settings(store).fit {
                BackgroundFit::Fill => 0,
                BackgroundFit::Fit => 1,
                BackgroundFit::Stretch => 2,
                BackgroundFit::Tile => 3,
                BackgroundFit::Center => 4,
                BackgroundFit::Span => 5,
            };
            let mut desc = SelectDesc::new(Rect::ZERO, options);
            desc.initial_selection = Some(selected);
            let base_bg = store_background_settings(store);
            right.unscoped(|u| {
                u.select_action(SETTINGS_SELECT_BG_FIT_KEY, desc, move |idx| {
                    let mut next_bg = base_bg.clone();
                    next_bg.fit = match idx {
                        1 => BackgroundFit::Fit,
                        2 => BackgroundFit::Stretch,
                        3 => BackgroundFit::Tile,
                        4 => BackgroundFit::Center,
                        5 => BackgroundFit::Span,
                        _ => BackgroundFit::Fill,
                    };
                    SettingsEvent::BackgroundChanged(next_bg)
                });
            });
        },
    );
}

/// 渲染折叠体内的自定义媒体背景模糊强度预设子行（默认 `0%` 清晰直出）。
fn render_blur_row(
    card: &mut SettingsExpanderBody<'_, '_>,
    row_key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    let current_pct =
        (store_background_settings(store).clamped_blur_strength() * 100.0).round() as u32;
    card.row_highlighted(
        row_key,
        strings.background_blur_label,
        format!("{current_pct}%"),
        highlighted,
        |right, _| {
            let options: Vec<String> = BG_BLUR_PRESETS
                .iter()
                .map(|&v| format!("{}%", (v * 100.0).round() as u32))
                .collect();
            let selected = nearest_preset_index(
                &BG_BLUR_PRESETS,
                store_background_settings(store).clamped_blur_strength(),
            );
            let mut desc = SelectDesc::new(Rect::ZERO, options);
            desc.initial_selection = Some(selected);
            let base_bg = store_background_settings(store);
            right.unscoped(|u| {
                u.select_action(SETTINGS_SELECT_BG_BLUR_KEY, desc, move |idx| {
                    let mut next_bg = base_bg.clone();
                    if let Some(&val) = BG_BLUR_PRESETS.get(idx) {
                        next_bg.blur_strength = val;
                    }
                    SettingsEvent::BackgroundChanged(next_bg)
                });
            });
        },
    );
}

/// 渲染折叠体内的背景不透明度预设子行。
fn render_opacity_row(
    card: &mut SettingsExpanderBody<'_, '_>,
    row_key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    let current_pct = (store_background_settings(store).clamped_opacity() * 100.0).round() as u32;
    card.row_highlighted(
        row_key,
        strings.background_opacity_label,
        format!("{current_pct}%"),
        highlighted,
        |right, _| {
            let options: Vec<String> = BG_OPACITY_PRESETS
                .iter()
                .map(|&v| format!("{}%", (v * 100.0).round() as u32))
                .collect();
            let selected = nearest_preset_index(
                &BG_OPACITY_PRESETS,
                store_background_settings(store).clamped_opacity(),
            );
            let mut desc = SelectDesc::new(Rect::ZERO, options);
            desc.initial_selection = Some(selected);
            let base_bg = store_background_settings(store);
            right.unscoped(|u| {
                u.select_action(SETTINGS_SELECT_BG_OPACITY_KEY, desc, move |idx| {
                    let mut next_bg = base_bg.clone();
                    if let Some(&val) = BG_OPACITY_PRESETS.get(idx) {
                        next_bg.opacity = val;
                    }
                    SettingsEvent::BackgroundChanged(next_bg)
                });
            });
        },
    );
}

/// 渲染折叠体内的前景可读性薄纱强度预设子行。
fn render_scrim_row(
    card: &mut SettingsExpanderBody<'_, '_>,
    row_key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    let current_pct =
        (store_background_settings(store).clamped_scrim_strength() * 100.0).round() as u32;
    card.row_highlighted(
        row_key,
        strings.background_scrim_label,
        format!("{current_pct}%"),
        highlighted,
        |right, _| {
            let options: Vec<String> = BG_SCRIM_PRESETS
                .iter()
                .map(|&v| format!("{}%", (v * 100.0).round() as u32))
                .collect();
            let selected = nearest_preset_index(
                &BG_SCRIM_PRESETS,
                store_background_settings(store).clamped_scrim_strength(),
            );
            let mut desc = SelectDesc::new(Rect::ZERO, options);
            desc.initial_selection = Some(selected);
            let base_bg = store_background_settings(store);
            right.unscoped(|u| {
                u.select_action(SETTINGS_SELECT_BG_SCRIM_KEY, desc, move |idx| {
                    let mut next_bg = base_bg.clone();
                    if let Some(&val) = BG_SCRIM_PRESETS.get(idx) {
                        next_bg.scrim_strength = val;
                    }
                    SettingsEvent::BackgroundChanged(next_bg)
                });
            });
        },
    );
}
