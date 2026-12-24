//! 个性化背景内置模块（顶部预览卡 + 3 个平铺分节：窗口后景材质 / 背景内容 / 页面背景模式）。

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::settings::{SettingsIconSlot, SettingsPage, SettingsSection};
use unbound_app::{ScrollViewConfig, mix_key};
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_settings_core::SettingsStore;
use unbound_theme::{
    BackgroundFit, BackgroundMode, BackgroundSource, DEFAULT_LIVE_MOTION_DENSITY,
    LIVE_MOTION_PRESET_IDS, LiveMotionDimension, MAX_LIVE_MOTION_DENSITY, MIN_LIVE_MOTION_DENSITY,
    PageBackgroundMode, ThemeKind, WIN11_SOLID_BACKGROUND_PALETTE, typography,
};
use unbound_widgets::text_input::ValidationState;
use unbound_widgets::{
    AlertDesc, ButtonDesc, ButtonSize, ButtonVariant, ColorFormat, ColorPickerDesc,
    ColorPickerState, PathPickerDesc, RECENT_ASSET_STRIP_DEFAULT_GAP,
    RECENT_ASSET_STRIP_DEFAULT_HEIGHT, RecentAssetCardDesc, RecentAssetCardWidget,
    RecentAssetStatus, ScrollPersistence, SelectDesc, Severity, SliderDesc, SwitchDesc,
    TextInputDesc, TooltipDesc,
};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;
use crate::state::{
    BackdropPreference, sanitize_backdrop_strength, store_backdrop_preference,
    store_background_settings, store_effective_backdrop_strength, store_effective_theme_kind,
    store_page_background_mode,
};

