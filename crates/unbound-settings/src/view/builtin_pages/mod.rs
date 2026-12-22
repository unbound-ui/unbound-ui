//! 既有 8 大内置设置模块页面渲染器集合与共享实时预览组件。

pub(super) mod appearance;
pub(super) mod background;
pub(super) mod diagnostics;
pub(super) mod display;
pub(super) mod input_and_search;
pub(super) mod installation;
pub(super) mod language;
pub(super) mod mcp;
pub(super) mod network;
pub(super) mod prompts;
pub(super) mod shortcuts;
pub(super) mod storage;
pub(super) mod system_and_permissions;
pub(super) mod updates;
pub(super) mod workspace;

use accesskit::Role;
use unbound_a11y::{A11yAction, A11yActions, SemanticIntent};
use unbound_abi::{Align, Dim, Edges, NodeFlags, RawNodeDesc};
use unbound_app::settings::SettingsPage;
use unbound_app::{ViewBuilder, mix_key};
use unbound_math::Color;
use unbound_settings_core::SettingsStore;
use unbound_theme::{CornerRole, ThemeKind, ThemePreference, Token, typography};
use unbound_widgets::{PreviewThemeMode, SettingsPreviewCardDesc};

use crate::event::{SettingsEvent, SettingsViewState};
use crate::module::{BuiltinSettingsModule, SettingsRegistry};
use crate::state::{
    store_backdrop_preference, store_background_settings, store_effective_theme_kind,
    store_resolve_accent_color, store_surface_style, store_theme_preference,
};

#[cfg(test)]
use super::NoopSettingsHooks;
use super::keys::*;
use super::{SettingsRenderHooks, SettingsViewConfig};

use self::appearance::render_appearance_module;
use self::background::render_background_module;
use self::diagnostics::render_diagnostics_module;
use self::display::render_display_module;
use self::input_and_search::render_input_and_search_module;
use self::installation::render_installation_module;
use self::language::render_language_module;
use self::mcp::render_mcp_module;
use self::network::render_network_module;
use self::prompts::render_prompts_and_behavior_module;
use self::shortcuts::render_shortcuts_module;
use self::storage::render_storage_module;
use self::system_and_permissions::render_system_and_permissions_module;
use self::updates::render_updates_module;
use self::workspace::render_workspace_module;

pub use self::input_and_search::{
    DRAG_GUARD_ADVANCED_SECTION_ID, render_drag_guard_settings_group,
};
pub use self::shortcuts::{render_shortcuts_manager_content, shortcut_entry_matches_filters};

pub(super) fn build_preview_card_with_mode(
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    theme_mode: PreviewThemeMode,
) -> SettingsPreviewCardDesc {
    let resolved_theme = store_effective_theme_kind(store, config.system_dark);
    let accent_color = store_resolve_accent_color(store, config.system_accent);
    let bg = store_background_settings(store);
    SettingsPreviewCardDesc::new(resolved_theme, accent_color)
        .with_theme_mode(theme_mode)
        .with_background_mode(bg.mode)
        .with_solid_color(Color::from_hex(bg.solid_color))
        .with_transparency(config.system_transparency_enabled)
        .with_surface_style(store_surface_style(store))
        .with_backdrop_kind(store_backdrop_preference(store))
        .with_backdrop_strength(crate::state::store_effective_backdrop_strength(store))
        .with_live_motion(bg.live_motion.clone())
        .with_live_motion_reduced_motion(
            crate::state::store_motion_settings(store)
                .resolve_policy(false)
                .reduced_motion,
        )
        .with_background_fit(bg.fit)
        .with_background_opacity(bg.clamped_opacity())
        .with_show_accent_on_title_bar(store.builtin().appearance.title_bar_accent)
        .with_backdrop_visual(config.preview_backdrop_visual)
        .with_blurred_backdrop_asset(config.preview_blurred_backdrop_asset)
        .with_blur_strength(bg.clamped_blur_strength())
        .with_scrim_strength(bg.clamped_scrim_strength())
}

/// 构造实时同步当前设置状态的 Win11 桌面与窗口预览卡描述符。
pub(super) fn build_preview_card(
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
) -> SettingsPreviewCardDesc {
    let resolved_theme = store_effective_theme_kind(store, config.system_dark);
    build_preview_card_with_mode(config, store, PreviewThemeMode::Single(resolved_theme))
}

/// 声明式渲染外观/背景顶部实时预览卡（供固定顶部吸顶区与宿主自定义设置壳复用）。
pub fn render_settings_preview_card(
    col: &mut ViewBuilder<'_>,
    key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
) {
    col.row_start(mix_key(key, 0x0), 0.0, |row| {
        let mut preview_layout = RawNodeDesc::container();
        preview_layout.width = Dim::px(264.0);
        preview_layout.height = Dim::px(148.0);
        preview_layout.max_width = Dim::percent(100.0);
        preview_layout.flex_shrink = 0.0;
        row.settings_preview_card_with_layout(
            mix_key(key, 0x1),
            preview_layout,
            build_preview_card(config, store),
        );
    });
}

