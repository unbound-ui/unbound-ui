//! 个性化背景内置模块（底层窗口后景材质 + 上层背景内容双层叠加，收敛于单个折叠卡片，并包含页面背景模式）。

use unbound_app::mix_key;
use unbound_app::settings::{SettingsExpanderBody, SettingsIconSlot, SettingsPage};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::SettingsStore;
use unbound_theme::{
    BackgroundFit, BackgroundMode, BackgroundSource, LIVE_MOTION_PRESET_IDS, LiveMotionColorTone,
    LiveMotionDensity, LiveMotionDimension, PageBackgroundMode, ThemeKind,
    WIN11_SOLID_BACKGROUND_PALETTE, typography,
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

const LIVE_MOTION_SPEED_PRESETS: [f32; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// 生成折叠卡片收起态的动态叠加摘要副标题（如「云母 50% + 图片 50%」）。
fn build_background_stack_summary(store: &SettingsStore, strings: &SettingsStrings) -> String {
    let backdrop = store_backdrop_preference(store);
    let bg = store_background_settings(store);

    let base_part = match backdrop {
        BackdropPreference::None | BackdropPreference::Transparent => None,
        kind => {
            let name = match kind {
                BackdropPreference::Mica | BackdropPreference::System => strings.backdrop_mica,
                BackdropPreference::Tabbed => strings.backdrop_tabbed,
                BackdropPreference::Acrylic => strings.backdrop_acrylic,
                BackdropPreference::None | BackdropPreference::Transparent => strings.backdrop_none,
            };
            let strength_pct = (store_effective_backdrop_strength(store) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u32;
            Some(format!("{name} {strength_pct}%"))
        }
    };

    let content_part = match bg.mode {
        BackgroundMode::None => None,
        mode => {
            let name = match mode {
                BackgroundMode::None => strings.background_none,
                BackgroundMode::Picture => strings.background_picture,
                BackgroundMode::SolidColor => strings.background_solid_color,
                BackgroundMode::Slideshow => strings.background_slideshow,
                BackgroundMode::LiveMotion => strings.background_live_motion,
                BackgroundMode::Video => strings.background_video,
            };
            let opacity_pct = (bg.clamped_opacity() * 100.0).round().clamp(0.0, 100.0) as u32;
            Some(format!("{name} {opacity_pct}%"))
        }
    };

    match (base_part, content_part) {
        (Some(base), Some(content)) => format!("{base} + {content}"),
        (Some(base), None) => base,
        (None, Some(content)) => format!("{} + {content}", strings.backdrop_none),
        (None, None) => strings.background_none.to_owned(),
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

    let summary_subtitle = build_background_stack_summary(store, strings);
    let expanded = view_state.is_section_expanded(BuiltinExpander::BackgroundStyle.section_id())
        || view_state.highlighted_item_id.as_deref().is_some_and(|id| {
            id.starts_with("background.") || id.starts_with("appearance.backdrop")
        });

    page.card_group(mix_key(mod_key, 0x0F), |group| {
        group.custom_row(mix_key(mod_key, 0x11), |col| {
            col.unscoped(|ui| {
                ui.settings_expander_with_icon_slot(
                    BuiltinExpander::BackgroundStyle.action_key(),
                    SettingsIconSlot::fluent(FluentIcon::Image),
                    strings.background_mode_label,
                    summary_subtitle,
                    expanded,
                    |card| {
                        // ── 分组一：窗口后景材质（底层） ──
                        card.custom_row(mix_key(mod_key, 0x10), |row| {
                            row.text_muted(
                                mix_key(mod_key, 0x10_0001),
                                strings.background_layer_backdrop_title,
                                typography::font_size::CAPTION,
                            );
                        });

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
                                    BackdropPreference::None | BackdropPreference::Transparent => 3,
                                };
                                let mut desc = SelectDesc::new(Rect::ZERO, options);
                                desc.initial_selection = Some(selected);
                                let effective_theme =
                                    store_effective_theme_kind(store, config.system_dark);
                                let backdrop_disabled_reason = if !config.supports_window_backdrop {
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
                                right.unscoped(|ui| {
                                    ui.select_action(SETTINGS_SELECT_BACKDROP_KEY, desc, |idx| {
                                        let kind = match idx {
                                            1 => BackdropPreference::Tabbed,
                                            2 => BackdropPreference::Acrylic,
                                            3 => BackdropPreference::None,
                                            _ => BackdropPreference::Mica,
                                        };
                                        SettingsEvent::BackdropChanged(kind)
                                    });
                                });
                            },
                        );

                        let effective_theme = store_effective_theme_kind(store, config.system_dark);
                        if !matches!(
                            store_backdrop_preference(store),
                            BackdropPreference::None | BackdropPreference::Transparent
                        ) && effective_theme != ThemeKind::HighContrast
                        {
                            let strength = store_effective_backdrop_strength(store);
                            let strength_pct = (strength * 100.0).round().clamp(0.0, 100.0) as u32;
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

                        // ── 分组二：背景内容（上层） ──
                        card.custom_row(mix_key(mod_key, 0x18), |row| {
                            row.text_muted(
                                mix_key(mod_key, 0x18_0001),
                                strings.background_layer_content_title,
                                typography::font_size::CAPTION,
                            );
                        });

                        card.row_highlighted(
                            mix_key(mod_key, 0x19),
                            strings.background_content_kind_label,
                            "",
                            hl("background.mode"),
                            |right, _| {
                                let options = vec![
                                    strings.background_none.to_owned(),
                                    strings.background_picture.to_owned(),
                                    strings.background_solid_color.to_owned(),
                                    strings.background_slideshow.to_owned(),
                                    strings.background_live_motion.to_owned(),
                                    strings.background_video.to_owned(),
                                ];
                                let selected = match store_background_settings(store).mode {
                                    BackgroundMode::None => 0,
                                    BackgroundMode::Picture => 1,
                                    BackgroundMode::SolidColor => 2,
                                    BackgroundMode::Slideshow => 3,
                                    BackgroundMode::LiveMotion => 4,
                                    BackgroundMode::Video => 5,
                                };
                                let mut desc = SelectDesc::new(Rect::ZERO, options);
                                desc.initial_selection = Some(selected);
                                let base_bg = store_background_settings(store);
                                right.unscoped(|ui| {
                                    ui.select_action(
                                        SETTINGS_SELECT_BG_MODE_KEY,
                                        desc,
                                        move |idx| {
                                            let mut next_bg = base_bg.clone();
                                            next_bg.mode = match idx {
                                                1 => BackgroundMode::Picture,
                                                2 => BackgroundMode::SolidColor,
                                                3 => BackgroundMode::Slideshow,
                                                4 => BackgroundMode::LiveMotion,
                                                5 => BackgroundMode::Video,
                                                _ => BackgroundMode::None,
                                            };
                                            SettingsEvent::BackgroundChanged(next_bg)
                                        },
                                    );
                                });
                            },
                        );

                        let current_bg = store_background_settings(store);
                        match current_bg.mode {
                            BackgroundMode::None => {}
                            BackgroundMode::Picture => {
                                render_source_row(
                                    card,
                                    mix_key(mod_key, 0x2F),
                                    store,
                                    strings,
                                    hl("background.source"),
                                );
                                if current_bg.picture_source == BackgroundSource::Custom {
                                    let effective_pic =
                                        if !view_state.background_picture_path_input.is_empty() {
                                            view_state.background_picture_path_input.clone()
                                        } else {
                                            current_bg.picture_path.clone().unwrap_or_default()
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

                                    if !current_bg.recent_pictures.is_empty() {
                                        card.custom_row(mix_key(mod_key, 0x31), |row| {
                                            row.row_wrap(mix_key(mod_key, 0x310), 6.0, |wrap| {
                                                for (idx, path) in
                                                    current_bg.recent_pictures.iter().enumerate()
                                                {
                                                    let selected =
                                                        current_bg.picture_path.as_deref()
                                                            == Some(path.as_str());
                                                    let k = encode_action_key(
                                                        KIND_BG_RECENT_PICTURE,
                                                        idx as u32,
                                                    );
                                                    let short_name = path
                                                        .rsplit(['/', '\\'])
                                                        .next()
                                                        .unwrap_or(path.as_str());
                                                    let mut next_bg = current_bg.clone();
                                                    next_bg.mode = BackgroundMode::Picture;
                                                    next_bg.picture_source =
                                                        BackgroundSource::Custom;
                                                    next_bg.picture_path = Some(path.clone());
                                                    next_bg.push_recent_picture(path.clone());
                                                    wrap.unscoped(|ui| {
                                                        ui.button_action(
                                                            k,
                                                            segment_button(short_name, selected),
                                                            SettingsEvent::BackgroundChanged(
                                                                next_bg,
                                                            ),
                                                        );
                                                    });
                                                }
                                            });
                                        });
                                    }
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
                                render_source_row(
                                    card,
                                    mix_key(mod_key, 0x3F),
                                    store,
                                    strings,
                                    hl("background.source"),
                                );
                                if current_bg.solid_color_source == BackgroundSource::Custom {
                                    // 24 色 Win11 纯色背景色板（响应式流式换行，窄屏自动折列、宽屏自然展开）。
                                    card.custom_row(mix_key(mod_key, 0x40), |inner| {
                                        inner.row_wrap(mix_key(mod_key, 0x400), 6.0, |wrap| {
                                            for (idx, &rgb) in
                                                WIN11_SOLID_BACKGROUND_PALETTE.iter().enumerate()
                                            {
                                                let selected = current_bg.solid_color == rgb;
                                                let k = encode_action_key(
                                                    KIND_BG_SOLID_PALETTE,
                                                    idx as u32,
                                                );
                                                let mut next_bg = current_bg.clone();
                                                next_bg.mode = BackgroundMode::SolidColor;
                                                next_bg.solid_color_source =
                                                    BackgroundSource::Custom;
                                                next_bg.solid_color = rgb;
                                                wrap.unscoped(|ui| {
                                                    ui.bind_action(
                                                        k,
                                                        SettingsEvent::BackgroundChanged(next_bg),
                                                    );
                                                    ui.add(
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
                                    });

                                    card.row(
                                        mix_key(mod_key, 0x41),
                                        strings.accent_custom,
                                        format_hex_rgb(current_bg.solid_color),
                                        |right, _| {
                                            right.unscoped(|ui| {
                                                ui.text_input(
                                                    SETTINGS_BG_HEX_INPUT_KEY,
                                                    TextInputDesc::new(Rect::ZERO)
                                                        .placeholder("#202020"),
                                                );
                                                let apply_key =
                                                    encode_action_key(KIND_BG_SOLID_HEX_APPLY, 0);
                                                let apply_btn =
                                                    ButtonDesc::label(strings.action_apply)
                                                        .variant(ButtonVariant::Primary)
                                                        .size(ButtonSize::Sm);
                                                if let Some(rgb) =
                                                    parse_hex_rgb(&view_state.bg_hex_input)
                                                {
                                                    let mut next_bg = current_bg.clone();
                                                    next_bg.mode = BackgroundMode::SolidColor;
                                                    next_bg.solid_color_source =
                                                        BackgroundSource::Custom;
                                                    next_bg.solid_color = rgb;
                                                    ui.button_action(
                                                        apply_key,
                                                        apply_btn,
                                                        SettingsEvent::BackgroundChanged(next_bg),
                                                    );
                                                } else {
                                                    ui.button(apply_key, apply_btn);
                                                }
                                            });
                                        },
                                    );
                                }

                                render_opacity_row(
                                    card,
                                    mix_key(mod_key, 0x42),
                                    store,
                                    strings,
                                    hl("background.opacity"),
                                );
                            }
                            BackgroundMode::Slideshow => {
                                render_source_row(
                                    card,
                                    mix_key(mod_key, 0x4F),
                                    store,
                                    strings,
                                    hl("background.source"),
                                );
                                if current_bg.slideshow_source == BackgroundSource::Custom {
                                    let effective_folder =
                                        if !view_state.background_slideshow_folder_input.is_empty()
                                        {
                                            view_state.background_slideshow_folder_input.clone()
                                        } else {
                                            current_bg.slideshow_folder.clone().unwrap_or_default()
                                        };
                                    let picker_desc = PathPickerDesc::directory(effective_folder)
                                        .with_placeholder(
                                            strings.background_no_album_folder_selected,
                                        )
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
                                }

                                card.row(
                                    mix_key(mod_key, 0x51),
                                    strings.background_slideshow_interval_label,
                                    "",
                                    |right, _| {
                                        let options: Vec<String> = SLIDESHOW_INTERVAL_PRESETS
                                            .iter()
                                            .map(|(_, label)| (*label).to_owned())
                                            .collect();
                                        let selected = SLIDESHOW_INTERVAL_PRESETS
                                            .iter()
                                            .position(|(secs, _)| {
                                                *secs == current_bg.slideshow_interval_secs
                                            })
                                            .unwrap_or(2);
                                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                                        desc.initial_selection = Some(selected);
                                        let base_bg = current_bg.clone();
                                        right.unscoped(|ui| {
                                            ui.select_action(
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

                                card.row(
                                    mix_key(mod_key, 0x52),
                                    strings.background_slideshow_shuffle_label,
                                    "",
                                    |right, _| {
                                        let k = encode_action_key(KIND_BG_SLIDESHOW_SHUFFLE, 0);
                                        let mut next_bg = current_bg.clone();
                                        next_bg.slideshow_shuffle = !next_bg.slideshow_shuffle;
                                        right.unscoped(|ui| {
                                            ui.bind_action(
                                                k,
                                                SettingsEvent::BackgroundChanged(next_bg),
                                            );
                                            ui.switch(
                                                k,
                                                SwitchDesc::labeled(
                                                    "",
                                                    current_bg.slideshow_shuffle,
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
                            BackgroundMode::LiveMotion => {
                                let preset_label = |id: &str| match id {
                                    "vector_field" => strings.background_lm_preset_vector_field,
                                    "neural_topology" => {
                                        strings.background_lm_preset_neural_topology
                                    }
                                    "latent_manifold" => {
                                        strings.background_lm_preset_latent_manifold
                                    }
                                    "attention_matrix" => {
                                        strings.background_lm_preset_attention_matrix
                                    }
                                    "dot_matrix" => strings.background_lm_preset_dot_matrix,
                                    "topo_contours" => strings.background_lm_preset_topo_contours,
                                    "fluid_mesh" => strings.background_lm_preset_fluid_mesh,
                                    "silk_ribbons" => strings.background_lm_preset_silk_ribbons,
                                    "prism_facets" => strings.background_lm_preset_prism_facets,
                                    "ambient_drift" => strings.background_lm_preset_ambient_drift,
                                    _ => strings.background_lm_preset_vector_field,
                                };
                                let current_preset_id =
                                    current_bg.live_motion.normalized_preset_id();
                                let selected_preset = LIVE_MOTION_PRESET_IDS
                                    .iter()
                                    .position(|&id| id == current_preset_id)
                                    .unwrap_or(0);

                                card.row_highlighted(
                                    mix_key(mod_key, 0x70),
                                    strings.background_live_motion_preset_label,
                                    "",
                                    hl("background.live_motion.preset"),
                                    |right, _| {
                                        let options: Vec<String> = LIVE_MOTION_PRESET_IDS
                                            .iter()
                                            .map(|&id| preset_label(id).to_owned())
                                            .collect();
                                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                                        desc.initial_selection = Some(selected_preset);
                                        let base_bg = current_bg.clone();
                                        right.unscoped(|ui| {
                                            ui.select_action(
                                                SETTINGS_SELECT_BG_LIVE_MOTION_PRESET_KEY,
                                                desc,
                                                move |idx| {
                                                    let mut next_bg = base_bg.clone();
                                                    if let Some(&id) =
                                                        LIVE_MOTION_PRESET_IDS.get(idx)
                                                    {
                                                        next_bg.live_motion.preset_id =
                                                            id.to_owned();
                                                        if !next_bg.live_motion.supports_3d() {
                                                            next_bg.live_motion.dimension =
                                                                LiveMotionDimension::Dim2D;
                                                            next_bg.live_motion.rotate_3d = false;
                                                        }
                                                    }
                                                    SettingsEvent::BackgroundChanged(next_bg)
                                                },
                                            );
                                        });
                                    },
                                );

                                card.row(
                                    mix_key(mod_key, 0x74),
                                    strings.background_lm_density_label,
                                    "",
                                    |right, _| {
                                        let options = vec![
                                            strings.background_lm_density_simple.to_owned(),
                                            strings.background_lm_density_medium.to_owned(),
                                            strings.background_lm_density_dense.to_owned(),
                                            strings.background_lm_density_ultra_dense.to_owned(),
                                        ];
                                        let selected = match current_bg.live_motion.density {
                                            LiveMotionDensity::Simple => 0,
                                            LiveMotionDensity::Medium => 1,
                                            LiveMotionDensity::Dense => 2,
                                            LiveMotionDensity::UltraDense => 3,
                                        };
                                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                                        desc.initial_selection = Some(selected);
                                        let base_bg = current_bg.clone();
                                        right.unscoped(|ui| {
                                            ui.select_action(
                                                SETTINGS_SELECT_BG_LIVE_MOTION_DENSITY_KEY,
                                                desc,
                                                move |idx| {
                                                    let mut next_bg = base_bg.clone();
                                                    next_bg.live_motion.density = match idx {
                                                        0 => LiveMotionDensity::Simple,
                                                        1 => LiveMotionDensity::Medium,
                                                        2 => LiveMotionDensity::Dense,
                                                        _ => LiveMotionDensity::UltraDense,
                                                    };
                                                    SettingsEvent::BackgroundChanged(next_bg)
                                                },
                                            );
                                        });
                                    },
                                );

                                card.row(
                                    mix_key(mod_key, 0x75),
                                    strings.background_lm_tone_label,
                                    "",
                                    |right, _| {
                                        let options = vec![
                                            strings.background_lm_tone_muted_accent.to_owned(),
                                            strings.background_lm_tone_editorial_dual.to_owned(),
                                            strings.background_lm_tone_swiss_mono.to_owned(),
                                        ];
                                        let selected = match current_bg.live_motion.color_tone {
                                            LiveMotionColorTone::MutedAccent => 0,
                                            LiveMotionColorTone::EditorialDual => 1,
                                            LiveMotionColorTone::SwissMono => 2,
                                        };
                                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                                        desc.initial_selection = Some(selected);
                                        let base_bg = current_bg.clone();
                                        right.unscoped(|ui| {
                                            ui.select_action(
                                                SETTINGS_SELECT_BG_LIVE_MOTION_COLOR_TONE_KEY,
                                                desc,
                                                move |idx| {
                                                    let mut next_bg = base_bg.clone();
                                                    next_bg.live_motion.color_tone = match idx {
                                                        0 => LiveMotionColorTone::MutedAccent,
                                                        1 => LiveMotionColorTone::EditorialDual,
                                                        _ => LiveMotionColorTone::SwissMono,
                                                    };
                                                    SettingsEvent::BackgroundChanged(next_bg)
                                                },
                                            );
                                        });
                                    },
                                );

                                if current_bg.live_motion.supports_3d() {
                                    card.row(
                                        mix_key(mod_key, 0x76),
                                        strings.background_lm_dimension_label,
                                        "",
                                        |right, _| {
                                            let options = vec![
                                                strings.background_lm_dimension_2d.to_owned(),
                                                strings.background_lm_dimension_3d.to_owned(),
                                            ];
                                            let selected = match current_bg
                                                .live_motion
                                                .effective_dimension()
                                            {
                                                LiveMotionDimension::Dim2D => 0,
                                                LiveMotionDimension::Dim3D => 1,
                                            };
                                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                                            desc.initial_selection = Some(selected);
                                            let base_bg = current_bg.clone();
                                            right.unscoped(|ui| {
                                                ui.select_action(
                                                    SETTINGS_SELECT_BG_LIVE_MOTION_DIMENSION_KEY,
                                                    desc,
                                                    move |idx| {
                                                        let mut next_bg = base_bg.clone();
                                                        match idx {
                                                            0 => {
                                                                next_bg.live_motion.dimension =
                                                                    LiveMotionDimension::Dim2D;
                                                                next_bg.live_motion.rotate_3d =
                                                                    false;
                                                            }
                                                            _ => {
                                                                next_bg.live_motion.dimension =
                                                                    LiveMotionDimension::Dim3D;
                                                            }
                                                        }
                                                        SettingsEvent::BackgroundChanged(next_bg)
                                                    },
                                                );
                                            });
                                        },
                                    );
                                }

                                if current_bg.live_motion.effective_dimension()
                                    == LiveMotionDimension::Dim3D
                                {
                                    card.row(
                                        mix_key(mod_key, 0x77),
                                        strings.background_lm_rotate_3d_label,
                                        "",
                                        |right, _| {
                                            let k =
                                                encode_action_key(KIND_BG_LIVE_MOTION_ROTATE_3D, 0);
                                            let mut next_bg = current_bg.clone();
                                            next_bg.live_motion.rotate_3d =
                                                !next_bg.live_motion.rotate_3d;
                                            right.unscoped(|ui| {
                                                ui.bind_action(
                                                    k,
                                                    SettingsEvent::BackgroundChanged(next_bg),
                                                );
                                                ui.switch(
                                                    k,
                                                    SwitchDesc::labeled(
                                                        "",
                                                        current_bg
                                                            .live_motion
                                                            .effective_rotate_3d(),
                                                    )
                                                    .with_state_labels(
                                                        strings.toggle_on,
                                                        strings.toggle_off,
                                                    ),
                                                );
                                            });
                                        },
                                    );
                                }

                                card.row(
                                    mix_key(mod_key, 0x78),
                                    strings.background_lm_slow_unfocused_label,
                                    strings.background_lm_slow_unfocused_desc,
                                    |right, _| {
                                        let k = encode_action_key(
                                            KIND_BG_LIVE_MOTION_SLOW_UNFOCUSED,
                                            0,
                                        );
                                        let mut next_bg = current_bg.clone();
                                        next_bg.live_motion.slow_when_unfocused =
                                            !next_bg.live_motion.slow_when_unfocused;
                                        right.unscoped(|ui| {
                                            ui.bind_action(
                                                k,
                                                SettingsEvent::BackgroundChanged(next_bg),
                                            );
                                            ui.switch(
                                                k,
                                                SwitchDesc::labeled(
                                                    "",
                                                    current_bg.live_motion.slow_when_unfocused,
                                                )
                                                .with_state_labels(
                                                    strings.toggle_on,
                                                    strings.toggle_off,
                                                ),
                                            );
                                        });
                                    },
                                );

                                card.row(
                                    mix_key(mod_key, 0x71),
                                    strings.background_live_motion_sync_accent_label,
                                    "",
                                    |right, _| {
                                        let k =
                                            encode_action_key(KIND_BG_LIVE_MOTION_SYNC_ACCENT, 0);
                                        let mut next_bg = current_bg.clone();
                                        next_bg.live_motion.sync_accent_color =
                                            !next_bg.live_motion.sync_accent_color;
                                        right.unscoped(|ui| {
                                            ui.bind_action(
                                                k,
                                                SettingsEvent::BackgroundChanged(next_bg),
                                            );
                                            ui.switch(
                                                k,
                                                SwitchDesc::labeled(
                                                    "",
                                                    current_bg.live_motion.sync_accent_color,
                                                )
                                                .with_state_labels(
                                                    strings.toggle_on,
                                                    strings.toggle_off,
                                                ),
                                            );
                                        });
                                    },
                                );

                                card.row(
                                    mix_key(mod_key, 0x72),
                                    strings.background_live_motion_speed_label,
                                    format!("{:.2}x", current_bg.live_motion.clamped_speed()),
                                    |right, _| {
                                        let options: Vec<String> = LIVE_MOTION_SPEED_PRESETS
                                            .iter()
                                            .map(|&v| format!("{v:.2}x"))
                                            .collect();
                                        let selected = nearest_preset_index(
                                            &LIVE_MOTION_SPEED_PRESETS,
                                            current_bg.live_motion.clamped_speed(),
                                        );
                                        let mut desc = SelectDesc::new(Rect::ZERO, options);
                                        desc.initial_selection = Some(selected);
                                        let base_bg = current_bg.clone();
                                        right.unscoped(|ui| {
                                            ui.select_action(
                                                SETTINGS_SELECT_BG_LIVE_MOTION_SPEED_KEY,
                                                desc,
                                                move |idx| {
                                                    let mut next_bg = base_bg.clone();
                                                    if let Some(&speed) =
                                                        LIVE_MOTION_SPEED_PRESETS.get(idx)
                                                    {
                                                        next_bg.live_motion.speed = speed;
                                                    }
                                                    SettingsEvent::BackgroundChanged(next_bg)
                                                },
                                            );
                                        });
                                    },
                                );

                                render_opacity_row(
                                    card,
                                    mix_key(mod_key, 0x73),
                                    store,
                                    strings,
                                    hl("background.opacity"),
                                );
                            }
                            BackgroundMode::Video => {
                                let effective_video =
                                    if !view_state.background_video_path_input.is_empty() {
                                        view_state.background_video_path_input.clone()
                                    } else {
                                        current_bg.video_path.clone().unwrap_or_default()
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
                        }
                    },
                );
            });
        });

        // 紧随其后的标准设置卡：页面背景模式（跟随窗口 / 纯色）。
        group.card_highlighted(
            mix_key(mod_key, 0x80),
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

/// 渲染折叠体内的背景内容来源子行（仅 Picture / SolidColor / Slideshow 显示：跟随桌面 | 自定义）。
fn render_source_row(
    card: &mut SettingsExpanderBody<'_, '_>,
    row_key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    let base_bg = store_background_settings(store);
    let Some(current_source) = base_bg.effective_source() else {
        return;
    };
    card.row_highlighted(
        row_key,
        strings.background_source_label,
        "",
        highlighted,
        |right, _| {
            let options = vec![
                strings.background_follow_desktop.to_owned(),
                strings.background_source_custom.to_owned(),
            ];
            let selected = match current_source {
                BackgroundSource::FollowDesktop => 0,
                BackgroundSource::Custom => 1,
            };
            let mut desc = SelectDesc::new(Rect::ZERO, options);
            desc.initial_selection = Some(selected);
            let next_base = base_bg.clone();
            right.unscoped(|ui| {
                ui.select_action(SETTINGS_SELECT_BG_SOURCE_KEY, desc, move |idx| {
                    let source = match idx {
                        0 => BackgroundSource::FollowDesktop,
                        _ => BackgroundSource::Custom,
                    };
                    let mut next_bg = next_base.clone();
                    match next_bg.mode {
                        BackgroundMode::Picture => next_bg.picture_source = source,
                        BackgroundMode::SolidColor => next_bg.solid_color_source = source,
                        BackgroundMode::Slideshow => next_bg.slideshow_source = source,
                        BackgroundMode::None
                        | BackgroundMode::LiveMotion
                        | BackgroundMode::Video => {}
                    }
                    SettingsEvent::BackgroundChanged(next_bg)
                });
            });
        },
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

/// 渲染折叠体内的上层背景内容不透明度预设子行。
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