use super::super::keys::*;
use super::super::overlays::{ColorPickerButtonWidget, DisabledAwareWidget, HexColorSwatchWidget};
use super::super::{SettingsExtensionSlot, SettingsRenderHooks, SettingsViewConfig};
use super::render_settings_preview_card;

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

    // ── 分节一：窗口后景材质（底层） ──
    page.section(
        mix_key(mod_key, 0x10),
        strings.background_layer_backdrop_title,
        |sec| {
            sec.card_highlighted(
                mix_key(mod_key, 0x20),
                SettingsIconSlot::fluent(FluentIcon::Layers),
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
                    let effective_theme = store_effective_theme_kind(store, config.system_dark);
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
                    right.select_action(SETTINGS_SELECT_BACKDROP_KEY, desc, |idx| {
                        let kind = match idx {
                            1 => BackdropPreference::Tabbed,
                            2 => BackdropPreference::Acrylic,
                            3 => BackdropPreference::None,
                            _ => BackdropPreference::Mica,
                        };
                        SettingsEvent::BackdropChanged(kind)
                    });
                },
            );

            let effective_theme = store_effective_theme_kind(store, config.system_dark);
            let current_pref = store_backdrop_preference(store);
            let bg_for_status = store_background_settings(store);
            let inline_degradation = config.backdrop_degradation_reason.or_else(|| {
                if matches!(
                    current_pref,
                    BackdropPreference::None | BackdropPreference::Transparent
                ) {
                    return None;
                }
                if effective_theme == ThemeKind::HighContrast {
                    Some(unbound_app::BackdropDegradationReason::HighContrast)
                } else if !config.system_transparency_enabled {
                    Some(unbound_app::BackdropDegradationReason::SystemTransparencyDisabled)
                } else if !matches!(bg_for_status.mode, BackgroundMode::None)
                    && bg_for_status.clamped_opacity() >= 1.0 - f32::EPSILON
                {
                    Some(unbound_app::BackdropDegradationReason::OccludedByOpaqueContent)
                } else if !config.supports_window_backdrop {
                    Some(unbound_app::BackdropDegradationReason::NativeUnavailable)
                } else {
                    None
                }
            });
            if let Some(reason) = inline_degradation {
                let notice = strings.backdrop_degradation_reason_text(reason);
                sec.custom_row(mix_key(mod_key, 0x20_01), |col| {
                    col.unscoped(|u| {
                        u.add(
                            mix_key(mod_key, 0x20_02),
                            AlertDesc::new(Rect::ZERO, Severity::Warning, notice).copyable(false),
                        );
                    });
                });
            }
            if !matches!(
                current_pref,
                BackdropPreference::None | BackdropPreference::Transparent
            ) && effective_theme != ThemeKind::HighContrast
            {
                let strength = store_effective_backdrop_strength(store);
                let strength_pct = (strength * 100.0).round().clamp(0.0, 100.0) as u32;
                let strength_disabled_reason =
                    inline_degradation.map(|r| strings.backdrop_degradation_reason_text(r));
                sec.card_highlighted(
                    mix_key(mod_key, 0x21),
                    SettingsIconSlot::fluent(FluentIcon::Sliders),
                    strings.backdrop_strength_label,
                    strength_disabled_reason.unwrap_or(strings.backdrop_strength_description),
                    hl("appearance.backdrop_strength"),
                    |right, _| {
                        right.text_muted(
                            mix_key(mod_key, 0x22),
                            format!("{strength_pct}%"),
                            typography::font_size::BODY,
                        );
                        let slider =
                            SliderDesc::new(Rect::ZERO, "", strength, 0.0, 1.0).with_step(0.01);
                        if let Some(reason) = strength_disabled_reason {
                            right.unscoped(|u| {
                                u.add(
                                    SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY,
                                    DisabledAwareWidget {
                                        inner: slider,
                                        disabled: true,
                                    },
                                );
                                u.tooltip_for(
                                    SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY,
                                    TooltipDesc::labeled(Rect::ZERO, Rect::ZERO, reason),
                                );
                            });
                        } else {
                            right.slider_action(
                                SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY,
                                slider,
                                |val| {
                                    SettingsEvent::BackdropStrengthChanged(
                                        sanitize_backdrop_strength(val),
                                    )
                                },
                            );
                        }
                    },
                );
            }
        },
    );

    // ── 分节二：背景内容（上层） ──
    let current_bg = store_background_settings(store);
    page.section(
        mix_key(mod_key, 0x18),
        strings.background_layer_content_title,
        |sec| {
            sec.card_highlighted(
                mix_key(mod_key, 0x19),
                SettingsIconSlot::fluent(FluentIcon::Image),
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
                    let selected = match current_bg.mode {
                        BackgroundMode::None => 0,
                        BackgroundMode::Picture => 1,
                        BackgroundMode::SolidColor => 2,
                        BackgroundMode::Slideshow => 3,
                        BackgroundMode::LiveMotion => 4,
                        BackgroundMode::Video => 5,
                    };
                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                    desc.initial_selection = Some(selected);
                    let base_bg = current_bg.clone();
                    right.select_action(SETTINGS_SELECT_BG_MODE_KEY, desc, move |idx| {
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
                    });
                },
            );

            match current_bg.mode {
                BackgroundMode::None => {}
                BackgroundMode::Picture => {
                    render_source_card(
                        sec,
                        mix_key(mod_key, 0x2F),
                        store,
                        strings,
                        hl("background.source"),
                    );
                    if current_bg.picture_source == BackgroundSource::Custom {
                        let effective_pic = if !view_state.background_picture_path_input.is_empty()
                        {
                            view_state.background_picture_path_input.clone()
                        } else {
                            current_bg.picture_path.clone().unwrap_or_default()
                        };
                        let picker_desc = PathPickerDesc::file(effective_pic)
                            .with_placeholder(strings.background_no_picture_selected)
                            .with_browse_tooltip(strings.background_browse_picture)
                            .with_allow_empty(true);
                        render_path_picker_card(
                            sec,
                            PathPickerCardSpec {
                                row_key: mix_key(mod_key, 0x30),
                                icon: FluentIcon::Image,
                                title: strings.background_picture,
                                picker_key: SETTINGS_BG_PICTURE_PICKER_KEY,
                                picker_desc,
                                browse_event: SettingsEvent::BrowsePictureRequested,
                                highlighted: hl("background.picture"),
                            },
                        );

                        if !current_bg.recent_pictures.is_empty()
                            || view_state.last_deleted_recent_pictures.is_some()
                        {
                            sec.custom_row(mix_key(mod_key, 0x31), |row| {
                                row.col_stretch(mix_key(mod_key, 0x3100), 6.0, |inner| {
                                    inner.row_start(mix_key(mod_key, 0x3101), 6.0, |hdr| {
                                        if !current_bg.recent_pictures.is_empty() {
                                            hdr.unscoped(|ui| {
                                                ui.button_action(
                                                    SETTINGS_BG_RECENT_PICTURE_CLEAR_KEY,
                                                    ButtonDesc::label(
                                                        strings.prompts_btn_clear_all,
                                                    )
                                                    .variant(ButtonVariant::Subtle)
                                                    .size(ButtonSize::Sm),
                                                    SettingsEvent::RecentPicturesCleared,
                                                );
                                            });
                                        }
                                        if let Some(prev) =
                                            view_state.last_deleted_recent_pictures.clone()
                                        {
                                            hdr.unscoped(|ui| {
                                                ui.button_action(
                                                    mix_key(mod_key, 0x3102),
                                                    ButtonDesc::label(
                                                        strings.network_mirror_undo_btn,
                                                    )
                                                    .variant(ButtonVariant::Subtle)
                                                    .size(ButtonSize::Sm),
                                                    SettingsEvent::RecentPicturesRestored(prev),
                                                );
                                            });
                                        }
                                    });
                                    if !current_bg.recent_pictures.is_empty() {
                                        view_state
                                            .recent_picture_thumbnails
                                            .prune_to(&current_bg.recent_pictures);
                                        inner.unscoped(|ui| {
                                            let mut scroll_desc = RawNodeDesc::container()
                                                .width(Dim::percent(100.0))
                                                .height(Dim::px(RECENT_ASSET_STRIP_DEFAULT_HEIGHT));
                                            scroll_desc.flex_shrink = 0.0;
                                            let scroll_cfg = ScrollViewConfig::horizontal()
                                                .layout(scroll_desc)
                                                .persistence(ScrollPersistence::Ephemeral);
                                            ui.scroll_view(
                                                SETTINGS_BG_RECENT_PICTURE_STRIP_SCROLL_KEY,
                                                scroll_cfg,
                                                |strip| {
                                                    let row_desc = RawNodeDesc::container()
                                                        .row()
                                                        .height(Dim::percent(100.0))
                                                        .gap(RECENT_ASSET_STRIP_DEFAULT_GAP);
                                                    strip.container(
                                                        mix_key(mod_key, 0x310),
                                                        row_desc,
                                                        |cards| {
                                                            for (idx, path) in current_bg
                                                                .recent_pictures
                                                                .iter()
                                                                .enumerate()
                                                            {
                                                                let selected = current_bg
                                                                    .picture_path
                                                                    .as_deref()
                                                                    == Some(path.as_str());
                                                                let k = encode_action_key(
                                                                    KIND_BG_RECENT_PICTURE,
                                                                    idx as u32,
                                                                );
                                                                let rm_k =
                                                                    settings_bg_recent_picture_remove_key(
                                                                        idx,
                                                                    );
                                                                let label =
                                                                    format_recent_picture_label(
                                                                        path,
                                                                        &current_bg.recent_pictures,
                                                                    );
                                                                let (status, resolved_thumb) =
                                                                    view_state
                                                                        .recent_picture_thumbnails
                                                                        .poll_and_resolve(
                                                                            path, cards,
                                                                        );
                                                                let mut next_bg =
                                                                    current_bg.clone();
                                                                next_bg.mode =
                                                                    BackgroundMode::Picture;
                                                                next_bg.picture_source =
                                                                    BackgroundSource::Custom;
                                                                next_bg.picture_path =
                                                                    Some(path.clone());
                                                                next_bg.push_recent_picture(
                                                                    path.clone(),
                                                                );
                                                                let tooltip_text = if status
                                                                    == RecentAssetStatus::Missing
                                                                {
                                                                    format!(
                                                                        "{path} — {}",
                                                                        strings.background_recent_missing_tooltip
                                                                    )
                                                                } else {
                                                                    path.clone()
                                                                };
                                                                let card_desc =
                                                                    RecentAssetCardDesc::new(
                                                                        Rect::ZERO,
                                                                        label.clone(),
                                                                    )
                                                                    .with_tooltip_path(
                                                                        path.clone(),
                                                                    )
                                                                    .with_resolved_thumbnail(
                                                                        resolved_thumb,
                                                                    )
                                                                    .with_status(status)
                                                                    .with_selected(selected)
                                                                    .with_missing_badge_label(
                                                                        strings.background_recent_missing_badge,
                                                                    )
                                                                    .with_remove_accessible_label(
                                                                        format!(
                                                                            "{} {label}",
                                                                            strings.network_mirror_remove
                                                                        ),
                                                                    )
                                                                    .with_remove_node(rm_k);
                                                                let rm_ctrl = cards
                                                                    .ctx
                                                                    .control_state(
                                                                        rm_k, false, false,
                                                                    );
                                                                cards.bind_action(
                                                                    k,
                                                                    SettingsEvent::BackgroundChanged(
                                                                        next_bg,
                                                                    ),
                                                                );
                                                                cards.bind_action(
                                                                    rm_k,
                                                                    SettingsEvent::RecentPictureRemoved {
                                                                        index: idx,
                                                                    },
                                                                );
                                                                cards.add(
                                                                    k,
                                                                    RecentAssetCardWidget::new(
                                                                        card_desc, rm_ctrl,
                                                                    ),
                                                                );
                                                                cards.tooltip_for(
                                                                    k,
                                                                    TooltipDesc::labeled(
                                                                        Rect::ZERO,
                                                                        Rect::ZERO,
                                                                        tooltip_text,
                                                                    ),
                                                                );
                                                            }
                                                        },
                                                    );
                                                },
                                            );
                                        });
                                    }
                                });
                            });
                        }
                    } else if matches!(view_state.resolved_desktop_wallpaper_path, Some(None)) {
                        // 跟随桌面但未检测到系统壁纸时展示轻量状态提示。
                        sec.card(
                            mix_key(mod_key, 0x30_0001),
                            SettingsIconSlot::fluent(FluentIcon::Info),
                            strings.background_follow_desktop,
                            strings.background_desktop_wallpaper_unavailable,
                            |_, _| {},
                        );
                    }

                    render_fit_card(
                        sec,
                        mix_key(mod_key, 0x32),
                        store,
                        strings,
                        hl("background.fit"),
                    );
                    render_blur_card(
                        sec,
                        mix_key(mod_key, 0x35),
                        store,
                        strings,
                        hl("background.blur"),
                    );
                    render_opacity_card(
                        sec,
                        mix_key(mod_key, 0x33),
                        store,
                        strings,
                        hl("background.opacity"),
                    );
                    render_scrim_card(
                        sec,
                        mix_key(mod_key, 0x34),
                        store,
                        strings,
                        hl("background.scrim"),
                    );
                }
                BackgroundMode::SolidColor => {
                    render_source_card(
                        sec,
                        mix_key(mod_key, 0x3F),
                        store,
                        strings,
                        hl("background.source"),
                    );
                    if current_bg.solid_color_source == BackgroundSource::Custom {
                        render_solid_color_picker_cards(
                            sec,
                            mix_key(mod_key, 0x40),
                            &current_bg,
                            view_state,
                            strings,
                        );
                    }
                    render_opacity_card(
                        sec,
                        mix_key(mod_key, 0x42),
                        store,
                        strings,
                        hl("background.opacity"),
                    );
                }
                BackgroundMode::Slideshow => {
                    render_source_card(
                        sec,
                        mix_key(mod_key, 0x4F),
                        store,
                        strings,
                        hl("background.source"),
                    );
                    if current_bg.slideshow_source == BackgroundSource::Custom {
                        let effective_folder =
                            if !view_state.background_slideshow_folder_input.is_empty() {
                                view_state.background_slideshow_folder_input.clone()
                            } else {
                                current_bg.slideshow_folder.clone().unwrap_or_default()
                            };
                        let picker_desc = PathPickerDesc::directory(effective_folder.clone())
                            .with_placeholder(strings.background_no_album_folder_selected)
                            .with_browse_tooltip(strings.background_browse_folder)
                            .with_allow_empty(true);
                        render_path_picker_card(
                            sec,
                            PathPickerCardSpec {
                                row_key: mix_key(mod_key, 0x50),
                                icon: FluentIcon::Folder,
                                title: strings.background_slideshow,
                                picker_key: SETTINGS_BG_SLIDESHOW_PICKER_KEY,
                                picker_desc,
                                browse_event: SettingsEvent::BrowseSlideshowFolderRequested,
                                highlighted: hl("background.slideshow"),
                            },
                        );
                        if effective_folder.trim().is_empty() {
                            sec.custom_row(mix_key(mod_key, 0x50_01), |col| {
                                col.unscoped(|u| {
                                    u.add(
                                        mix_key(mod_key, 0x50_02),
                                        AlertDesc::new(
                                            Rect::ZERO,
                                            Severity::Warning,
                                            strings.background_no_album_folder_selected,
                                        )
                                        .copyable(false),
                                    );
                                });
                            });
                        }
                    }

                    sec.card(
                        mix_key(mod_key, 0x51),
                        SettingsIconSlot::fluent(FluentIcon::Refresh),
                        strings.background_slideshow_interval_label,
                        "",
                        |right, _| {
                            let options: Vec<String> = SLIDESHOW_INTERVAL_PRESETS
                                .iter()
                                .map(|(_, label)| (*label).to_owned())
                                .collect();
                            let selected = SLIDESHOW_INTERVAL_PRESETS
                                .iter()
                                .position(|(secs, _)| *secs == current_bg.slideshow_interval_secs)
                                .unwrap_or(2);
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            let base_bg = current_bg.clone();
                            right.select_action(
                                SETTINGS_SELECT_SLIDESHOW_INTERVAL_KEY,
                                desc,
                                move |idx| {
                                    let mut next_bg = base_bg.clone();
                                    if let Some(&(secs, _)) = SLIDESHOW_INTERVAL_PRESETS.get(idx) {
                                        next_bg.slideshow_interval_secs = secs;
                                    }
                                    SettingsEvent::BackgroundChanged(next_bg)
                                },
                            );
                            right.unscoped(|u| {
                                u.button_action(
                                    SETTINGS_BG_SLIDESHOW_NEXT_KEY,
                                    ButtonDesc::label(strings.background_slideshow_shuffle_label)
                                        .with_shell_icon(FluentIcon::Refresh)
                                        .variant(ButtonVariant::Subtle)
                                        .size(ButtonSize::Sm),
                                    SettingsEvent::SlideshowNextRequested,
                                );
                            });
                        },
                    );

                    sec.toggle_card(
                        mix_key(mod_key, 0x52),
                        SettingsIconSlot::fluent(FluentIcon::Sparkles),
                        strings.background_slideshow_shuffle_label,
                        "",
                        |right, _| {
                            let k = encode_action_key(KIND_BG_SLIDESHOW_SHUFFLE, 0);
                            let mut next_bg = current_bg.clone();
                            next_bg.slideshow_shuffle = !next_bg.slideshow_shuffle;
                            right.bind_action(k, SettingsEvent::BackgroundChanged(next_bg));
                            right.switch(
                                k,
                                SwitchDesc::labeled("", current_bg.slideshow_shuffle)
                                    .with_state_labels(strings.toggle_on, strings.toggle_off),
                            );
                        },
                    );

                    render_fit_card(
                        sec,
                        mix_key(mod_key, 0x53),
                        store,
                        strings,
                        hl("background.fit"),
                    );
                    render_blur_card(
                        sec,
                        mix_key(mod_key, 0x54),
                        store,
                        strings,
                        hl("background.blur"),
                    );
                    render_opacity_card(
                        sec,
                        mix_key(mod_key, 0x55),
                        store,
                        strings,
                        hl("background.opacity"),
                    );
                    render_scrim_card(
                        sec,
                        mix_key(mod_key, 0x56),
                        store,
                        strings,
                        hl("background.scrim"),
                    );
                }
                BackgroundMode::LiveMotion => {
                    let preset_label = |id: &str| match id {
                        "vector_field" => strings.background_lm_preset_vector_field,
                        "neural_topology" => strings.background_lm_preset_neural_topology,
                        "latent_manifold" => strings.background_lm_preset_latent_manifold,
                        "attention_matrix" => strings.background_lm_preset_attention_matrix,
                        "dot_matrix" => strings.background_lm_preset_dot_matrix,
                        "topo_contours" => strings.background_lm_preset_topo_contours,
                        "fluid_mesh" => strings.background_lm_preset_fluid_mesh,
                        "silk_ribbons" => strings.background_lm_preset_silk_ribbons,
                        "prism_facets" => strings.background_lm_preset_prism_facets,
                        "ambient_drift" => strings.background_lm_preset_ambient_drift,
                        _ => strings.background_lm_preset_vector_field,
                    };
                    let current_preset_id = current_bg.live_motion.normalized_preset_id();
                    let selected_preset = LIVE_MOTION_PRESET_IDS
                        .iter()
                        .position(|&id| id == current_preset_id)
                        .unwrap_or(0);

                    sec.card_highlighted(
                        mix_key(mod_key, 0x70),
                        SettingsIconSlot::fluent(FluentIcon::Sparkles),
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
                            right.select_action(
                                SETTINGS_SELECT_BG_LIVE_MOTION_PRESET_KEY,
                                desc,
                                move |idx| {
                                    let mut next_bg = base_bg.clone();
                                    if let Some(&id) = LIVE_MOTION_PRESET_IDS.get(idx) {
                                        next_bg.live_motion.preset_id = id.to_owned();
                                        if !next_bg.live_motion.supports_3d() {
                                            next_bg.live_motion.dimension =
                                                LiveMotionDimension::Dim2D;
                                            next_bg.live_motion.rotate_3d = false;
                                        }
                                    }
                                    SettingsEvent::BackgroundChanged(next_bg)
                                },
                            );
                        },
                    );

                    // 画面密度连续滑块（0.4..=3.0，步长 0.1）。
                    let density = current_bg.live_motion.clamped_density();
                    sec.card_highlighted(
                        mix_key(mod_key, 0x74),
                        SettingsIconSlot::fluent(FluentIcon::Grid),
                        strings.background_lm_density_label,
                        strings.background_lm_density_desc,
                        hl("background.live_motion.density"),
                        |right, _| {
                            right.text_muted(
                                mix_key(mod_key, 0x74_0001),
                                format!("{density:.1}x"),
                                typography::font_size::BODY,
                            );
                            let slider = SliderDesc::new(
                                Rect::ZERO,
                                "",
                                if density.is_finite() {
                                    density
                                } else {
                                    DEFAULT_LIVE_MOTION_DENSITY
                                },
                                MIN_LIVE_MOTION_DENSITY,
                                MAX_LIVE_MOTION_DENSITY,
                            )
                            .with_step(0.1);
                            let base_bg = current_bg.clone();
                            right.slider_action(
                                SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY,
                                slider,
                                move |val| {
                                    let mut next_bg = base_bg.clone();
                                    next_bg.live_motion.density = if val.is_finite() {
                                        val.clamp(MIN_LIVE_MOTION_DENSITY, MAX_LIVE_MOTION_DENSITY)
                                    } else {
                                        DEFAULT_LIVE_MOTION_DENSITY
                                    };
                                    SettingsEvent::BackgroundChanged(next_bg)
                                },
                            );
                        },
                    );

                    if current_bg.live_motion.supports_3d() {
                        sec.card(
                            mix_key(mod_key, 0x76),
                            SettingsIconSlot::fluent(FluentIcon::Layers),
                            strings.background_lm_dimension_label,
                            "",
                            |right, _| {
                                let options = vec![
                                    strings.background_lm_dimension_2d.to_owned(),
                                    strings.background_lm_dimension_3d.to_owned(),
                                ];
                                let selected = match current_bg.live_motion.effective_dimension() {
                                    LiveMotionDimension::Dim2D => 0,
                                    LiveMotionDimension::Dim3D => 1,
                                };
                                let mut desc = SelectDesc::new(Rect::ZERO, options);
                                desc.initial_selection = Some(selected);
                                let base_bg = current_bg.clone();
                                right.select_action(
                                    SETTINGS_SELECT_BG_LIVE_MOTION_DIMENSION_KEY,
                                    desc,
                                    move |idx| {
                                        let mut next_bg = base_bg.clone();
                                        match idx {
                                            0 => {
                                                next_bg.live_motion.dimension =
                                                    LiveMotionDimension::Dim2D;
                                                next_bg.live_motion.rotate_3d = false;
                                            }
                                            _ => {
                                                next_bg.live_motion.dimension =
                                                    LiveMotionDimension::Dim3D;
                                            }
                                        }
                                        SettingsEvent::BackgroundChanged(next_bg)
                                    },
                                );
                            },
                        );
                    }

                    if current_bg.live_motion.effective_dimension() == LiveMotionDimension::Dim3D {
                        sec.toggle_card(
                            mix_key(mod_key, 0x77),
                            SettingsIconSlot::fluent(FluentIcon::RotateCw),
                            strings.background_lm_rotate_3d_label,
                            "",
                            |right, _| {
                                let k = encode_action_key(KIND_BG_LIVE_MOTION_ROTATE_3D, 0);
                                let mut next_bg = current_bg.clone();
                                next_bg.live_motion.rotate_3d = !next_bg.live_motion.rotate_3d;
                                right.bind_action(k, SettingsEvent::BackgroundChanged(next_bg));
                                right.switch(
                                    k,
                                    SwitchDesc::labeled("", current_bg.live_motion.rotate_3d)
                                        .with_state_labels(strings.toggle_on, strings.toggle_off),
                                );
                            },
                        );
                    }

                    sec.toggle_card(
                        mix_key(mod_key, 0x78),
                        SettingsIconSlot::fluent(FluentIcon::Pause),
                        strings.background_lm_slow_unfocused_label,
                        strings.background_lm_slow_unfocused_desc,
                        |right, _| {
                            let k = encode_action_key(KIND_BG_LIVE_MOTION_SLOW_UNFOCUSED, 0);
                            let mut next_bg = current_bg.clone();
                            next_bg.live_motion.slow_when_unfocused =
                                !next_bg.live_motion.slow_when_unfocused;
                            right.bind_action(k, SettingsEvent::BackgroundChanged(next_bg));
                            right.switch(
                                k,
                                SwitchDesc::labeled("", current_bg.live_motion.slow_when_unfocused)
                                    .with_state_labels(strings.toggle_on, strings.toggle_off),
                            );
                        },
                    );

                    sec.toggle_card(
                        mix_key(mod_key, 0x71),
                        SettingsIconSlot::fluent(FluentIcon::Palette),
                        strings.background_live_motion_sync_accent_label,
                        "",
                        |right, _| {
                            let k = encode_action_key(KIND_BG_LIVE_MOTION_SYNC_ACCENT, 0);
                            let mut next_bg = current_bg.clone();
                            next_bg.live_motion.sync_accent_color =
                                !next_bg.live_motion.sync_accent_color;
                            right.bind_action(k, SettingsEvent::BackgroundChanged(next_bg));
                            right.switch(
                                k,
                                SwitchDesc::labeled("", current_bg.live_motion.sync_accent_color)
                                    .with_state_labels(strings.toggle_on, strings.toggle_off),
                            );
                        },
                    );

                    if !current_bg.live_motion.sync_accent_color {
                        render_live_motion_custom_color_cards(
                            sec,
                            mix_key(mod_key, 0x79),
                            &current_bg,
                            view_state,
                            strings,
                        );
                    }

                    // 动效速率连续滑块（0.25..=2.5，步长 0.05）。
                    let speed = current_bg.live_motion.clamped_speed();
                    sec.card(
                        mix_key(mod_key, 0x72),
                        SettingsIconSlot::fluent(FluentIcon::Play),
                        strings.background_live_motion_speed_label,
                        "",
                        |right, _| {
                            right.text_muted(
                                mix_key(mod_key, 0x72_0001),
                                format!("{speed:.2}x"),
                                typography::font_size::BODY,
                            );
                            let slider =
                                SliderDesc::new(Rect::ZERO, "", speed, 0.25, 2.5).with_step(0.05);
                            let base_bg = current_bg.clone();
                            right.slider_action(
                                SETTINGS_SLIDER_BG_LIVE_MOTION_SPEED_KEY,
                                slider,
                                move |val| {
                                    let mut next_bg = base_bg.clone();
                                    next_bg.live_motion.speed = if val.is_finite() {
                                        val.clamp(0.25, 2.5)
                                    } else {
                                        1.0
                                    };
                                    SettingsEvent::BackgroundChanged(next_bg)
                                },
                            );
                        },
                    );

                    render_opacity_card(
                        sec,
                        mix_key(mod_key, 0x73),
                        store,
                        strings,
                        hl("background.opacity"),
                    );
                }
                BackgroundMode::Video => {
                    let effective_video = if !view_state.background_video_path_input.is_empty() {
                        view_state.background_video_path_input.clone()
                    } else {
                        current_bg.video_path.clone().unwrap_or_default()
                    };
                    let picker_desc = PathPickerDesc::file(effective_video)
                        .with_placeholder(strings.background_no_video_selected)
                        .with_browse_tooltip(strings.background_browse_video)
                        .with_allow_empty(true);
                    render_path_picker_card(
                        sec,
                        PathPickerCardSpec {
                            row_key: mix_key(mod_key, 0x60),
                            icon: FluentIcon::Video,
                            title: strings.background_video,
                            picker_key: SETTINGS_BG_VIDEO_PICKER_KEY,
                            picker_desc,
                            browse_event: SettingsEvent::BrowseVideoRequested,
                            highlighted: hl("background.video"),
                        },
                    );
                    render_fit_card(
                        sec,
                        mix_key(mod_key, 0x61),
                        store,
                        strings,
                        hl("background.fit"),
                    );
                    render_blur_card(
                        sec,
                        mix_key(mod_key, 0x64),
                        store,
                        strings,
                        hl("background.blur"),
                    );
                    render_opacity_card(
                        sec,
                        mix_key(mod_key, 0x62),
                        store,
                        strings,
                        hl("background.opacity"),
                    );
                    render_scrim_card(
                        sec,
                        mix_key(mod_key, 0x63),
                        store,
                        strings,
                        hl("background.scrim"),
                    );
                }
            }
        },
    );

    // ── 分节三：页面背景模式 ──
    page.section(
        mix_key(mod_key, 0x80),
        strings.background_page_section_title,
        |sec| {
            sec.card_highlighted(
                mix_key(mod_key, 0x81),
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
                    right.select_action(SETTINGS_SELECT_PAGE_BG_MODE_KEY, desc, |idx| {
                        let mode = match idx {
                            1 => PageBackgroundMode::Solid,
                            _ => PageBackgroundMode::FollowWindow,
                        };
                        SettingsEvent::PageBackgroundModeChanged(mode)
                    });
                },
            );
        },
    );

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

