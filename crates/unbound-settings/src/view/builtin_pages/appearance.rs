use unbound_abi::{Align, Dim, Justify, RawNodeDesc};
use unbound_app::mix_key;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_icons::FluentIcon;
use unbound_input::FocusVisualPolicy;
use unbound_math::Rect;
use unbound_settings_core::SettingsStore;
use unbound_text::TextStyle;
use unbound_theme::{
    CornerPreset, CornerRadiusScale, FloatingTintPreset, MAX_OUTLINE_OUTSET_GAP,
    MAX_OUTLINE_PRIMARY_WIDTH, MAX_TAB_FIXED_WIDTH, MIN_OUTLINE_OUTSET_GAP,
    MIN_OUTLINE_PRIMARY_WIDTH, MIN_TAB_FIXED_WIDTH, MotionSettings, ReducedMotionMode,
    SurfaceStyle, TabWidthModePreference, WIN11_ACCENT_PALETTE, typography,
};
use unbound_widgets::text_input::ValidationState;
use unbound_widgets::{
    AlertDesc, ButtonDesc, ButtonSize, ButtonVariant, CORNER_PREVIEW_HEIGHT, CORNER_PREVIEW_WIDTH,
    ColorFormat, ColorPickerDesc, ColorPickerState, CornerPreviewDesc, SelectDesc, Severity,
    SliderDesc, SwitchDesc, TextInputDesc, TooltipDesc,
};

use crate::event::{
    SETTINGS_SELECT_FLOATING_THEME_PRESET_KEY, SETTINGS_THEME_EDITOR_OPEN_KEY, SettingsEvent,
    SettingsViewState,
};
use crate::i18n::SettingsStrings;
use crate::module::BuiltinSettingsModule;
use crate::state::{
    AccentMode, store_accent_mode, store_corner_settings, store_motion_settings,
    store_outline_focus_settings, store_surface_style, store_tab_sizing,
};

use super::super::keys::*;
use super::super::overlays::{DisabledAwareWidget, HexColorSwatchWidget};
use super::super::{SettingsExtensionSlot, SettingsRenderHooks, SettingsViewConfig};
use super::render_theme_preview_card_selector;