/// crate 内部声明式渲染单内置模块设置卡片（外部统一经 [`render_settings_view`] / `ViewBuilder::settings_system` 接入）。
#[cfg(test)]
pub(crate) fn render_builtin_module_cards(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    module: BuiltinSettingsModule,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
) {
    let mut noop = NoopSettingsHooks;
    col.settings_page_with_width(
        mix_key(root_key, 0x0b17_0001),
        config.max_content_width,
        |page| {
            render_builtin_module_cards_with_hooks(
                page, root_key, module, config, store, view_state, registry, &mut noop,
            );
        },
    );
}

/// crate 内部声明式渲染单内置模块设置卡片，并允许挂载 [`SettingsRenderHooks`] 语义扩展插槽。
#[expect(clippy::too_many_arguments)]
pub(crate) fn render_builtin_module_cards_with_hooks(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    module: BuiltinSettingsModule,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let strings = config.resolved_strings();
    match module {
        BuiltinSettingsModule::Appearance => {
            render_appearance_module(page, root_key, config, store, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::Background => {
            render_background_module(page, root_key, config, store, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::Display => {
            render_display_module(page, root_key, config, store, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::Language => {
            render_language_module(
                page, root_key, config, store, view_state, registry, &strings, hooks,
            );
        }
        BuiltinSettingsModule::Network => {
            render_network_module(
                page,
                root_key,
                store,
                view_state,
                &strings,
                config.locale,
                hooks,
            );
        }
        BuiltinSettingsModule::Updates => {
            render_updates_module(
                page,
                root_key,
                config.max_content_width,
                store,
                view_state,
                registry,
                &strings,
                config.locale,
                hooks,
            );
        }
        BuiltinSettingsModule::PromptsAndBehavior => {
            render_prompts_and_behavior_module(
                page, root_key, config, store, view_state, registry, &strings, hooks,
            );
        }
        BuiltinSettingsModule::Workspace => {
            render_workspace_module(page, root_key, store, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::InputAndSearch => {
            render_input_and_search_module(page, root_key, store, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::Shortcuts => {
            render_shortcuts_module(page, root_key, store, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::Storage => {
            render_storage_module(
                page,
                root_key,
                store,
                view_state,
                registry,
                &strings,
                config.locale,
                hooks,
            );
        }
        BuiltinSettingsModule::Diagnostics => {
            render_diagnostics_module(page, root_key, store, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::Mcp => {
            render_mcp_module(page, root_key, store, view_state, &strings, hooks);
        }
        BuiltinSettingsModule::SystemAndPermissions => {
            render_system_and_permissions_module(
                page, root_key, store, view_state, &strings, hooks,
            );
        }
        BuiltinSettingsModule::Installation => {
            render_installation_module(page, root_key, config, store, view_state, &strings, hooks);
        }
    }
}

/// 渲染外观模块 4 卡片横向单选主题预览选择器（严格顺序：深色 / 浅色 / 高对比 / 跟随系统，窄屏自动折行）。
///
/// 供内置外观模块（[`BuiltinSettingsModule::Appearance`]）与需要独立挂载主题预览选择器的下游设置页直接复用。
pub fn render_theme_preview_card_selector(
    col: &mut ViewBuilder<'_>,
    mod_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    highlighted: bool,
) {
    let strings = config.resolved_strings();
    let selector_key = mix_key(mod_key, 0x100);
    let mut container_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .padding(Edges::ltrb(16.0, 14.0, 16.0, 16.0))
        .gap(12.0)
        .radius(CornerRole::Card.base_radius())
        .fill_token(u32::from(Token::CARD_BG.raw()))
        .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
    if highlighted {
        container_desc = container_desc
            .outline(Token::PRIMARY.raw(), 2.0)
            .outline_elevated(true);
    }
    container_desc.flex_shrink = 0.0;

    col.container(selector_key, container_desc, |section| {
        section.container(
            mix_key(selector_key, 0x1),
            RawNodeDesc::container().column().gap(2.0),
            |head| {
                head.text_primary(
                    mix_key(selector_key, 0x2),
                    strings.theme_label,
                    typography::font_size::BODY,
                    typography::weight::SEMIBOLD,
                );
                head.text_muted(
                    mix_key(selector_key, 0x3),
                    strings.theme_description,
                    typography::font_size::CAPTION,
                );
            },
        );

        let theme_cards = [
            (
                ThemePreference::Dark,
                PreviewThemeMode::Single(ThemeKind::Dark),
                strings.theme_dark,
                SETTINGS_THEME_CARD_DARK_KEY,
            ),
            (
                ThemePreference::Light,
                PreviewThemeMode::Single(ThemeKind::Light),
                strings.theme_light,
                SETTINGS_THEME_CARD_LIGHT_KEY,
            ),
            (
                ThemePreference::HighContrast,
                PreviewThemeMode::Single(ThemeKind::HighContrast),
                strings.theme_high_contrast,
                SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY,
            ),
            (
                ThemePreference::System,
                PreviewThemeMode::TriSplit,
                strings.theme_system,
                SETTINGS_THEME_CARD_SYSTEM_KEY,
            ),
        ];

        section.row_wrap(mix_key(selector_key, 0x10), 12.0, |wrap| {
            for (pref, preview_mode, label, card_key) in theme_cards {
                let selected = store_theme_preference(store) == pref;
                wrap.unscoped(|ui| {
                    let is_hovered = ui.ctx.hovered == Some(card_key);
                    let is_pressed = ui.ctx.pressed == Some(card_key);
                    ui.bind_action(card_key, SettingsEvent::ThemeChanged(pref));
                    let card_intent = SemanticIntent::new(Role::RadioButton, label.to_owned())
                        .with_selected(selected)
                        .with_actions(A11yActions::single(A11yAction::Click));

                    let fill_token = if selected {
                        Token::PRIMARY_SOFT
                    } else if is_pressed {
                        Token::PRESSED
                    } else if is_hovered {
                        Token::HOVER
                    } else {
                        Token::CARD_BG
                    };
                    // 保持静态 1px 结构边与恒定 8px 内边距，选中态以纯外扩 outline 表达（ADR-0084）。
                    let mut card_desc = RawNodeDesc::container()
                        .column()
                        .width(Dim::px(184.0))
                        .padding(Edges::all(8.0))
                        .gap(8.0)
                        .radius(8.0)
                        .fill_token(u32::from(fill_token.raw()))
                        .border(u32::from(Token::CARD_BORDER.raw()), 1.0)
                        .flags(NodeFlags::INTERACTIVE | NodeFlags::CLIP);
                    if selected {
                        card_desc = card_desc
                            .outline(Token::PRIMARY.raw(), 2.0)
                            .outline_elevated(true);
                    }
                    card_desc.max_width = Dim::percent(100.0);
                    card_desc.flex_shrink = 0.0;

                    ui.container_semantic(card_key, card_desc, card_intent, |card| {
                        let mut preview_layout = RawNodeDesc::container().pointer_through();
                        preview_layout.width = Dim::px(168.0);
                        preview_layout.height = Dim::px(96.0);
                        preview_layout.max_width = Dim::percent(100.0);
                        preview_layout.flex_shrink = 0.0;
                        let preview_desc =
                            build_preview_card_with_mode(config, store, preview_mode)
                                .with_size(168.0, 96.0)
                                .with_backdrop_label(label);
                        card.settings_preview_card_with_layout(
                            mix_key(card_key, 0x10),
                            preview_layout,
                            preview_desc,
                        );

                        let mut footer_desc = RawNodeDesc::container()
                            .row()
                            .width(Dim::percent(100.0))
                            .align(Align::Center)
                            .gap(8.0)
                            .pointer_through();
                        footer_desc.flex_shrink = 0.0;
                        card.container(mix_key(card_key, 0x20), footer_desc, |footer| {
                            // 标准 Win11 单选圆点（恒定节点树与恒宽 1px 外环，以颜色与透明度切换选中态，零 topology_dirty/layout_dirty）。
                            let (outer_fill, outer_border) = if selected {
                                (Token::PRIMARY, Token::PRIMARY)
                            } else {
                                (Token::NONE, Token::OUTLINE_STRONG)
                            };
                            let mut radio_outer = RawNodeDesc::container()
                                .row()
                                .width(Dim::px(16.0))
                                .height(Dim::px(16.0))
                                .align(Align::Center)
                                .justify(unbound_abi::Justify::Center)
                                .radius(8.0)
                                .fill_token(u32::from(outer_fill.raw()))
                                .border(u32::from(outer_border.raw()), 1.0)
                                .pointer_through();
                            radio_outer.flex_shrink = 0.0;
                            footer.container(mix_key(card_key, 0x30), radio_outer, |dot| {
                                let mut inner = RawNodeDesc::container()
                                    .width(Dim::px(6.0))
                                    .height(Dim::px(6.0))
                                    .radius(4.0)
                                    .fill_token(u32::from(Token::ON_PRIMARY.raw()))
                                    .opacity(if selected { 1.0 } else { 0.0 })
                                    .pointer_through();
                                inner.flex_shrink = 0.0;
                                dot.container(mix_key(card_key, 0x40), inner, |_| {});
                            });
                            footer.text_primary(
                                mix_key(card_key, 0x50),
                                label,
                                typography::font_size::BODY,
                                typography::weight::REGULAR,
                            );
                        });
                    });
                });
            }
        });
    });
}