/// 渲染纯色背景自定义颜色选择卡（`ColorPickerButton` + Hex 输入双向同步 + 可展开 SV 色谱面板与预设色板）。
fn render_solid_color_picker_cards(
    sec: &mut SettingsSection<'_, '_>,
    key_base: u64,
    current_bg: &unbound_theme::BackgroundSettings,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
) {
    let hex_trimmed = view_state.bg_hex_input.trim();
    let parsed_hex = parse_hex_rgb(hex_trimmed);
    let hex_invalid = !hex_trimmed.is_empty() && parsed_hex.is_none();
    let current_hex = format_hex_rgb(current_bg.solid_color);
    let display_rgb = parsed_hex.unwrap_or(current_bg.solid_color);
    let display_hex = format_hex_rgb(display_rgb);

    sec.card(
        mix_key(key_base, 0x01),
        SettingsIconSlot::fluent(FluentIcon::Palette),
        strings.accent_custom,
        current_hex,
        |right, _| {
            let toggle_key = encode_action_key(KIND_BG_SOLID_PICKER_TOGGLE, 0);
            right.bind_action(toggle_key, SettingsEvent::BackgroundSolidPickerToggled);
            right.add(
                toggle_key,
                ColorPickerButtonWidget::new(display_hex.clone(), display_hex),
            );
        },
    );

    if view_state.bg_solid_picker_open {
        sec.custom_row(mix_key(key_base, 0x02), |row| {
            row.col_stretch(mix_key(key_base, 0x020), 10.0, |inner| {
                inner.row_wrap(mix_key(key_base, 0x022), 8.0, |hex_row| {
                    hex_row.text_input(
                        SETTINGS_BG_HEX_INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO)
                            .placeholder("#202020")
                            .with_validation(if hex_invalid {
                                ValidationState::Error
                            } else {
                                ValidationState::None
                            }),
                    );
                    let apply_key = encode_action_key(KIND_BG_SOLID_HEX_APPLY, 0);
                    let apply_btn = ButtonDesc::label(strings.action_apply)
                        .variant(ButtonVariant::Primary)
                        .size(ButtonSize::Sm);
                    if hex_invalid {
                        hex_row.add(
                            apply_key,
                            DisabledAwareWidget {
                                inner: apply_btn,
                                disabled: true,
                            },
                        );
                    } else {
                        let mut next_bg = current_bg.clone();
                        next_bg.mode = BackgroundMode::SolidColor;
                        next_bg.solid_color_source = BackgroundSource::Custom;
                        next_bg.solid_color = display_rgb;
                        hex_row.button_action(
                            apply_key,
                            apply_btn,
                            SettingsEvent::BackgroundChanged(next_bg),
                        );
                    }
                });
                if hex_invalid {
                    inner.unscoped(|u| {
                        u.add(
                            mix_key(key_base, 0x023),
                            AlertDesc::new(
                                Rect::ZERO,
                                Severity::Error,
                                strings.network_mirror_preview_invalid,
                            )
                            .copyable(false),
                        );
                    });
                }

                inner.unscoped(|ui| {
                    let picker_rgb = {
                        let st =
                            ui.use_state::<ColorPickerState>(SETTINGS_BG_SOLID_COLOR_PICKER_KEY);
                        color_to_hex_rgb(st.color())
                    };
                    let mut desc = ColorPickerDesc::picker().with_format(ColorFormat::Hex);
                    desc.rect = Rect::new(0.0, 0.0, 280.0, 200.0);
                    desc.swatches.clear();
                    desc.label = strings.accent_custom.to_owned();
                    let mut next_bg = current_bg.clone();
                    next_bg.mode = BackgroundMode::SolidColor;
                    next_bg.solid_color_source = BackgroundSource::Custom;
                    next_bg.solid_color = picker_rgb;
                    ui.bind_action(
                        SETTINGS_BG_SOLID_COLOR_PICKER_KEY,
                        SettingsEvent::BackgroundChanged(next_bg),
                    );
                    ui.color_picker(SETTINGS_BG_SOLID_COLOR_PICKER_KEY, desc);
                });

                inner.row_wrap(mix_key(key_base, 0x021), 6.0, |wrap| {
                    for (idx, &rgb) in WIN11_SOLID_BACKGROUND_PALETTE.iter().enumerate() {
                        let selected = current_bg.solid_color == rgb;
                        let k = encode_action_key(KIND_BG_SOLID_PALETTE, idx as u32);
                        let mut next_bg = current_bg.clone();
                        next_bg.mode = BackgroundMode::SolidColor;
                        next_bg.solid_color_source = BackgroundSource::Custom;
                        next_bg.solid_color = rgb;
                        wrap.bind_action(k, SettingsEvent::BackgroundChanged(next_bg));
                        wrap.add(
                            k,
                            HexColorSwatchWidget::new(rgb, 28.0, selected, format_hex_rgb(rgb)),
                        );
                    }
                });
            });
        });
    }
}