pub(super) fn render_appearance_module(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let mod_key = mix_key(root_key, 0xa99e_a200);
    let hl = |id: &str| view_state.highlighted_item_id.as_deref() == Some(id);
    page.section(
        mix_key(mod_key, 0x057a_c400),
        strings.appearance_section_theme_material,
        |stack| {
            stack.custom_row(mix_key(mod_key, 0x057a_c401), |col| {
                render_theme_preview_card_selector(
                    col,
                    mod_key,
                    config,
                    store,
                    hl("appearance.theme"),
                );
            });

            stack.custom_row(mix_key(mod_key, 0x057a_c402), |col| {
                col.settings_card_group(mix_key(mod_key, 0x10), |group| {
                    group.card_highlighted(
                        mix_key(mod_key, 0x102),
                        SettingsIconSlot::fluent(FluentIcon::Layers),
                        strings.surface_style_label,
                        strings.surface_style_description,
                        hl("appearance.surface_style"),
                        |right, _| {
                            let options = vec![
                                strings.surface_style_acrylic.to_owned(),
                                strings.surface_style_solid.to_owned(),
                                strings.surface_style_translucent.to_owned(),
                                strings.surface_style_flat.to_owned(),
                            ];
                            let selected = match store_surface_style(store) {
                                SurfaceStyle::Acrylic => 0,
                                SurfaceStyle::Solid => 1,
                                SurfaceStyle::Translucent => 2,
                                SurfaceStyle::Flat => 3,
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            right.unscoped(|ui| {
                                ui.select_action(SETTINGS_SELECT_SURFACE_STYLE_KEY, desc, |idx| {
                                    let style = match idx {
                                        1 => SurfaceStyle::Solid,
                                        2 => SurfaceStyle::Translucent,
                                        3 => SurfaceStyle::Flat,
                                        _ => SurfaceStyle::Acrylic,
                                    };
                                    SettingsEvent::SurfaceStyleChanged(style)
                                });
                            });
                        },
                    );
                });
            });

            stack.custom_row(mix_key(mod_key, 0x057a_c403), |col| {
                let accent_expanded =
                    view_state.is_section_expanded(BuiltinExpander::Accent.section_id());
                let is_system_accent = matches!(store_accent_mode(store), AccentMode::System);
                let accent_summary = match store_accent_mode(store) {
                    AccentMode::System => strings.accent_system.to_owned(),
                    AccentMode::Brand(brand) => accent_brand_name(brand).to_owned(),
                    AccentMode::Custom(rgb) => format_hex_rgb(rgb),
                };
                let fallback_manual_rgb = match store_accent_mode(store) {
                    AccentMode::Custom(rgb) => rgb,
                    _ => store
                        .builtin()
                        .appearance
                        .recent_accent_colors
                        .first()
                        .copied()
                        .unwrap_or(crate::state::DEFAULT_FALLBACK_ACCENT_RGB),
                };

                col.unscoped(|ui| {
                    ui.settings_expander_with_header_control_and_icon_slot(
                        BuiltinExpander::Accent.action_key(),
                        SettingsIconSlot::fluent(FluentIcon::Palette),
                        strings.accent_label,
                        accent_summary,
                        accent_expanded,
                        |header_right| {
                            let options = vec![
                                strings.accent_system.to_owned(),
                                strings.accent_manual.to_owned(),
                            ];
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(if is_system_accent { 0 } else { 1 });
                            header_right.unscoped(|u| {
                                u.select_action(
                                    SETTINGS_SELECT_ACCENT_MODE_KEY,
                                    desc,
                                    move |idx| {
                                        if idx == 0 {
                                            SettingsEvent::AccentModeChanged(AccentMode::System)
                                        } else {
                                            SettingsEvent::AccentModeChanged(AccentMode::Custom(
                                                fallback_manual_rgb,
                                            ))
                                        }
                                    },
                                );
                            });
                        },
                        |card| {
                            let recent_colors = &store.builtin().appearance.recent_accent_colors;
                            if !recent_colors.is_empty()
                                || view_state.last_deleted_recent_accent_colors.is_some()
                            {
                                card.custom_row(mix_key(mod_key, 0x23), |row| {
                                    row.col_stretch(mix_key(mod_key, 0x230), 8.0, |inner| {
                                        inner.row_start(mix_key(mod_key, 0x231), 8.0, |hdr| {
                                            hdr.text_muted(
                                                mix_key(mod_key, 0x2310),
                                                strings.accent_recent,
                                                typography::font_size::CAPTION,
                                            );
                                            if !recent_colors.is_empty() {
                                                hdr.unscoped(|ui| {
                                                    ui.button_action(
                                                        SETTINGS_ACCENT_RECENT_CLEAR_KEY,
                                                        ButtonDesc::label(
                                                            strings.prompts_btn_clear_all,
                                                        )
                                                        .variant(ButtonVariant::Subtle)
                                                        .size(ButtonSize::Sm),
                                                        SettingsEvent::RecentAccentColorsCleared,
                                                    );
                                                });
                                            }
                                            if let Some(prev) =
                                                view_state.last_deleted_recent_accent_colors.clone()
                                            {
                                                hdr.unscoped(|ui| {
                                                    ui.button_action(
                                                        mix_key(mod_key, 0x2311),
                                                        ButtonDesc::label(
                                                            strings.network_mirror_undo_btn,
                                                        )
                                                        .variant(ButtonVariant::Subtle)
                                                        .size(ButtonSize::Sm),
                                                        SettingsEvent::RecentAccentColorsRestored(
                                                            prev,
                                                        ),
                                                    );
                                                });
                                            }
                                        });
                                        if !recent_colors.is_empty() {
                                            inner.row_wrap(mix_key(mod_key, 0x232), 8.0, |wrap| {
                                                for (idx, &rgb) in recent_colors.iter().enumerate()
                                                {
                                                    let selected = store_accent_mode(store)
                                                        == AccentMode::Custom(rgb);
                                                    let k = encode_action_key(
                                                        KIND_ACCENT_RECENT,
                                                        idx as u32,
                                                    );
                                                    let hex_label = format_hex_rgb(rgb);
                                                    let ev = SettingsEvent::AccentModeChanged(
                                                        AccentMode::Custom(rgb),
                                                    );
                                                    wrap.unscoped(|ui| {
                                                        ui.bind_action(k, ev);
                                                        ui.add(
                                                            k,
                                                            HexColorSwatchWidget::new(
                                                                rgb, 32.0, selected, hex_label,
                                                            ),
                                                        );
                                                    });
                                                }
                                            });
                                        }
                                    });
                                });
                            }

                            card.custom_row(mix_key(mod_key, 0x25), |row| {
                                let viewport_w = row.viewport_rect().size.x;
                                let sidebar_w = if config.show_sidebar
                                    && viewport_w
                                        >= typography::geometry::SETTINGS_NAV_COLLAPSE_BREAKPOINT
                                {
                                    config.sidebar_width
                                } else {
                                    0.0
                                };
                                let available_w =
                                    ((viewport_w - sidebar_w).min(config.max_content_width) - 96.0)
                                        .max(0.0);
                                let cols = if available_w >= 460.0 {
                                    12
                                } else if available_w >= 300.0 {
                                    8
                                } else {
                                    6
                                };
                                row.col_stretch(mix_key(mod_key, 0x250), 6.0, |grid| {
                                    for (row_idx, chunk) in
                                        WIN11_ACCENT_PALETTE.chunks(cols).enumerate()
                                    {
                                        grid.row_start(
                                            mix_key(mod_key, 0x251 + row_idx as u64),
                                            6.0,
                                            |swatch_row| {
                                                for (col_idx, &rgb) in chunk.iter().enumerate() {
                                                    let idx = row_idx * cols + col_idx;
                                                    let selected = store_accent_mode(store)
                                                        == AccentMode::Custom(rgb);
                                                    let k = encode_action_key(
                                                        KIND_ACCENT_PALETTE,
                                                        idx as u32,
                                                    );
                                                    let ev = SettingsEvent::AccentModeChanged(
                                                        AccentMode::Custom(rgb),
                                                    );
                                                    swatch_row.unscoped(|ui| {
                                                        ui.bind_action(k, ev);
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
                                            },
                                        );
                                    }
                                });
                            });

                            let mut picker_rgb =
                                parse_hex_rgb(&view_state.hex_input).unwrap_or(fallback_manual_rgb);
                            card.custom_row(mix_key(mod_key, 0x260), |row| {
                                row.col_stretch(mix_key(mod_key, 0x261), 8.0, |inner| {
                                    inner.text_muted(
                                        mix_key(mod_key, 0x262),
                                        strings.accent_custom,
                                        typography::font_size::CAPTION,
                                    );
                                    inner.unscoped(|ui| {
                                        let current_rgb = {
                                            let st = ui.use_state::<ColorPickerState>(
                                                SETTINGS_ACCENT_COLOR_PICKER_KEY,
                                            );
                                            color_to_hex_rgb(st.color())
                                        };
                                        picker_rgb = current_rgb;
                                        let mut desc =
                                            ColorPickerDesc::picker().with_format(ColorFormat::Hex);
                                        desc.rect = Rect::new(0.0, 0.0, 280.0, 200.0);
                                        desc.swatches.clear();
                                        desc.label = strings.accent_custom.to_owned();
                                        ui.bind_action(
                                            SETTINGS_ACCENT_COLOR_PICKER_KEY,
                                            SettingsEvent::AccentModeChanged(AccentMode::Custom(
                                                current_rgb,
                                            )),
                                        );
                                        ui.color_picker(SETTINGS_ACCENT_COLOR_PICKER_KEY, desc);
                                    });
                                });
                            });

                            let hex_trimmed = view_state.hex_input.trim();
                            let parsed_hex = parse_hex_rgb(hex_trimmed);
                            let hex_invalid = !hex_trimmed.is_empty() && parsed_hex.is_none();
                            card.row(
                                mix_key(mod_key, 0x26),
                                strings.accent_custom,
                                format_hex_rgb(parsed_hex.unwrap_or(picker_rgb)),
                                |right, _| {
                                    right.unscoped(|ui| {
                                        ui.text_input(
                                            SETTINGS_ACCENT_HEX_INPUT_KEY,
                                            TextInputDesc::new(Rect::ZERO)
                                                .placeholder("#0078D4")
                                                .with_validation(if hex_invalid {
                                                    ValidationState::Error
                                                } else {
                                                    ValidationState::None
                                                }),
                                        );
                                        let apply_key = encode_action_key(KIND_ACCENT_HEX_APPLY, 0);
                                        let apply_btn = ButtonDesc::label(strings.action_apply)
                                            .variant(ButtonVariant::Primary)
                                            .size(ButtonSize::Sm);
                                        if hex_invalid {
                                            ui.add(
                                                apply_key,
                                                DisabledAwareWidget {
                                                    inner: apply_btn,
                                                    disabled: true,
                                                },
                                            );
                                        } else {
                                            let target_rgb = parsed_hex.unwrap_or(picker_rgb);
                                            ui.button_action(
                                                apply_key,
                                                apply_btn,
                                                SettingsEvent::AccentModeChanged(
                                                    AccentMode::Custom(target_rgb),
                                                ),
                                            );
                                        }
                                    });
                                },
                            );
                            if hex_invalid {
                                card.custom_row(mix_key(mod_key, 0x26_01), |row| {
                                    row.unscoped(|u| {
                                        u.add(
                                            mix_key(mod_key, 0x26_02),
                                            AlertDesc::new(
                                                Rect::ZERO,
                                                Severity::Error,
                                                strings.network_mirror_preview_invalid,
                                            )
                                            .copyable(false),
                                        );
                                    });
                                });
                            }

                            card.row_highlighted(
                                mix_key(mod_key, 0x27),
                                strings.accent_title_bar_label,
                                "",
                                hl("appearance.title_bar_accent"),
                                |right, _| {
                                    let k = encode_action_key(KIND_TITLE_BAR_ACCENT, 0);
                                    let next = !store.builtin().appearance.title_bar_accent;
                                    right.unscoped(|ui| {
                                        ui.bind_action(
                                            k,
                                            SettingsEvent::ShowAccentOnTitleBarChanged(next),
                                        );
                                        ui.switch(
                                            k,
                                            SwitchDesc::labeled(
                                                "",
                                                store.builtin().appearance.title_bar_accent,
                                            )
                                            .with_state_labels(
                                                strings.toggle_on,
                                                strings.toggle_off,
                                            ),
                                        );
                                    });
                                },
                            );
                        },
                    );
                });
            });
        },
    );

    let is_zh = config.locale.is_zh();
    page.section(
        mix_key(mod_key, 0x057a_c408),
        if is_zh {
            "浮层主题"
        } else {
            "Floating theme"
        },
        |stack| {
            stack.custom_row(mix_key(mod_key, 0x057a_c409), |col| {
                col.settings_card_group(mix_key(mod_key, 0x18), |group| {
                    group.card_highlighted(
                        mix_key(mod_key, 0x181),
                        SettingsIconSlot::fluent(FluentIcon::Layers),
                        if is_zh {
                            "浮层主题预设"
                        } else {
                            "Floating theme preset"
                        },
                        if is_zh {
                            "快速切换悬浮层材质色调预设"
                        } else {
                            "Quickly switch the floating overlay tint preset"
                        },
                        hl("appearance.floating_theme_preset"),
                        |right, _| {
                            let options: Vec<String> = FloatingTintPreset::ALL
                                .iter()
                                .map(|preset| floating_tint_preset_label(*preset, is_zh).to_owned())
                                .collect();
                            let selected = FloatingTintPreset::ALL
                                .iter()
                                .position(|preset| *preset == view_state.floating_theme_preset)
                                .unwrap_or(0);
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            right.unscoped(|ui| {
                                ui.select_action(
                                    SETTINGS_SELECT_FLOATING_THEME_PRESET_KEY,
                                    desc,
                                    |idx| {
                                        let preset = FloatingTintPreset::ALL
                                            .get(idx)
                                            .copied()
                                            .unwrap_or_default();
                                        SettingsEvent::FloatingThemePresetSelected(preset)
                                    },
                                );
                            });
                        },
                    );
                });
            });

            stack.custom_row(mix_key(mod_key, 0x057a_c40a), |col| {
                let mut row_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .align(Align::Center)
                    .justify(Justify::FlexEnd);
                row_desc.flex_shrink = 0.0;
                col.container(mix_key(mod_key, 0x19), row_desc, |row| {
                    row.unscoped(|ui| {
                        ui.button_action(
                            SETTINGS_THEME_EDITOR_OPEN_KEY,
                            ButtonDesc::label(if is_zh {
                                "高级浮层主题编辑器..."
                            } else {
                                "Advanced Floating Theme Editor..."
                            })
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm)
                            .shell_icon(FluentIcon::Palette),
                            SettingsEvent::ThemeEditorOpenRequested,
                        );
                    });
                });
            });
        },
    );

    page.section(
        mix_key(mod_key, 0x057a_c410),
        strings.appearance_section_details,
        |stack| {
            stack.custom_row(mix_key(mod_key, 0x057a_c404), |col| {
                let corner_settings = store_corner_settings(store);
                let corner_expanded = view_state
                    .is_section_expanded(BuiltinExpander::CornerSystem.section_id())
                    || hl("appearance.corner_system");
                let effective_n = corner_settings.effective_n();
                let css_k = corner_settings.css_k();
                let viewport_w = col.viewport_rect().size.x;
                let sidebar_occupied = if config.show_sidebar
                    && viewport_w >= typography::geometry::SETTINGS_NAV_COLLAPSE_BREAKPOINT
                {
                    config.sidebar_width
                } else {
                    0.0
                };
                let available_content_w = (viewport_w - sidebar_occupied)
                    .min(config.max_content_width)
                    .max(0.0);
                let stacked_preview = available_content_w < CORNER_PREVIEW_STACK_BREAKPOINT;
                let preview_w = if stacked_preview {
                    (available_content_w - 136.0).clamp(0.0, CORNER_PREVIEW_WIDTH)
                } else {
                    CORNER_PREVIEW_WIDTH
                };
                let preview_h =
                    (CORNER_PREVIEW_HEIGHT * (preview_w / CORNER_PREVIEW_WIDTH)).round();
                let preview_readout = if corner_settings.is_sharp() {
                    strings.corner_preview_sharp_readout.to_owned()
                } else {
                    format!(
                        "n = {:.2} · K = {:.2} · ×{:.2}",
                        effective_n,
                        css_k,
                        corner_settings.effective_radius_scale()
                    )
                };
                let preview_a11y_label =
                    format!("{}: {}", strings.corner_preview_a11y_label, preview_readout);
                let preview_desc = CornerPreviewDesc::new(corner_settings)
                    .with_size(preview_w, preview_h)
                    .with_label(preview_a11y_label);
                let preview_rect = Rect::new(0.0, 0.0, preview_w, preview_h);
                let preview_legend = if corner_settings.is_sharp() {
                    None
                } else if preview_desc.shows_css_reference_for_rect(preview_rect) {
                    Some(strings.corner_preview_reference_legend)
                } else {
                    Some(strings.corner_preview_reference_exact)
                };
                col.unscoped(|ui| {
                    ui.settings_expander_with_header_control_and_icon_slot(
                        BuiltinExpander::CornerSystem.action_key(),
                        SettingsIconSlot::fluent(FluentIcon::Square),
                        strings.corner_label,
                        strings.corner_description,
                        corner_expanded,
                        |header_right| {
                            let options = vec![
                                strings.corner_preset_sharp.to_owned(),
                                strings.corner_preset_css_round.to_owned(),
                                strings.corner_preset_xiaomi.to_owned(),
                                strings.corner_preset_ios.to_owned(),
                                strings.corner_preset_custom.to_owned(),
                            ];
                            let selected = match corner_settings.preset {
                                CornerPreset::Sharp => 0,
                                CornerPreset::CssRound => 1,
                                CornerPreset::XiaomiAlive => 2,
                                CornerPreset::IosSquircle => 3,
                                CornerPreset::Custom => 4,
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            header_right.unscoped(|u| {
                                u.select_action(SETTINGS_SELECT_CORNER_PRESET_KEY, desc, |idx| {
                                    let preset = match idx {
                                        0 => CornerPreset::Sharp,
                                        2 => CornerPreset::XiaomiAlive,
                                        3 => CornerPreset::IosSquircle,
                                        4 => CornerPreset::Custom,
                                        _ => CornerPreset::CssRound,
                                    };
                                    SettingsEvent::CornerPresetChanged(preset)
                                });
                            });
                        },
                        |card| {
                            card.custom_row(mix_key(mod_key, 0x31), |row| {
                                let mut split_desc = if stacked_preview {
                                    RawNodeDesc::container()
                                        .column()
                                        .width(Dim::percent(100.0))
                                        .gap(16.0)
                                        .align(Align::Stretch)
                                } else {
                                    RawNodeDesc::container()
                                        .row()
                                        .width(Dim::percent(100.0))
                                        .gap(24.0)
                                        .align(Align::FlexStart)
                                };
                                split_desc.min_width = Dim::px(0.0);

                                row.container(mix_key(mod_key, 0x310), split_desc, |split| {
                                    let mut controls_desc = RawNodeDesc::container()
                                        .column()
                                        .gap(12.0)
                                        .align(Align::Stretch);
                                    if stacked_preview {
                                        controls_desc = controls_desc.width(Dim::percent(100.0));
                                    } else {
                                        controls_desc.flex_grow = 1.0;
                                        controls_desc.flex_shrink = 1.0;
                                    }
                                    controls_desc.min_width = Dim::px(0.0);

                                    split.container(
                                        mix_key(mod_key, 0x311),
                                        controls_desc,
                                        |controls| {
                                            let mut scale_row_desc = RawNodeDesc::container()
                                                .row()
                                                .width(Dim::percent(100.0))
                                                .gap(12.0)
                                                .align(Align::Center);
                                            scale_row_desc.min_width = Dim::px(0.0);
                                            controls.container(
                                                mix_key(mod_key, 0x312),
                                                scale_row_desc,
                                                |scale_row| {
                                                    let mut text_col_desc =
                                                        RawNodeDesc::container()
                                                            .column()
                                                            .gap(2.0)
                                                            .align(Align::Stretch);
                                                    text_col_desc.flex_grow = 1.0;
                                                    text_col_desc.flex_shrink = 1.0;
                                                    text_col_desc.min_width = Dim::px(0.0);
                                                    scale_row.container(
                                                        mix_key(mod_key, 0x313),
                                                        text_col_desc,
                                                        |text_col| {
                                                            text_col.text_primary(
                                                                mix_key(mod_key, 0x314),
                                                                strings.corner_radius_scale_label,
                                                                typography::font_size::BODY,
                                                                typography::weight::REGULAR,
                                                            );
                                                            text_col.text_muted_wrap(
                                                            mix_key(mod_key, 0x315),
                                                            strings.corner_radius_scale_description,
                                                            TextStyle::sized(
                                                                typography::font_size::CAPTION,
                                                            ),
                                                        );
                                                        },
                                                    );
                                                    let options = vec![
                                                        strings.corner_scale_none.to_owned(),
                                                        strings.corner_scale_compact.to_owned(),
                                                        strings.corner_scale_standard.to_owned(),
                                                        strings.corner_scale_generous.to_owned(),
                                                    ];
                                                    let selected =
                                                        match corner_settings.radius_scale {
                                                            CornerRadiusScale::None => 0,
                                                            CornerRadiusScale::Compact => 1,
                                                            CornerRadiusScale::Standard => 2,
                                                            CornerRadiusScale::Generous => 3,
                                                        };
                                                    let mut desc =
                                                        SelectDesc::new(Rect::ZERO, options);
                                                    desc.initial_selection = Some(selected);
                                                    let is_sharp_preset = matches!(
                                                        corner_settings.preset,
                                                        CornerPreset::Sharp
                                                    );
                                                    scale_row.unscoped(|u| {
                                                        if is_sharp_preset {
                                                            for idx in 0..desc.options.len() {
                                                                desc = desc
                                                                    .with_disabled_option_reason(
                                                                        idx,
                                                                        strings
                                                                            .corner_preview_sharp_readout,
                                                                    );
                                                            }
                                                            u.add(
                                                                SETTINGS_SELECT_CORNER_SCALE_KEY,
                                                                DisabledAwareWidget {
                                                                    inner: desc,
                                                                    disabled: true,
                                                                },
                                                            );
                                                            u.tooltip_for(
                                                                SETTINGS_SELECT_CORNER_SCALE_KEY,
                                                                TooltipDesc::labeled(
                                                                    Rect::ZERO,
                                                                    Rect::ZERO,
                                                                    strings
                                                                        .corner_preview_sharp_readout,
                                                                ),
                                                            );
                                                        } else {
                                                            u.select_action(
                                                            SETTINGS_SELECT_CORNER_SCALE_KEY,
                                                            desc,
                                                            |idx| {
                                                                let scale = match idx {
                                                                    0 => CornerRadiusScale::None,
                                                                    1 => CornerRadiusScale::Compact,
                                                                    3 => CornerRadiusScale::Generous,
                                                                    _ => CornerRadiusScale::Standard,
                                                                };
                                                                SettingsEvent::CornerRadiusScaleChanged(
                                                                    scale,
                                                                )
                                                            },
                                                        );
                                                        }
                                                    });
                                                },
                                            );

                                            controls.col_stretch(
                                                mix_key(mod_key, 0x320),
                                                6.0,
                                                |inner| {
                                                    let readout = if corner_settings.is_sharp() {
                                                        format!(
                                                            "{} — {}",
                                                            strings.corner_curvature_label,
                                                            strings.corner_preview_sharp_readout
                                                        )
                                                    } else {
                                                        format!(
                                                            "{} — n = {:.2} · CSS superellipse({:.2})",
                                                            strings.corner_curvature_label,
                                                            effective_n,
                                                            css_k
                                                        )
                                                    };
                                                    inner.text_muted_wrap(
                                                        mix_key(mod_key, 0x321),
                                                        readout,
                                                        TextStyle::sized(
                                                            typography::font_size::CAPTION,
                                                        ),
                                                    );
                                                    inner.unscoped(|u| {
                                                        let slider = SliderDesc::new(
                                                            Rect::ZERO,
                                                            strings.corner_curvature_label,
                                                            effective_n,
                                                            1.0,
                                                            10.0,
                                                        )
                                                        .with_step(0.1);
                                                        if corner_settings.is_sharp() {
                                                            u.add(
                                                                SETTINGS_SLIDER_CORNER_N_KEY,
                                                                DisabledAwareWidget {
                                                                    inner: slider,
                                                                    disabled: true,
                                                                },
                                                            );
                                                            u.tooltip_for(
                                                                SETTINGS_SLIDER_CORNER_N_KEY,
                                                                TooltipDesc::labeled(
                                                                    Rect::ZERO,
                                                                    Rect::ZERO,
                                                                    strings
                                                                        .corner_preview_sharp_readout,
                                                                ),
                                                            );
                                                        } else {
                                                            u.slider_action(
                                                                SETTINGS_SLIDER_CORNER_N_KEY,
                                                                slider,
                                                                SettingsEvent::CornerCustomNChanged,
                                                            );
                                                        }
                                                    });
                                                },
                                            );

                                            controls.text_muted_wrap(
                                                mix_key(mod_key, 0x330),
                                                strings.corner_curvature_note,
                                                TextStyle::sized(typography::font_size::CAPTION),
                                            );
                                        },
                                    );

                                    let mut preview_col_desc = RawNodeDesc::container()
                                        .column()
                                        .gap(6.0)
                                        .align(Align::Stretch);
                                    if stacked_preview {
                                        preview_col_desc =
                                            preview_col_desc.width(Dim::percent(100.0));
                                    } else {
                                        preview_col_desc =
                                            preview_col_desc.width(Dim::px(preview_w));
                                        preview_col_desc.flex_shrink = 0.0;
                                    }
                                    preview_col_desc.min_width = Dim::px(0.0);

                                    split.container(
                                        mix_key(mod_key, 0x340),
                                        preview_col_desc,
                                        |preview_col| {
                                            preview_col.text_primary(
                                                mix_key(mod_key, 0x341),
                                                strings.corner_preview_title,
                                                typography::font_size::CAPTION,
                                                typography::weight::SEMIBOLD,
                                            );
                                            preview_col.unscoped(|u| {
                                                let mut preview_layout = RawNodeDesc::container()
                                                    .size(preview_w, preview_h)
                                                    .pointer_through();
                                                preview_layout.flex_shrink = 0.0;
                                                u.corner_preview_with_layout(
                                                    SETTINGS_CORNER_PREVIEW_KEY,
                                                    preview_layout,
                                                    preview_desc,
                                                );
                                            });
                                            preview_col.text_muted_wrap(
                                                mix_key(mod_key, 0x342),
                                                preview_readout,
                                                TextStyle::sized(typography::font_size::CAPTION),
                                            );
                                            if let Some(legend) = preview_legend {
                                                preview_col.text_muted_wrap(
                                                    mix_key(mod_key, 0x343),
                                                    legend,
                                                    TextStyle::sized(
                                                        typography::font_size::CAPTION,
                                                    ),
                                                );
                                            }
                                        },
                                    );
                                });
                            });
                        },
                    );
                });
            });

            stack.custom_row(mix_key(mod_key, 0x057a_c405), |col| {
                let outline_focus = store_outline_focus_settings(store);
                let outline_metrics = outline_focus.metrics();
                let effective_policy = outline_focus.effective_focus_visual_policy();
                let current_width = outline_metrics.selection_outline_width;
                let current_gap = outline_metrics.outset_gap;
                let policy_label = match effective_policy {
                    FocusVisualPolicy::Auto | FocusVisualPolicy::Never => strings.focus_policy_auto,
                    FocusVisualPolicy::Always => strings.focus_policy_always,
                };
                let outline_focus_summary =
                    format!("{current_width:.1}px · {current_gap:.1}px · {policy_label}");
                let outline_focus_expanded = view_state
                    .is_section_expanded(BuiltinExpander::OutlineFocus.section_id())
                    || view_state.highlighted_item_id.as_deref().is_some_and(|id| {
                        matches!(
                            id,
                            "appearance.outline_focus"
                                | "appearance.outline_primary_width"
                                | "appearance.outline_primary_width.custom"
                                | "appearance.outline_outset_gap"
                                | "appearance.outline_outset_gap.custom"
                                | "appearance.focus_visual_policy"
                        )
                    });

                col.unscoped(|ui| {
                    ui.settings_expander_with_icon_slot(
                        BuiltinExpander::OutlineFocus.action_key(),
                        SettingsIconSlot::fluent(FluentIcon::SelectAll),
                        strings.outline_focus_label,
                        outline_focus_summary,
                        outline_focus_expanded,
                        |card| {
                            let width_preset_idx =
                                match_outline_primary_width_preset(current_width);
                            let show_custom_width = view_state.outline_primary_width_custom_active
                                || width_preset_idx.is_none();
                            let width_selected_idx = if show_custom_width {
                                OUTLINE_PRIMARY_WIDTH_PRESETS.len()
                            } else {
                                width_preset_idx.unwrap_or(0)
                            };

                            card.row_highlighted(
                                mix_key(mod_key, 0x511),
                                strings.outline_primary_width_label,
                                strings.outline_primary_width_description,
                                hl("appearance.outline_primary_width"),
                                |right, _| {
                                    let mut options: Vec<String> = OUTLINE_PRIMARY_WIDTH_PRESETS
                                        .iter()
                                        .map(|&preset_w| format!("{preset_w:.1}px"))
                                        .collect();
                                    options.push(strings.outline_preset_custom.to_owned());
                                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                                    desc.initial_selection = Some(width_selected_idx);
                                    right.unscoped(|u| {
                                        u.select(SETTINGS_SELECT_OUTLINE_WIDTH_KEY, desc);
                                    });
                                },
                            );

                            if show_custom_width {
                                let width_readout = format!(
                                    "{:.2}px · {} {:.2}px · {} {:.2} / {:.2}px",
                                    current_width,
                                    strings.outline_light_focus_hint,
                                    outline_metrics.light_focus_outline_width,
                                    strings.outline_focus_ring_hint,
                                    outline_metrics.focus_ring_outer_width,
                                    outline_metrics.focus_ring_inner_width,
                                );
                                card.row_highlighted(
                                    mix_key(mod_key, 0x512),
                                    strings.outline_primary_width_custom_label,
                                    width_readout,
                                    hl("appearance.outline_primary_width.custom"),
                                    |right, _| {
                                        right.row_start(mix_key(mod_key, 0x513), 8.0, |ctrls| {
                                            ctrls.text_muted(
                                                mix_key(mod_key, 0x514),
                                                format!("{current_width:.2}px"),
                                                typography::font_size::BODY,
                                            );
                                            ctrls.unscoped(|u| {
                                                let slider = SliderDesc::new(
                                                    Rect::ZERO,
                                                    strings.outline_primary_width_label,
                                                    current_width,
                                                    MIN_OUTLINE_PRIMARY_WIDTH,
                                                    MAX_OUTLINE_PRIMARY_WIDTH,
                                                )
                                                .with_step(0.25);
                                                u.slider_action(
                                                    SETTINGS_SLIDER_OUTLINE_WIDTH_KEY,
                                                    slider,
                                                    SettingsEvent::OutlinePrimaryWidthChanged,
                                                );
                                            });
                                        });
                                    },
                                );
                            }

                            let gap_preset_idx = match_outline_outset_gap_preset(current_gap);
                            let show_custom_gap = view_state.outline_outset_gap_custom_active
                                || gap_preset_idx.is_none();
                            let gap_selected_idx = if show_custom_gap {
                                OUTLINE_OUTSET_GAP_PRESETS.len()
                            } else {
                                gap_preset_idx.unwrap_or(0)
                            };

                            card.row_highlighted(
                                mix_key(mod_key, 0x521),
                                strings.outline_outset_gap_label,
                                strings.outline_outset_gap_description,
                                hl("appearance.outline_outset_gap"),
                                |right, _| {
                                    let mut options: Vec<String> = OUTLINE_OUTSET_GAP_PRESETS
                                        .iter()
                                        .map(|&preset_g| format!("{preset_g:.1}px"))
                                        .collect();
                                    options.push(strings.outline_preset_custom.to_owned());
                                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                                    desc.initial_selection = Some(gap_selected_idx);
                                    right.unscoped(|u| {
                                        u.select(SETTINGS_SELECT_OUTLINE_GAP_KEY, desc);
                                    });
                                },
                            );

                            if show_custom_gap {
                                let gap_readout = if current_gap <= 0.01 {
                                    format!(
                                        "{current_gap:.2}px ({})",
                                        strings.outline_gap_flush_hint
                                    )
                                } else {
                                    format!("{current_gap:.2}px")
                                };
                                card.row_highlighted(
                                    mix_key(mod_key, 0x522),
                                    strings.outline_outset_gap_custom_label,
                                    gap_readout,
                                    hl("appearance.outline_outset_gap.custom"),
                                    |right, _| {
                                        right.row_start(mix_key(mod_key, 0x523), 8.0, |ctrls| {
                                            ctrls.text_muted(
                                                mix_key(mod_key, 0x524),
                                                format!("{current_gap:.2}px"),
                                                typography::font_size::BODY,
                                            );
                                            ctrls.unscoped(|u| {
                                                let slider = SliderDesc::new(
                                                    Rect::ZERO,
                                                    strings.outline_outset_gap_label,
                                                    current_gap,
                                                    MIN_OUTLINE_OUTSET_GAP,
                                                    MAX_OUTLINE_OUTSET_GAP,
                                                )
                                                .with_step(0.25);
                                                u.slider_action(
                                                    SETTINGS_SLIDER_OUTLINE_GAP_KEY,
                                                    slider,
                                                    SettingsEvent::OutlineOutsetGapChanged,
                                                );
                                            });
                                        });
                                    },
                                );
                            }

                            card.row_highlighted(
                                mix_key(mod_key, 0x531),
                                strings.focus_visual_policy_label,
                                strings.focus_visual_policy_description,
                                hl("appearance.focus_visual_policy"),
                                |right, _| {
                                    let options = vec![
                                        strings.focus_policy_auto.to_owned(),
                                        strings.focus_policy_always.to_owned(),
                                    ];
                                    let selected = match effective_policy {
                                        FocusVisualPolicy::Auto | FocusVisualPolicy::Never => 0,
                                        FocusVisualPolicy::Always => 1,
                                    };
                                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                                    desc.initial_selection = Some(selected);
                                    right.unscoped(|u| {
                                        u.select_action(
                                            SETTINGS_SELECT_FOCUS_POLICY_KEY,
                                            desc,
                                            |idx| {
                                                let policy = match idx {
                                                    1 => FocusVisualPolicy::Always,
                                                    _ => FocusVisualPolicy::Auto,
                                                };
                                                SettingsEvent::FocusVisualPolicyChanged(policy)
                                            },
                                        );
                                    });
                                },
                            );
                        },
                    );
                });
            });

            stack.custom_row(mix_key(mod_key, 0x057a_c406), |col| {
                col.settings_card_group(mix_key(mod_key, 0x60), |group| {
                    let tab_sizing = store_tab_sizing(store);
                    group.card_highlighted(
                        mix_key(mod_key, 0x61),
                        SettingsIconSlot::fluent(FluentIcon::Window),
                        strings.tab_width_mode_label,
                        strings.tab_width_mode_description,
                        hl("appearance.tab_sizing"),
                        |right, _| {
                            let options = vec![
                                strings.tab_width_mode_adaptive.to_owned(),
                                strings.tab_width_mode_fixed.to_owned(),
                            ];
                            let selected = match tab_sizing.mode {
                                TabWidthModePreference::Adaptive => 0,
                                TabWidthModePreference::Fixed => 1,
                            };
                            let mut desc = SelectDesc::new(Rect::ZERO, options);
                            desc.initial_selection = Some(selected);
                            right.unscoped(|u| {
                                u.select_action(SETTINGS_SELECT_TAB_WIDTH_MODE_KEY, desc, |idx| {
                                    let mode = match idx {
                                        1 => TabWidthModePreference::Fixed,
                                        _ => TabWidthModePreference::Adaptive,
                                    };
                                    SettingsEvent::TabWidthModeChanged(mode)
                                });
                            });
                        },
                    );

                    if tab_sizing.mode == TabWidthModePreference::Fixed {
                        let fixed_width = tab_sizing.clamped_fixed_width();
                        let fixed_width_dp = fixed_width.round() as u32;
                        group.card_highlighted(
                            mix_key(mod_key, 0x62),
                            SettingsIconSlot::fluent(FluentIcon::Window),
                            strings.tab_fixed_width_label,
                            strings.tab_fixed_width_description,
                            hl("appearance.tab_sizing.fixed_width"),
                            |right, _| {
                                right.row_start(mix_key(mod_key, 0x63), 8.0, |ctrls| {
                                    ctrls.text_muted(
                                        mix_key(mod_key, 0x64),
                                        format!("{fixed_width_dp} dp"),
                                        typography::font_size::BODY,
                                    );
                                    ctrls.unscoped(|u| {
                                        let slider = SliderDesc::new(
                                            Rect::ZERO,
                                            "",
                                            fixed_width,
                                            MIN_TAB_FIXED_WIDTH,
                                            MAX_TAB_FIXED_WIDTH,
                                        )
                                        .with_step(TAB_FIXED_WIDTH_UI_STEP_DP);
                                        u.slider_action(
                                            SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY,
                                            slider,
                                            |val| {
                                                let clamped = if val.is_finite() {
                                                    val.clamp(
                                                        MIN_TAB_FIXED_WIDTH,
                                                        MAX_TAB_FIXED_WIDTH,
                                                    )
                                                } else {
                                                    unbound_theme::DEFAULT_TAB_FIXED_WIDTH
                                                };
                                                SettingsEvent::TabFixedWidthChanged(clamped)
                                            },
                                        );
                                    });
                                });
                            },
                        );
                    }
                });
            });

            stack.custom_row(mix_key(mod_key, 0x057a_c407), |col| {
                let os_reduced = config
                    .system_reduced_motion
                    .unwrap_or_else(unbound_platform::prefers_reduced_motion);
                let master_enabled = store_motion_settings(store).enabled;
                let reduced_active = master_enabled
                    && store_motion_settings(store).effective_reduced_motion(os_reduced);
                let animations_subtitle = if !master_enabled {
                    strings.animations_status_off.to_owned()
                } else if reduced_active {
                    match store_motion_settings(store).reduced_motion {
                        ReducedMotionMode::AlwaysOn => {
                            strings.animations_status_reduced_on.to_owned()
                        }
                        ReducedMotionMode::FollowSystem | ReducedMotionMode::AlwaysOff => {
                            strings.animations_status_reduced_system.to_owned()
                        }
                    }
                } else {
                    format!(
                        "{} · {}",
                        strings.animations_status_enabled,
                        format_animation_speed_label(store_motion_settings(store).animation_speed)
                    )
                };
                let animations_expanded = view_state
                    .is_section_expanded(BuiltinExpander::Animations.section_id())
                    || view_state.highlighted_item_id.as_deref().is_some_and(|id| {
                        id == "appearance.animations" || id.starts_with("appearance.animations.")
                    });
                let speed_options: Vec<String> = ANIMATION_SPEED_PRESETS
                    .iter()
                    .map(|&speed| format_animation_speed_label(speed))
                    .collect();
                let master_disabled = !master_enabled;
                let controls_disabled = master_disabled || reduced_active;

                col.unscoped(|ui| {
                    ui.settings_expander_with_header_control_and_icon_slot(
                        BuiltinExpander::Animations.action_key(),
                        SettingsIconSlot::fluent(FluentIcon::Sparkles),
                        strings.animations_label,
                        animations_subtitle,
                        animations_expanded,
                        |header_right| {
                            let mut next_motion = store_motion_settings(store);
                            next_motion.enabled = !master_enabled;
                            header_right.unscoped(|u| {
                                u.bind_action(
                                    SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY,
                                    SettingsEvent::MotionChanged(next_motion),
                                );
                                u.switch(
                                    SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY,
                                    SwitchDesc::labeled("", master_enabled)
                                        .with_state_labels(strings.toggle_on, strings.toggle_off),
                                );
                            });
                        },
                        |card| {
                            card.row_highlighted(
                                mix_key(mod_key, 0x41),
                                strings.reduced_motion_label,
                                "",
                                hl("appearance.animations.reduced_motion"),
                                |right, _| {
                                    let options = vec![
                                        strings.reduced_motion_system.to_owned(),
                                        strings.reduced_motion_on.to_owned(),
                                        strings.reduced_motion_off.to_owned(),
                                    ];
                                    let selected = match store_motion_settings(store).reduced_motion
                                    {
                                        ReducedMotionMode::FollowSystem => 0,
                                        ReducedMotionMode::AlwaysOn => 1,
                                        ReducedMotionMode::AlwaysOff => 2,
                                    };
                                    let mut desc = SelectDesc::new(Rect::ZERO, options);
                                    desc.initial_selection = Some(selected);
                                    let base_motion = store_motion_settings(store);
                                    right.unscoped(|u| {
                                        if master_disabled {
                                            u.add(
                                                SETTINGS_SELECT_REDUCED_MOTION_KEY,
                                                DisabledAwareWidget {
                                                    inner: desc,
                                                    disabled: true,
                                                },
                                            );
                                        } else {
                                            u.select_action(
                                                SETTINGS_SELECT_REDUCED_MOTION_KEY,
                                                desc,
                                                move |idx| {
                                                    let mode = match idx {
                                                        1 => ReducedMotionMode::AlwaysOn,
                                                        2 => ReducedMotionMode::AlwaysOff,
                                                        _ => ReducedMotionMode::FollowSystem,
                                                    };
                                                    SettingsEvent::MotionChanged(MotionSettings {
                                                        reduced_motion: mode,
                                                        ..base_motion.clone()
                                                    })
                                                },
                                            );
                                        }
                                    });
                                },
                            );

                            card.row_highlighted(
                                mix_key(mod_key, 0x42),
                                strings.animation_speed_label,
                                "",
                                hl("appearance.animations.speed"),
                                |right, _| {
                                    let selected = nearest_preset_index(
                                        &ANIMATION_SPEED_PRESETS,
                                        store_motion_settings(store).animation_speed,
                                    );
                                    let mut desc =
                                        SelectDesc::new(Rect::ZERO, speed_options.clone());
                                    desc.initial_selection = Some(selected);
                                    let base_motion = store_motion_settings(store);
                                    right.unscoped(|u| {
                                        if controls_disabled {
                                            u.add(
                                                SETTINGS_SELECT_ANIM_SPEED_KEY,
                                                DisabledAwareWidget {
                                                    inner: desc,
                                                    disabled: true,
                                                },
                                            );
                                        } else {
                                            u.select_action(
                                                SETTINGS_SELECT_ANIM_SPEED_KEY,
                                                desc,
                                                move |idx| {
                                                    let speed = ANIMATION_SPEED_PRESETS
                                                        .get(idx)
                                                        .copied()
                                                        .unwrap_or(1.0);
                                                    SettingsEvent::MotionChanged(MotionSettings {
                                                        animation_speed: speed,
                                                        ..base_motion.clone()
                                                    })
                                                },
                                            );
                                        }
                                    });
                                },
                            );

                            let categories = [
                                (
                                    unbound_anim::MotionCategory::Movement,
                                    0x43_u64,
                                    "appearance.animations.movement",
                                    strings.motion_cat_movement_label,
                                ),
                                (
                                    unbound_anim::MotionCategory::SurfaceFade,
                                    0x44_u64,
                                    "appearance.animations.surface_fade",
                                    strings.motion_cat_surface_fade_label,
                                ),
                                (
                                    unbound_anim::MotionCategory::Scrolling,
                                    0x45_u64,
                                    "appearance.animations.scrolling",
                                    strings.motion_cat_scrolling_label,
                                ),
                                (
                                    unbound_anim::MotionCategory::Decorative,
                                    0x46_u64,
                                    "appearance.animations.decorative",
                                    strings.motion_cat_decorative_label,
                                ),
                                (
                                    unbound_anim::MotionCategory::LayoutTransition,
                                    0x47_u64,
                                    "appearance.animations.layout_transition",
                                    strings.motion_cat_layout_transition_label,
                                ),
                            ];

                            for (category, row_salt, item_id, label) in categories {
                                let cat_cfg = store_motion_settings(store).categories.get(category);
                                let select_disabled = controls_disabled || !cat_cfg.enabled;
                                let switch_disabled = controls_disabled;
                                let select_key = settings_motion_category_speed_key(category);
                                let switch_key = settings_motion_category_toggle_key(category);
                                let subtitle =
                                    if category == unbound_anim::MotionCategory::Decorative {
                                        strings.motion_cat_decorative_subtitle
                                    } else {
                                        ""
                                    };

                                card.row_highlighted(
                                    mix_key(mod_key, row_salt),
                                    label,
                                    subtitle,
                                    hl(item_id),
                                    |right, _| {
                                        let mut cat_options =
                                            Vec::with_capacity(ANIMATION_SPEED_PRESETS.len() + 1);
                                        cat_options.push(
                                            strings.animation_speed_follow_default.to_owned(),
                                        );
                                        cat_options.extend(speed_options.iter().cloned());
                                        let selected = match cat_cfg.speed_scale {
                                            None => 0,
                                            Some(s) => {
                                                nearest_preset_index(&ANIMATION_SPEED_PRESETS, s)
                                                    + 1
                                            }
                                        };
                                        let mut select_desc =
                                            SelectDesc::new(Rect::ZERO, cat_options);
                                        select_desc.initial_selection = Some(selected);
                                        let base_motion_sel = store_motion_settings(store);

                                        let mut next_motion_sw = store_motion_settings(store);
                                        next_motion_sw.categories.get_mut(category).enabled =
                                            !cat_cfg.enabled;
                                        let switch_desc = SwitchDesc::labeled("", cat_cfg.enabled)
                                            .with_state_labels(
                                                strings.toggle_on,
                                                strings.toggle_off,
                                            );

                                        right.unscoped(|u| {
                                            if select_disabled {
                                                u.add(
                                                    select_key,
                                                    DisabledAwareWidget {
                                                        inner: select_desc,
                                                        disabled: true,
                                                    },
                                                );
                                            } else {
                                                u.select_action(
                                                    select_key,
                                                    select_desc,
                                                    move |idx| {
                                                        let mut next = base_motion_sel.clone();
                                                        next.categories
                                                            .get_mut(category)
                                                            .speed_scale = if idx == 0 {
                                                            None
                                                        } else {
                                                            ANIMATION_SPEED_PRESETS
                                                                .get(idx - 1)
                                                                .copied()
                                                        };
                                                        SettingsEvent::MotionChanged(next)
                                                    },
                                                );
                                            }

                                            if switch_disabled {
                                                u.add(
                                                    switch_key,
                                                    DisabledAwareWidget {
                                                        inner: switch_desc,
                                                        disabled: true,
                                                    },
                                                );
                                            } else {
                                                u.bind_action(
                                                    switch_key,
                                                    SettingsEvent::MotionChanged(next_motion_sw),
                                                );
                                                u.switch(switch_key, switch_desc);
                                            }
                                        });
                                    },
                                );
                            }
                        },
                    );
                });
            });
        },
    );

    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleExtraOptions(BuiltinSettingsModule::Appearance),
        store,
    );
    hooks.render_slot(
        page,
        SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Appearance),
        store,
    );
}

fn format_animation_speed_label(speed: f32) -> String {
    let hundredths = (speed * 100.0).round() as i32;
    if hundredths % 10 == 0 {
        format!("{speed:.1}x")
    } else {
        format!("{speed:.2}x")
    }
}

fn floating_tint_preset_label(preset: FloatingTintPreset, is_zh: bool) -> &'static str {
    if is_zh {
        match preset {
            FloatingTintPreset::Obsidian => "曜石",
            FloatingTintPreset::DeepClear => "深透",
            FloatingTintPreset::UltraClear => "极透",
            FloatingTintPreset::HighContrastGlass => "高对比玻璃",
            FloatingTintPreset::CoolSlate => "冷灰",
            FloatingTintPreset::WarmPaper => "暖纸",
        }
    } else {
        match preset {
            FloatingTintPreset::Obsidian => "Obsidian",
            FloatingTintPreset::DeepClear => "Deep Clear",
            FloatingTintPreset::UltraClear => "Ultra Clear",
            FloatingTintPreset::HighContrastGlass => "High Contrast Glass",
            FloatingTintPreset::CoolSlate => "Cool Slate",
            FloatingTintPreset::WarmPaper => "Warm Paper",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_accent_context_menu_key_is_distinct_from_clear_and_swatches() {
        let s0 = encode_action_key(KIND_ACCENT_RECENT, 0);
        let s1 = encode_action_key(KIND_ACCENT_RECENT, 1);
        assert_ne!(s0, s1);
        assert_ne!(s0, SETTINGS_ACCENT_RECENT_CLEAR_KEY);
        assert_ne!(SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY, s0);
        assert_ne!(
            SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY,
            SETTINGS_ACCENT_RECENT_CLEAR_KEY
        );
    }

    #[test]
    fn recent_accent_context_menu_target_resolution_and_drift_protection() {
        use crate::event::{
            activate_recent_accent_context_menu_action, open_recent_accent_context_menu,
            resolve_recent_accent_context_target,
        };
        use crate::state::store_restore_recent_accent_colors;
        use unbound_math::Vec2;

        let mut store = SettingsStore::default();
        store_restore_recent_accent_colors(&mut store, &[0x112233, 0x445566]);

        let k0 = encode_action_key(KIND_ACCENT_RECENT, 0);
        let k1 = encode_action_key(KIND_ACCENT_RECENT, 1);
        let k_oob = encode_action_key(KIND_ACCENT_RECENT, 2);

        assert_eq!(
            resolve_recent_accent_context_target(k0, &store),
            Some((0, 0x112233))
        );
        assert_eq!(
            resolve_recent_accent_context_target(k1, &store),
            Some((1, 0x445566))
        );
        assert_eq!(resolve_recent_accent_context_target(k_oob, &store), None);
        assert_eq!(
            resolve_recent_accent_context_target(SETTINGS_ACCENT_RECENT_CLEAR_KEY, &store),
            None
        );

        let mut view_state = SettingsViewState::default();
        open_recent_accent_context_menu(
            &mut view_state,
            (1, 0x445566),
            Vec2::new(10.0, 20.0),
            Some(k1),
        );
        assert!(view_state.accent_recent_context_menu.is_open());
        assert_eq!(
            activate_recent_accent_context_menu_action(&mut view_state, &store, 0),
            Some(SettingsEvent::RecentAccentColorRemoved { index: 1 })
        );
        assert!(!view_state.accent_recent_context_menu.is_open());
        assert_eq!(view_state.accent_recent_context_target, None);

        open_recent_accent_context_menu(
            &mut view_state,
            (0, 0x112233),
            Vec2::new(10.0, 20.0),
            Some(k0),
        );
        assert_eq!(
            activate_recent_accent_context_menu_action(&mut view_state, &store, 1),
            None
        );
        assert!(!view_state.accent_recent_context_menu.is_open());

        open_recent_accent_context_menu(
            &mut view_state,
            (0, 0x112233),
            Vec2::new(10.0, 20.0),
            Some(k0),
        );
        store_restore_recent_accent_colors(&mut store, &[0x998877, 0x112233]);
        assert_eq!(
            activate_recent_accent_context_menu_action(&mut view_state, &store, 0),
            None
        );
        assert!(!view_state.accent_recent_context_menu.is_open());
        assert_eq!(view_state.accent_recent_context_target, None);
    }

    #[test]
    fn recent_accent_and_sidebar_context_menus_are_mutually_exclusive() {
        use crate::event::open_recent_accent_context_menu;
        use crate::reorder::{SettingsSidebarReorderOps, SidebarContextTarget};
        use unbound_math::Vec2;

        let mut view_state = SettingsViewState::default();
        let cfg = SettingsViewConfig::default();

        assert!(SettingsSidebarReorderOps::open_context_menu(
            &mut view_state,
            SidebarContextTarget::Item {
                module_id: "appearance".to_owned(),
                in_group: false,
            },
            Vec2::new(20.0, 40.0),
            None,
            &cfg,
        ));
        assert!(view_state.sidebar_reorder.context_menu.is_open());

        open_recent_accent_context_menu(
            &mut view_state,
            (0, 0x0078D4),
            Vec2::new(100.0, 120.0),
            None,
        );
        assert!(view_state.accent_recent_context_menu.is_open());
        assert!(!view_state.sidebar_reorder.context_menu.is_open());

        assert!(SettingsSidebarReorderOps::open_context_menu(
            &mut view_state,
            SidebarContextTarget::Item {
                module_id: "appearance".to_owned(),
                in_group: false,
            },
            Vec2::new(20.0, 40.0),
            None,
            &cfg,
        ));
        assert!(view_state.sidebar_reorder.context_menu.is_open());
        assert!(!view_state.accent_recent_context_menu.is_open());
        assert_eq!(view_state.accent_recent_context_target, None);
    }

    #[test]
    fn recent_accent_escape_dismisses_menu_and_delete_removes_focused_swatch() {
        use crate::event::open_recent_accent_context_menu;
        use crate::module::SettingsRegistry;
        use crate::state::store_restore_recent_accent_colors;
        use crate::view::{NoopSettingsHooks, SettingsActionDecoder, SettingsKeyOutcome};
        use unbound_app::i18n::Locale;
        use unbound_app::{
            AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome,
            Modifiers, ViewBuilder,
        };
        use unbound_math::Vec2;

        struct RecentAccentFocusApp;
        impl Application for RecentAccentFocusApp {
            type State = (SettingsStore, SettingsViewState, SettingsRegistry);

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
                let mut store = SettingsStore::default();
                store_restore_recent_accent_colors(&mut store, &[0x112233, 0x445566]);
                let mut vs = SettingsViewState {
                    active_module: crate::module::SettingsModuleId::Builtin(
                        BuiltinSettingsModule::Appearance,
                    ),
                    ..SettingsViewState::default()
                };
                vs.expanded_sections.insert("appearance.accent".to_owned());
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
                    0x2781_0001,
                    &SettingsViewConfig::default(),
                    &state.0,
                    &mut vs,
                    &state.2,
                    &mut hooks,
                );
            }
        }

        let mut rt = AppRuntime::new(RecentAccentFocusApp, Vec2::new(1280.0, 800.0));
        rt.frame(0.016);
        let mut store = SettingsStore::default();
        store_restore_recent_accent_colors(&mut store, &[0x112233, 0x445566]);
        let mut view_state = rt.state().1.clone();
        let registry = rt.state().2.clone();

        open_recent_accent_context_menu(
            &mut view_state,
            (0, 0x112233),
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
        assert!(!view_state.accent_recent_context_menu.is_open());
        assert_eq!(view_state.accent_recent_context_target, None);

        let k1 = encode_action_key(KIND_ACCENT_RECENT, 1);
        rt.focus_node(Some(k1));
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
                SettingsKeyOutcome::Event(SettingsEvent::RecentAccentColorRemoved { index: 1 })
            );
        }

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

        let mut single_color_store = SettingsStore::default();
        store_restore_recent_accent_colors(&mut single_color_store, &[0x112233]);
        let oob_del = SettingsActionDecoder::handle_key_event_for_state(
            AppKey::Delete,
            Modifiers::default(),
            &single_color_store,
            &mut view_state,
            &registry,
            rt.context(),
            Locale::EnUs,
        );
        assert_eq!(oob_del, SettingsKeyOutcome::Ignored);
    }

    #[test]
    fn format_animation_speed_label_formats_cleanly() {
        assert_eq!(format_animation_speed_label(1.0), "1.0x");
        assert_eq!(format_animation_speed_label(0.75), "0.75x");
    }

    #[test]
    fn appearance_renders_floating_preset_and_subtle_theme_editor_entry() {
        use unbound_app::settings::select_option_key;
        use unbound_app::{
            AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, Locale,
            ViewBuilder,
        };
        use unbound_math::Vec2;
        use unbound_settings_core::SettingsStore;

        use crate::module::{BuiltinSettingsModule, SettingsModuleId, SettingsRegistry};
        use crate::view::{NoopSettingsHooks, SettingsViewConfig, render_settings_view};

        struct AppearanceThemeEntryApp;

        impl Application for AppearanceThemeEntryApp {
            type State = (SettingsStore, SettingsViewState, SettingsRegistry);

            fn init(&mut self, _: &mut AppContext) -> Self::State {
                let store = SettingsStore::default();
                let view_state = SettingsViewState {
                    active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
                    ..SettingsViewState::default()
                };
                let registry = SettingsRegistry::with_default_modules();
                (store, view_state, registry)
            }

            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let mut vs = state.1.clone();
                let mut hooks = NoopSettingsHooks;
                let config = SettingsViewConfig::new(Locale::ZhCn);
                render_settings_view(
                    ui,
                    0x5E77_A101,
                    &config,
                    &state.0,
                    &mut vs,
                    &state.2,
                    &mut hooks,
                );
            }
        }

        let mut rt = AppRuntime::new(AppearanceThemeEntryApp, Vec2::new(1280.0, 1000.0));
        rt.frame(0.016);
        assert!(
            rt.widget_rect(SETTINGS_SELECT_FLOATING_THEME_PRESET_KEY)
                .is_some(),
            "floating theme preset select must render on appearance page"
        );
        assert!(
            rt.widget_rect(SETTINGS_THEME_EDITOR_OPEN_KEY).is_some(),
            "subtle theme editor entry button must render on appearance page"
        );
        assert_eq!(
            rt.context()
                .take_action::<SettingsEvent>(SETTINGS_THEME_EDITOR_OPEN_KEY),
            Some(SettingsEvent::ThemeEditorOpenRequested)
        );
        assert_eq!(
            rt.context().take_action::<SettingsEvent>(select_option_key(
                SETTINGS_SELECT_FLOATING_THEME_PRESET_KEY,
                1
            )),
            Some(SettingsEvent::FloatingThemePresetSelected(
                FloatingTintPreset::DeepClear
            ))
        );
    }
}