/// 渲染实时动效自定义主色选择卡（关闭同步主题强调色时就近展示）。
fn render_live_motion_custom_color_cards(
    sec: &mut SettingsSection<'_, '_>,
    key_base: u64,
    current_bg: &unbound_theme::BackgroundSettings,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
) {
    let base_rgb = current_bg
        .live_motion
        .custom_color_rgb
        .unwrap_or(0x0000_78D4);
    let hex_trimmed = view_state.bg_lm_hex_input.trim();
    let parsed_hex = parse_hex_rgb(hex_trimmed);
    let hex_invalid = !hex_trimmed.is_empty() && parsed_hex.is_none();
    let display_rgb = parsed_hex.unwrap_or(base_rgb);
    let current_hex = format_hex_rgb(base_rgb);
    let display_hex = format_hex_rgb(display_rgb);

    sec.card(
        mix_key(key_base, 0x01),
        SettingsIconSlot::fluent(FluentIcon::Palette),
        strings.background_lm_custom_color_label,
        current_hex,
        |right, _| {
            let toggle_key = encode_action_key(KIND_BG_LM_PICKER_TOGGLE, 0);
            right.bind_action(toggle_key, SettingsEvent::BackgroundLiveMotionPickerToggled);
            right.add(
                toggle_key,
                ColorPickerButtonWidget::new(display_hex.clone(), display_hex),
            );
        },
    );

    if view_state.bg_lm_picker_open {
        sec.custom_row(mix_key(key_base, 0x02), |row| {
            row.col_stretch(mix_key(key_base, 0x020), 10.0, |inner| {
                inner.row_wrap(mix_key(key_base, 0x022), 8.0, |hex_row| {
                    hex_row.text_input(
                        SETTINGS_BG_LM_HEX_INPUT_KEY,
                        TextInputDesc::new(Rect::ZERO)
                            .placeholder("#0078D4")
                            .with_validation(if hex_invalid {
                                ValidationState::Error
                            } else {
                                ValidationState::None
                            }),
                    );
                    let apply_key = encode_action_key(KIND_BG_LM_HEX_APPLY, 0);
                    let apply_btn = ButtonDesc::label(strings.action_apply)
                        .variant(ButtonVariant::Primary)
                        .size(ButtonSize::Sm);
                    if hex_invalid {
                        hex_row.add(
                            apply_key,
                            DisabledAwareWidget {
                                inner: apply_btn,
                                disabled: true,
                            },
                        );
                    } else {
                        let mut next_bg = current_bg.clone();
                        next_bg.live_motion.sync_accent_color = false;
                        next_bg.live_motion.custom_color_rgb = Some(display_rgb);
                        hex_row.button_action(
                            apply_key,
                            apply_btn,
                            SettingsEvent::BackgroundChanged(next_bg),
                        );
                    }
                });
                if hex_invalid {
                    inner.unscoped(|u| {
                        u.add(
                            mix_key(key_base, 0x023),
                            AlertDesc::new(
                                Rect::ZERO,
                                Severity::Error,
                                strings.network_mirror_preview_invalid,
                            )
                            .copyable(false),
                        );
                    });
                }

                inner.unscoped(|ui| {
                    let picker_rgb = {
                        let st = ui.use_state::<ColorPickerState>(SETTINGS_BG_LM_COLOR_PICKER_KEY);
                        color_to_hex_rgb(st.color())
                    };
                    let mut desc = ColorPickerDesc::picker().with_format(ColorFormat::Hex);
                    desc.rect = Rect::new(0.0, 0.0, 280.0, 200.0);
                    desc.swatches.clear();
                    desc.label = strings.background_lm_custom_color_label.to_owned();
                    let mut next_bg = current_bg.clone();
                    next_bg.live_motion.sync_accent_color = false;
                    next_bg.live_motion.custom_color_rgb = Some(picker_rgb);
                    ui.bind_action(
                        SETTINGS_BG_LM_COLOR_PICKER_KEY,
                        SettingsEvent::BackgroundChanged(next_bg),
                    );
                    ui.color_picker(SETTINGS_BG_LM_COLOR_PICKER_KEY, desc);
                });

                inner.row_wrap(mix_key(key_base, 0x021), 6.0, |wrap| {
                    for (idx, &rgb) in WIN11_SOLID_BACKGROUND_PALETTE.iter().enumerate() {
                        let selected = base_rgb == rgb;
                        let k = encode_action_key(KIND_BG_LM_PALETTE, idx as u32);
                        let mut next_bg = current_bg.clone();
                        next_bg.live_motion.sync_accent_color = false;
                        next_bg.live_motion.custom_color_rgb = Some(rgb);
                        wrap.bind_action(k, SettingsEvent::BackgroundChanged(next_bg));
                        wrap.add(
                            k,
                            HexColorSwatchWidget::new(rgb, 28.0, selected, format_hex_rgb(rgb)),
                        );
                    }
                });
            });
        });
    }
}

/// 渲染背景内容来源独立卡片（仅 Picture / SolidColor / Slideshow 显示：跟随桌面 | 自定义）。
fn render_source_card(
    sec: &mut SettingsSection<'_, '_>,
    row_key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    let base_bg = store_background_settings(store);
    let Some(current_source) = base_bg.effective_source() else {
        return;
    };
    sec.card_highlighted(
        row_key,
        SettingsIconSlot::fluent(FluentIcon::Square),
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
            right.select_action(SETTINGS_SELECT_BG_SOURCE_KEY, desc, move |idx| {
                let source = match idx {
                    0 => BackgroundSource::FollowDesktop,
                    _ => BackgroundSource::Custom,
                };
                let mut next_bg = next_base.clone();
                match next_bg.mode {
                    BackgroundMode::Picture => next_bg.picture_source = source,
                    BackgroundMode::SolidColor => next_bg.solid_color_source = source,
                    BackgroundMode::Slideshow => next_bg.slideshow_source = source,
                    BackgroundMode::None | BackgroundMode::LiveMotion | BackgroundMode::Video => {}
                }
                SettingsEvent::BackgroundChanged(next_bg)
            });
        },
    );
}

/// 路径选择器独立卡片渲染参数集合。
struct PathPickerCardSpec<'a> {
    row_key: u64,
    icon: FluentIcon,
    title: &'a str,
    picker_key: u64,
    picker_desc: PathPickerDesc,
    browse_event: SettingsEvent,
    highlighted: bool,
}

/// 渲染自定义背景（图片 / 幻灯片文件夹 / 视频）路径选择器独立卡片。
fn render_path_picker_card(sec: &mut SettingsSection<'_, '_>, spec: PathPickerCardSpec<'_>) {
    sec.card_highlighted(
        spec.row_key,
        SettingsIconSlot::fluent(spec.icon),
        spec.title,
        "",
        spec.highlighted,
        |right, _| {
            right.unscoped(|ui| {
                ui.bind_action(
                    PathPickerDesc::browse_key(spec.picker_key),
                    spec.browse_event,
                );
                ui.path_picker(spec.picker_key, spec.picker_desc);
            });
        },
    );
}

/// 渲染背景图片适应模式独立卡片。
fn render_fit_card(
    sec: &mut SettingsSection<'_, '_>,
    row_key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    sec.card_highlighted(
        row_key,
        SettingsIconSlot::fluent(FluentIcon::Grid),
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
            right.select_action(SETTINGS_SELECT_BG_FIT_KEY, desc, move |idx| {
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
        },
    );
}

/// 渲染自定义媒体背景模糊强度连续滑块独立卡片。
fn render_blur_card(
    sec: &mut SettingsSection<'_, '_>,
    row_key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    let blur = store_background_settings(store).clamped_blur_strength();
    let current_pct = (blur * 100.0).round() as u32;
    sec.card_highlighted(
        row_key,
        SettingsIconSlot::fluent(FluentIcon::Sliders),
        strings.background_blur_label,
        "",
        highlighted,
        |right, _| {
            right.text_muted(
                mix_key(row_key, 0x01),
                format!("{current_pct}%"),
                typography::font_size::BODY,
            );
            let slider = SliderDesc::new(Rect::ZERO, "", blur, 0.0, 1.0).with_step(0.01);
            let base_bg = store_background_settings(store);
            right.slider_action(SETTINGS_SLIDER_BG_BLUR_KEY, slider, move |val| {
                let mut next_bg = base_bg.clone();
                next_bg.blur_strength = if val.is_finite() {
                    val.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                SettingsEvent::BackgroundChanged(next_bg)
            });
        },
    );
}

/// 渲染上层背景内容不透明度连续滑块独立卡片。
fn render_opacity_card(
    sec: &mut SettingsSection<'_, '_>,
    row_key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    let opacity = store_background_settings(store).clamped_opacity();
    let current_pct = (opacity * 100.0).round() as u32;
    sec.card_highlighted(
        row_key,
        SettingsIconSlot::fluent(FluentIcon::Eye),
        strings.background_opacity_label,
        "",
        highlighted,
        |right, _| {
            right.text_muted(
                mix_key(row_key, 0x01),
                format!("{current_pct}%"),
                typography::font_size::BODY,
            );
            let slider = SliderDesc::new(Rect::ZERO, "", opacity, 0.0, 1.0).with_step(0.01);
            let base_bg = store_background_settings(store);
            right.slider_action(SETTINGS_SLIDER_BG_OPACITY_KEY, slider, move |val| {
                let mut next_bg = base_bg.clone();
                next_bg.opacity = if val.is_finite() {
                    val.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                SettingsEvent::BackgroundChanged(next_bg)
            });
        },
    );
}

/// 渲染前景可读性薄纱强度连续滑块独立卡片。
fn render_scrim_card(
    sec: &mut SettingsSection<'_, '_>,
    row_key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
    highlighted: bool,
) {
    let scrim = store_background_settings(store).clamped_scrim_strength();
    let current_pct = (scrim * 100.0).round() as u32;
    sec.card_highlighted(
        row_key,
        SettingsIconSlot::fluent(FluentIcon::Sun),
        strings.background_scrim_label,
        "",
        highlighted,
        |right, _| {
            right.text_muted(
                mix_key(row_key, 0x01),
                format!("{current_pct}%"),
                typography::font_size::BODY,
            );
            let slider = SliderDesc::new(Rect::ZERO, "", scrim, 0.0, 1.0).with_step(0.01);
            let base_bg = store_background_settings(store);
            right.slider_action(SETTINGS_SLIDER_BG_SCRIM_KEY, slider, move |val| {
                let mut next_bg = base_bg.clone();
                next_bg.scrim_strength = if val.is_finite() {
                    val.clamp(0.0, 1.0)
                } else {
                    0.55
                };
                SettingsEvent::BackgroundChanged(next_bg)
            });
        },
    );
}

/// 格式化最近背景图片标签：出现同名文件时附带父目录名以消歧。
fn format_recent_picture_label(path: &str, all_paths: &[String]) -> String {
    let file_name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let duplicate_count = all_paths
        .iter()
        .filter(|p| p.rsplit(['/', '\\']).next().unwrap_or(p.as_str()) == file_name)
        .count();
    if duplicate_count > 1 {
        let mut parts = path.rsplit(['/', '\\']);
        let name = parts.next().unwrap_or(path);
        if let Some(parent) = parts.next().filter(|s| !s.is_empty()) {
            return format!("{parent}/{name}");
        }
    }
    file_name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_picture_label_disambiguates_duplicate_filenames() {
        let paths = vec![
            "/wallpapers/light/cover.png".to_owned(),
            "/wallpapers/dark/cover.png".to_owned(),
            "/wallpapers/unique.jpg".to_owned(),
        ];
        assert_eq!(
            format_recent_picture_label(&paths[0], &paths),
            "light/cover.png"
        );
        assert_eq!(
            format_recent_picture_label(&paths[1], &paths),
            "dark/cover.png"
        );
        assert_eq!(format_recent_picture_label(&paths[2], &paths), "unique.jpg");
    }

    #[test]
    fn recent_picture_remove_keys_are_distinct_from_clear() {
        let k0 = settings_bg_recent_picture_remove_key(0);
        let k1 = settings_bg_recent_picture_remove_key(1);
        assert_ne!(k0, k1);
        assert_ne!(k0, SETTINGS_BG_RECENT_PICTURE_CLEAR_KEY);
        assert_ne!(k0, SETTINGS_BG_RECENT_PICTURE_CONTEXT_MENU_KEY);
        assert_ne!(k0, SETTINGS_BG_RECENT_PICTURE_STRIP_SCROLL_KEY);
    }

    #[test]
    fn recent_picture_context_menu_resolves_guards_drift_and_stays_mutually_exclusive() {
        use crate::event::{
            activate_recent_picture_context_menu_action, apply_event,
            dismiss_recent_picture_context_menu, open_recent_accent_context_menu,
            open_recent_picture_context_menu, resolve_recent_picture_context_target,
        };
        use crate::state::store_set_background_settings;
        use unbound_math::Vec2;

        let mut store = SettingsStore::new();
        let mut bg = store_background_settings(&store);
        bg.recent_pictures = vec![
            "/wallpapers/first.png".to_owned(),
            "/wallpapers/second.png".to_owned(),
        ];
        store_set_background_settings(&mut store, &bg);

        let card0 = encode_action_key(KIND_BG_RECENT_PICTURE, 0);
        let card1 = encode_action_key(KIND_BG_RECENT_PICTURE, 1);
        assert_eq!(
            resolve_recent_picture_context_target(card0, &store),
            Some((0, "/wallpapers/first.png".to_owned()))
        );
        assert_eq!(
            resolve_recent_picture_context_target(card1, &store),
            Some((1, "/wallpapers/second.png".to_owned()))
        );
        assert_eq!(
            resolve_recent_picture_context_target(SETTINGS_BG_RECENT_PICTURE_CLEAR_KEY, &store),
            None
        );

        let mut view_state = SettingsViewState::new();
        open_recent_accent_context_menu(
            &mut view_state,
            (0, 0x112233),
            Vec2::new(10.0, 10.0),
            None,
        );
        assert!(view_state.accent_recent_context_menu.is_open());

        open_recent_picture_context_menu(
            &mut view_state,
            (1, "/wallpapers/second.png".to_owned()),
            Vec2::new(40.0, 80.0),
            Some(card1),
        );
        assert!(view_state.bg_recent_picture_context_menu.is_open());
        assert!(
            !view_state.accent_recent_context_menu.is_open(),
            "opening recent picture menu must close recent accent menu"
        );

        // 列表发生漂移时拒绝误删。
        let mut drifted = store_background_settings(&store);
        drifted.recent_pictures = vec![
            "/wallpapers/first.png".to_owned(),
            "/wallpapers/other.png".to_owned(),
        ];
        store_set_background_settings(&mut store, &drifted);
        assert_eq!(
            activate_recent_picture_context_menu_action(&mut view_state, &store, 0),
            None
        );
        assert!(!view_state.bg_recent_picture_context_menu.is_open());

        // 正常命中目标后返回移除事件并保留撤销快照。
        open_recent_picture_context_menu(
            &mut view_state,
            (1, "/wallpapers/other.png".to_owned()),
            Vec2::new(40.0, 80.0),
            Some(card1),
        );
        let ev = activate_recent_picture_context_menu_action(&mut view_state, &store, 0);
        assert_eq!(ev, Some(SettingsEvent::RecentPictureRemoved { index: 1 }));
        apply_event(&mut store, &mut view_state, &ev.unwrap());
        assert_eq!(
            store_background_settings(&store).recent_pictures,
            vec!["/wallpapers/first.png".to_owned()]
        );
        assert_eq!(
            view_state.last_deleted_recent_pictures,
            Some(vec![
                "/wallpapers/first.png".to_owned(),
                "/wallpapers/other.png".to_owned(),
            ])
        );
        assert!(!dismiss_recent_picture_context_menu(&mut view_state));
    }

    #[test]
    fn recent_picture_focused_delete_and_backspace_remove_entry() {
        use crate::event::open_recent_picture_context_menu;
        use crate::module::{BuiltinSettingsModule, SettingsModuleId, SettingsRegistry};
        use crate::state::store_set_background_settings;
        use crate::view::{
            NoopSettingsHooks, SettingsActionDecoder, SettingsKeyOutcome, SettingsViewConfig,
        };
        use unbound_app::i18n::Locale;
        use unbound_app::{
            AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome,
            Modifiers, ViewBuilder,
        };
        use unbound_math::Vec2;

        struct RecentPictureFocusApp;
        impl Application for RecentPictureFocusApp {
            type State = (SettingsStore, SettingsViewState, SettingsRegistry);

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                let mut store = SettingsStore::default();
                let mut bg = store_background_settings(&store);
                bg.mode = BackgroundMode::Picture;
                bg.picture_source = BackgroundSource::Custom;
                bg.recent_pictures = vec![
                    "/wallpapers/a.png".to_owned(),
                    "/wallpapers/b.png".to_owned(),
                ];
                store_set_background_settings(&mut store, &bg);
                let vs = SettingsViewState {
                    active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Background),
                    ..SettingsViewState::default()
                };
                (store, vs, SettingsRegistry::with_default_modules())
            }

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let mut vs = state.1.clone();
                let mut hooks = NoopSettingsHooks;
                let _ = crate::view::render_settings_view(
                    ui,
                    0x2782_0001,
                    &SettingsViewConfig::default(),
                    &state.0,
                    &mut vs,
                    &state.2,
                    &mut hooks,
                );
            }
        }

        let mut rt = AppRuntime::new(RecentPictureFocusApp, Vec2::new(1280.0, 800.0));
        rt.frame(0.016);
        let mut store = SettingsStore::default();
        let mut bg = store_background_settings(&store);
        bg.recent_pictures = vec![
            "/wallpapers/a.png".to_owned(),
            "/wallpapers/b.png".to_owned(),
        ];
        store_set_background_settings(&mut store, &bg);
        let mut view_state = rt.state().1.clone();
        let registry = rt.state().2.clone();

        // Escape 关闭已打开的最近背景图片右键菜单。
        open_recent_picture_context_menu(
            &mut view_state,
            (0, "/wallpapers/a.png".to_owned()),
            Vec2::new(10.0, 20.0),
            None,
        );
        let esc = SettingsActionDecoder::handle_key_event_for_state(
            AppKey::Escape,
            Modifiers::default(),
            &store,
            &mut view_state,
            &registry,
            rt.context(),
            Locale::EnUs,
        );
        assert_eq!(esc, SettingsKeyOutcome::Consumed);
        assert!(!view_state.bg_recent_picture_context_menu.is_open());
        assert_eq!(view_state.bg_recent_picture_context_target, None);

        // 聚焦历史缩略图卡片时按 Delete / Backspace 返回删除事件。
        let card1 = encode_action_key(KIND_BG_RECENT_PICTURE, 1);
        rt.focus_node(Some(card1));
        for key in [AppKey::Delete, AppKey::Backspace] {
            let outcome = SettingsActionDecoder::handle_key_event_for_state(
                key,
                Modifiers::default(),
                &store,
                &mut view_state,
                &registry,
                rt.context(),
                Locale::EnUs,
            );
            assert_eq!(
                outcome,
                SettingsKeyOutcome::Event(SettingsEvent::RecentPictureRemoved { index: 1 })
            );
        }

        // 带修饰键或越界索引时不触发删除。
        let ctrl_del = SettingsActionDecoder::handle_key_event_for_state(
            AppKey::Delete,
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            },
            &store,
            &mut view_state,
            &registry,
            rt.context(),
            Locale::EnUs,
        );
        assert_eq!(ctrl_del, SettingsKeyOutcome::Ignored);

        let mut single_pic_store = SettingsStore::default();
        let mut single_bg = store_background_settings(&single_pic_store);
        single_bg.recent_pictures = vec!["/wallpapers/a.png".to_owned()];
        store_set_background_settings(&mut single_pic_store, &single_bg);
        let oob_del = SettingsActionDecoder::handle_key_event_for_state(
            AppKey::Delete,
            Modifiers::default(),
            &single_pic_store,
            &mut view_state,
            &registry,
            rt.context(),
            Locale::EnUs,
        );
        assert_eq!(oob_del, SettingsKeyOutcome::Ignored);
    }
}
