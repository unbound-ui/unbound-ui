//! 设置视图内容区面板、[`ContentTransitionHostDesc`] 单一转场驱动与固定内容头。

use unbound_abi::{Align, Dim, Edges, Justify, RawNodeDesc};
use unbound_app::i18n::Locale;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_app::{
    ContentPageSpec, ContentTransitionHostDesc, ViewBuilder, mix_key, win11_breadcrumb_segment_key,
};
use unbound_icons::FluentIcon;
use unbound_input::ScopeId;
use unbound_math::Rect;
use unbound_settings_core::{SettingSurface, SettingsStore};
use unbound_theme::typography;
use unbound_widgets::{
    BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant, NavigationViewPaneDisplayMode,
};

use crate::event::{
    CONTENT_SCROLL_PERSIST_KEY, FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY, SettingsEvent,
    SettingsNavigationIntent, SettingsViewState, SoftRestartBannerState,
};
use crate::i18n::SettingsStrings;
use crate::install_artifacts::InstallArtifactsStrings;
use crate::module::{
    BuiltinSettingsModule, SettingsModuleId, SettingsModuleKind, SettingsRegistry,
};
use crate::search::{SettingsSearchHit, SettingsSearchIndex};

use super::builtin_pages::{render_builtin_module_cards_with_hooks, render_settings_preview_card};
use super::declarative::{render_declarative_module_definitions, render_soft_restart_banner};
use super::keys::*;
use super::overlays::DisabledButtonWidget;
use super::{
    SettingsExtensionSlot, SettingsRenderHooks, SettingsSearchResultMode, SettingsViewConfig,
};

#[expect(clippy::too_many_arguments)]
pub(super) fn render_content_pane(
    root: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let page_pad_x =
        if root.viewport_rect().size.x < typography::geometry::SETTINGS_NAV_COLLAPSE_BREAKPOINT {
            typography::geometry::SETTINGS_PAGE_PADDING_NARROW
        } else {
            typography::geometry::SETTINGS_PAGE_PADDING_WIDE
        };
    let full_page_search_active = config.search_result_mode
        == SettingsSearchResultMode::DropdownAndFullPage
        && registry.search_enabled()
        && !view_state.search_query.trim().is_empty();
    let module_has_preview_host = registry
        .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Appearance)
        || registry
            .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Background);
    let show_module_preview = !full_page_search_active
        && config.show_preview_card
        && module_has_preview_host
        && view_state.current_subpage().is_none();
    let use_sticky_preview = show_module_preview && config.sticky_preview_card;
    let use_scrolling_preview = show_module_preview && !config.sticky_preview_card;
    let mut inline_config = config.clone();
    if use_sticky_preview || use_scrolling_preview {
        inline_config.show_preview_card = false;
    }

    let (content_scroll_id, content_scroll_persistence) = config.resolve_scroll_target(
        view_state.content_scroll.id,
        &view_state.content_scroll.persistence,
        CONTENT_SCROLL_PERSIST_KEY,
    );

    let mut pane_desc = RawNodeDesc::container()
        .column()
        .height(Dim::percent(100.0));
    pane_desc.flex_grow = 1.0;
    pane_desc.min_width = Dim::px(0.0);
    pane_desc.min_height = Dim::px(0.0);

    let active_page_id =
        settings_route_page_id(&view_state.active_module, &view_state.subpage_stack);
    let projection = registry.project_sidebar_with_overlay_for_state(
        config.locale,
        view_state,
        view_state.sidebar_reorder.cached_main_overlay.as_ref(),
        view_state.sidebar_reorder.cached_footer_overlay.as_ref(),
        config
            .resolved_strings()
            .sidebar_reorder_default_group_title,
    );
    let mut transition_pages: Vec<ContentPageSpec> = projection
        .flatten_main_items()
        .into_iter()
        .map(|(_, module_id)| ContentPageSpec::new(settings_module_page_id(&module_id)))
        .chain(
            projection
                .footer_items
                .iter()
                .map(|item| ContentPageSpec::new(settings_module_page_id(&item.module_id))),
        )
        .collect();
    if !transition_pages
        .iter()
        .any(|spec| spec.page_id == active_page_id)
    {
        transition_pages.push(ContentPageSpec::new(active_page_id));
    }
    let host_desc = ContentTransitionHostDesc::navigation(
        transition_pages,
        active_page_id,
        NavigationViewPaneDisplayMode::Left,
    );

    root.landmark_scope(ScopeId::from_raw(mix_key(root_key, 0xc017_f600)), |root| {
        root.container(mix_key(root_key, 0xc017_a000), pane_desc, |pane| {
            // 固定于内容区顶部、滚动区之外的全局横幅或暂存提交栏插槽（无内容时零高度）。
            let banner_visible =
                view_state.soft_restart_banner_state(store) != SoftRestartBannerState::Hidden;
            let banner_pad = if banner_visible {
                Edges::ltrb(page_pad_x, 8.0, page_pad_x, 4.0)
            } else {
                Edges::ltrb(page_pad_x, 0.0, page_pad_x, 0.0)
            };
            let mut banner_wrap = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .align(Align::Center)
                .padding(banner_pad);
            banner_wrap.flex_shrink = 0.0;
            banner_wrap.min_width = Dim::px(0.0);
            pane.container(mix_key(root_key, 0xc017_ba11), banner_wrap, |center| {
                center.readable_column_with_max_width(
                    mix_key(root_key, 0xc017_ba12),
                    config.max_content_width,
                    0.0,
                    |banner_col| {
                        render_soft_restart_banner(
                            banner_col,
                            root_key,
                            store,
                            view_state,
                            config.locale,
                            strings,
                        );
                        hooks.render_top_banner(banner_col, store);
                    },
                );
            });

            if full_page_search_active {
                render_full_page_search_results(
                    pane, root_key, page_pad_x, config, store, view_state, registry, strings,
                );
                return;
            }

            // 统一将模块标题头外提至转场宿主与滚动容器外部顶部，复用居中限宽列实现像素级左缘对齐。
            let mut header_wrap = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .align(Align::Center)
                .padding(Edges::ltrb(page_pad_x, 24.0, page_pad_x, 12.0));
            header_wrap.flex_shrink = 0.0;
            header_wrap.min_width = Dim::px(0.0);
            pane.container(mix_key(root_key, 0xc017_a001), header_wrap, |center| {
                center.readable_column_with_max_width(
                    mix_key(root_key, 0xc017_a002),
                    config.max_content_width,
                    SETTINGS_HERO_TITLE_TO_PREVIEW_GAP,
                    |col| {
                        render_module_header(
                            col, root_key, config, store, view_state, registry, strings, hooks,
                        );
                        if use_sticky_preview {
                            render_settings_preview_card(
                                col,
                                mix_key(root_key, 0xc017_a003),
                                config,
                                store,
                            );
                        }
                    },
                );
            });

            pane.content_transition_host(
                mix_key(root_key, 0xc017_72a5),
                host_desc,
                |host_ui, _page_id| {
                    host_ui.unscoped(|body_ui| {
                        let mut scroll_desc = RawNodeDesc::container()
                            .column()
                            .width(Dim::percent(100.0))
                            .padding(Edges::ltrb(page_pad_x, 4.0, page_pad_x, 32.0));
                        scroll_desc.flex_grow = 1.0;
                        scroll_desc.min_width = Dim::px(0.0);
                        scroll_desc.min_height = Dim::px(0.0);

                        body_ui.scroll_view_with_persistence(
                            content_scroll_id,
                            scroll_desc,
                            true,
                            content_scroll_persistence.clone(),
                            |scroll| {
                                let mut center_desc = RawNodeDesc::container()
                                    .column()
                                    .width(Dim::percent(100.0))
                                    .align(Align::Center);
                                center_desc.flex_shrink = 0.0;

                                scroll.container(
                                    mix_key(root_key, 0xc017_ee11),
                                    center_desc,
                                    |center| {
                                        center.settings_page_with_width(
                                            mix_key(root_key, 0xc017_c010),
                                            config.max_content_width,
                                            |page| {
                                                // 优先允许宿主接管任意模块的子页面渲染；返回 `false` 时回退默认渲染。
                                                if let Some(subpage_id) =
                                                    view_state.current_subpage()
                                                {
                                                    if hooks.render_subpage(
                                                        page,
                                                        &view_state.active_module,
                                                        subpage_id,
                                                        store,
                                                    ) {
                                                        return;
                                                    }
                                                }

                                                let composite_builtins = registry
                                                    .find_module(&view_state.active_module)
                                                    .and_then(|desc| match &desc.kind {
                                                        SettingsModuleKind::Composite {
                                                            builtins,
                                                        } => Some((
                                                            desc.id.id_str(),
                                                            builtins.as_slice(),
                                                        )),
                                                        _ => None,
                                                    });

                                                if let Some((composite_id, builtins)) =
                                                    composite_builtins
                                                {
                                                    let needs_section_titles = builtins.len() >= 2;
                                                    for (idx, &builtin) in
                                                        builtins.iter().enumerate()
                                                    {
                                                        if idx == 0 && use_scrolling_preview {
                                                            page.custom_block(
                                                                mix_key(root_key, 0xc017_a005),
                                                                |lead_wrap| {
                                                                    lead_wrap.col_stretch(
                                                                        mix_key(
                                                                            root_key,
                                                                            0xc017_a004,
                                                                        ),
                                                                        SETTINGS_HERO_PREVIEW_TO_CARDS_GAP,
                                                                        |lead| {
                                                                            render_settings_preview_card(
                                                                                lead,
                                                                                mix_key(
                                                                                    root_key,
                                                                                    0xc017_a003,
                                                                                ),
                                                                                config,
                                                                                store,
                                                                            );
                                                                            lead.settings_page_with_width(
                                                                                mix_key(
                                                                                    root_key,
                                                                                    0xc017_b000,
                                                                                ),
                                                                                config.max_content_width,
                                                                                |sub_page| {
                                                                                    render_builtin_module_cards_with_hooks(
                                                                                        sub_page,
                                                                                        root_key,
                                                                                        builtin,
                                                                                        &inline_config,
                                                                                        store,
                                                                                        view_state,
                                                                                        registry,
                                                                                        hooks,
                                                                                    );
                                                                                },
                                                                            );
                                                                        },
                                                                    );
                                                                },
                                                            );
                                                        } else if needs_section_titles
                                                            && (idx > 0 || !show_module_preview)
                                                        {
                                                            // 复合模块包含 2 个及以上内置子模块时，通过 SettingsPage::composite_section 按 Win11 规范补齐标准分节标题。
                                                            let sec_key = mix_key(
                                                                root_key,
                                                                0xc017_5ec0
                                                                    ^ u64::from(
                                                                        builtin_module_index(
                                                                            builtin,
                                                                        ),
                                                                    ),
                                                            );
                                                            page.composite_section(
                                                                sec_key,
                                                                builtin_module_section_title(
                                                                    builtin,
                                                                    strings,
                                                                    config.locale,
                                                                ),
                                                                |sub_page| {
                                                                    render_builtin_module_cards_with_hooks(
                                                                        sub_page,
                                                                        root_key,
                                                                        builtin,
                                                                        &inline_config,
                                                                        store,
                                                                        view_state,
                                                                        registry,
                                                                        hooks,
                                                                    );
                                                                },
                                                            );
                                                        } else {
                                                            render_builtin_module_cards_with_hooks(
                                                                page,
                                                                root_key,
                                                                builtin,
                                                                &inline_config,
                                                                store,
                                                                view_state,
                                                                registry,
                                                                hooks,
                                                            );
                                                        }
                                                        if config.show_reset_button {
                                                            render_builtin_reset_button(
                                                                page, root_key, builtin, strings,
                                                            );
                                                        }
                                                    }
                                                    hooks.render_slot(
                                                        page,
                                                        SettingsExtensionSlot::CompositeFooterSections(composite_id),
                                                        store,
                                                    );
                                                } else {
                                                    match &view_state.active_module {
                                                        SettingsModuleId::Builtin(builtin) => {
                                                            if use_scrolling_preview {
                                                                page.custom_block(
                                                                    mix_key(root_key, 0xc017_a005),
                                                                    |lead_wrap| {
                                                                        lead_wrap.col_stretch(
                                                                            mix_key(
                                                                                root_key,
                                                                                0xc017_a004,
                                                                            ),
                                                                            SETTINGS_HERO_PREVIEW_TO_CARDS_GAP,
                                                                            |lead| {
                                                                                render_settings_preview_card(
                                                                                    lead,
                                                                                    mix_key(
                                                                                        root_key,
                                                                                        0xc017_a003,
                                                                                    ),
                                                                                    config,
                                                                                    store,
                                                                                );
                                                                                lead.settings_page_with_width(
                                                                                    mix_key(
                                                                                        root_key,
                                                                                        0xc017_b000,
                                                                                    ),
                                                                                    config.max_content_width,
                                                                                    |sub_page| {
                                                                                        render_builtin_module_cards_with_hooks(
                                                                                            sub_page,
                                                                                            root_key,
                                                                                            *builtin,
                                                                                            &inline_config,
                                                                                            store,
                                                                                            view_state,
                                                                                            registry,
                                                                                            hooks,
                                                                                        );
                                                                                    },
                                                                                );
                                                                            },
                                                                        );
                                                                    },
                                                                );
                                                            } else {
                                                                render_builtin_module_cards_with_hooks(
                                                                    page,
                                                                    root_key,
                                                                    *builtin,
                                                                    &inline_config,
                                                                    store,
                                                                    view_state,
                                                                    registry,
                                                                    hooks,
                                                                );
                                                            }
                                                            render_declarative_module_definitions(
                                                                page,
                                                                root_key,
                                                                builtin.id(),
                                                                view_state.current_subpage(),
                                                                true,
                                                                &inline_config,
                                                                store,
                                                                view_state,
                                                                hooks,
                                                            );
                                                            if config.show_reset_button {
                                                                render_builtin_reset_button(
                                                                    page, root_key, *builtin,
                                                                    strings,
                                                                );
                                                            }
                                                        }
                                                        SettingsModuleId::Custom(custom_id) => {
                                                            hooks.render_custom_module(
                                                                page,
                                                                custom_id,
                                                                view_state.current_subpage(),
                                                                store,
                                                            );
                                                            render_declarative_module_definitions(
                                                                page,
                                                                root_key,
                                                                custom_id,
                                                                view_state.current_subpage(),
                                                                false,
                                                                &inline_config,
                                                                store,
                                                                view_state,
                                                                hooks,
                                                            );
                                                        }
                                                    }
                                                }
                                            },
                                        );
                                    },
                                );
                            },
                        );
                    });
                },
            );
        });
    });
}

/// 将设置模块与面包屑子页栈映射为 `content_transition_host` 的确定性页面 ID：
/// - 处于模块顶层（`subpage_stack` 为空）时直接复用 [`settings_module_page_id`]，保持侧栏导航序一致；
/// - 处于任意子页时将模块 ID 与子页路径编码为高位标签 `0x4000_0000_0000_0000` 的确定性哈希，统一承载父子页托管转场。
fn settings_route_page_id(module_id: &SettingsModuleId, subpage_stack: &[String]) -> u64 {
    let base = settings_module_page_id(module_id);
    if subpage_stack.is_empty() {
        return base;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325 ^ base;
    hash = hash.wrapping_mul(0x0100_0000_01b3);
    for seg in subpage_stack {
        hash ^= 0xFF;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
        for byte in seg.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    0x4000_0000_0000_0000 | (hash & 0x3FFF_FFFF_FFFF_FFFF)
}

/// 将设置模块标识映射为确定性内容切换页面 ID（内置模块 `1..=8`，自定义模块高位 FNV-1a 哈希）。
fn settings_module_page_id(module_id: &SettingsModuleId) -> u64 {
    match module_id {
        SettingsModuleId::Builtin(builtin) => u64::from(builtin_module_index(*builtin)) + 1,
        SettingsModuleId::Custom(custom) => {
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            for byte in custom.as_bytes() {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            0x8000_0000_0000_0000 | hash
        }
    }
}

/// 渲染全页搜索结果列表视图（`SettingsSearchResultMode::DropdownAndFullPage`），
/// 显式声明 ADR-0062 `ScrollPersistence::Persist`，点击卡片直接跳转并清空/收起搜索态。
#[expect(clippy::too_many_arguments)]
fn render_full_page_search_results(
    trans: &mut ViewBuilder<'_>,
    root_key: u64,
    page_pad_x: f32,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
) {
    let hits = SettingsSearchIndex::search_with_store(
        registry,
        store,
        Some(view_state),
        &view_state.search_query,
        config.locale,
        usize::MAX,
    );
    let (search_scroll_id, search_scroll_persistence) = config.resolve_scroll_target(
        view_state.search_results_scroll.id,
        &view_state.search_results_scroll.persistence,
        FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY,
    );

    let mut scroll_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .padding(Edges::ltrb(page_pad_x, 24.0, page_pad_x, 32.0));
    scroll_desc.flex_grow = 1.0;
    scroll_desc.min_width = Dim::px(0.0);
    scroll_desc.min_height = Dim::px(0.0);

    trans.scroll_view_with_persistence(
        search_scroll_id,
        scroll_desc,
        true,
        search_scroll_persistence,
        |scroll| {
            let mut center_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .align(Align::Center);
            center_desc.flex_shrink = 0.0;

            scroll.container(mix_key(root_key, 0x5ea2_c001), center_desc, |center| {
                center.readable_column_with_max_width(
                    mix_key(root_key, 0x5ea2_c002),
                    config.max_content_width,
                    typography::geometry::SETTINGS_SECTION_GAP,
                    |col| {
                        let header_key = mix_key(root_key, 0x5ea2_c010);
                        col.col_stretch(header_key, 4.0, |hdr| {
                            hdr.text_primary(
                                mix_key(header_key, 0x1),
                                strings.search_results_title,
                                typography::font_size::PAGE_TITLE,
                                typography::weight::SEMIBOLD,
                            );
                            let summary =
                                format!("\"{}\" · {}", view_state.search_query.trim(), hits.len());
                            hdr.text_muted(
                                mix_key(header_key, 0x2),
                                summary,
                                typography::font_size::CAPTION,
                            );
                        });

                        if hits.is_empty() {
                            col.settings_card(mix_key(root_key, 0x5ea2_c020), |card| {
                                card.row_with_icon(
                                    mix_key(root_key, 0x5ea2_c021),
                                    FluentIcon::Search,
                                    strings.search_no_results,
                                    "",
                                    |_, _| {},
                                );
                            });
                        } else {
                            col.unscoped(|ui| {
                                for (idx, hit) in hits.iter().enumerate() {
                                    let hit_key = encode_action_key(KIND_SEARCH_HIT, idx as u32);
                                    ui.bind_action(hit_key, search_hit_event(hit));
                                }
                                ui.settings_card_group(mix_key(root_key, 0x5ea2_c030), |group| {
                                    for (idx, hit) in hits.iter().enumerate() {
                                        let hit_key =
                                            encode_action_key(KIND_SEARCH_HIT, idx as u32);
                                        let subtitle = if hit.description.trim().is_empty() {
                                            hit.module_title.clone()
                                        } else {
                                            format!("{} · {}", hit.module_title, hit.description)
                                        };
                                        group.drill_in_card(
                                            hit_key,
                                            SettingsIconSlot::fluent(FluentIcon::Search),
                                            hit.title.clone(),
                                            subtitle,
                                            |_, _| {},
                                        );
                                    }
                                });
                            });
                        }
                    },
                );
            });
        },
    );
}

pub(super) fn builtin_module_section_title(
    builtin: BuiltinSettingsModule,
    strings: &SettingsStrings,
    locale: Locale,
) -> &'static str {
    match builtin {
        BuiltinSettingsModule::Appearance => strings.appearance_title,
        BuiltinSettingsModule::Background => strings.background_title,
        BuiltinSettingsModule::Display => strings.display_title,
        BuiltinSettingsModule::Language => strings.language_title,
        BuiltinSettingsModule::Network => strings.network_title,
        BuiltinSettingsModule::Updates => strings.updates_title,
        BuiltinSettingsModule::PromptsAndBehavior => strings.prompts_behavior_title,
        BuiltinSettingsModule::Workspace => strings.workspace_title,
        BuiltinSettingsModule::InputAndSearch => strings.input_and_search_title,
        BuiltinSettingsModule::Shortcuts => strings.shortcuts_title,
        BuiltinSettingsModule::Storage => strings.storage_title,
        BuiltinSettingsModule::Diagnostics => strings.diagnostics_title,
        BuiltinSettingsModule::Mcp => strings.mcp_title,
        BuiltinSettingsModule::SystemAndPermissions => strings.system_and_permissions_title,
        BuiltinSettingsModule::Installation => {
            InstallArtifactsStrings::for_locale(locale).module_title
        }
    }
}

/// 渲染单个内置模块底部的「重置本页默认设置」按钮。
pub(super) fn render_builtin_reset_button(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    builtin: BuiltinSettingsModule,
    strings: &SettingsStrings,
) {
    let reset_key = encode_action_key(KIND_RESET_MODULE, builtin_module_index(builtin));
    let reset_ev = SettingsEvent::ResetRequested(Some(builtin));
    page.custom_block(mix_key(root_key, 0x2e5e_7000), |col| {
        col.row_start(mix_key(root_key, 0x2e5e_7001), 8.0, |row| {
            row.unscoped(|ui| {
                ui.button_action(
                    reset_key,
                    ButtonDesc::label(strings.reset_module)
                        .variant(ButtonVariant::Subtle)
                        .size(ButtonSize::Sm)
                        .shell_icon(FluentIcon::Refresh),
                    reset_ev,
                );
            });
        });
    });
}

/// 根据搜索命中项的承载表面生成对应导航事件。
pub(super) fn search_hit_event(hit: &SettingsSearchHit) -> SettingsEvent {
    match &hit.surface {
        SettingSurface::ExternalPopup { surface_id, .. } => {
            SettingsEvent::NavigationIntent(SettingsNavigationIntent::OpenExternalPopup {
                surface_id: surface_id.clone(),
                item_id: hit.item_id.clone(),
            })
        }
        SettingSurface::SettingsPage { .. } => SettingsEvent::ModuleNavigated {
            module_id: hit.module_id.clone(),
            subpage_id: hit.subpage_id.clone(),
        },
    }
}

/// 判断当前激活模块下是否存在偏离默认值的设置项（用于本页重置按钮启用态判定）。
pub(super) fn module_has_modified_settings(
    store: &SettingsStore,
    module_id: &SettingsModuleId,
) -> bool {
    let domain = module_id.id_str();
    let prefix = format!("{domain}.");
    store.modified_keys().into_iter().any(|key| {
        if key.starts_with(&prefix) || key == domain {
            return true;
        }
        if let Some(def) = store.schema().get(&key)
            && let SettingSurface::SettingsPage {
                module_id: target_mod,
                ..
            } = &def.surface
            && target_mod == domain
        {
            return true;
        }
        if let SettingsModuleId::Builtin(BuiltinSettingsModule::PromptsAndBehavior) = module_id
            && (key.starts_with("prompts.")
                || key.starts_with("behavior.")
                || key.starts_with("input_and_search."))
        {
            return true;
        }
        false
    })
}

/// 渲染页面标题、面包屑返回头与固定 Header 右侧标准操作槽（脏态徽章、脱敏导出/导入、本页重置与全局重置）。
#[expect(clippy::too_many_arguments)]
pub(super) fn render_module_header(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    hooks: &dyn SettingsRenderHooks,
) {
    let active_desc = registry.find_module(&view_state.active_module);
    let module_title = active_desc
        .map(|d| d.title_for(config.locale))
        .unwrap_or_else(|| view_state.active_module.id_str());
    let module_subtitle = active_desc
        .map(|d| d.description_for(config.locale))
        .unwrap_or("");

    let header_key = mix_key(root_key, 0x4ead_0001);
    let mut row_desc = RawNodeDesc::container()
        .row()
        .width(Dim::percent(100.0))
        .align(Align::Center)
        .justify(Justify::SpaceBetween)
        .gap(12.0);
    row_desc.flex_shrink = 0.0;
    row_desc.min_width = Dim::px(0.0);

    col.container(header_key, row_desc, |hdr_row| {
        let mut left_desc = RawNodeDesc::container().column().gap(4.0);
        left_desc.flex_grow = 1.0;
        left_desc.min_width = Dim::px(0.0);

        hdr_row.container(mix_key(header_key, 0x10), left_desc, |hdr| {
            if view_state.subpage_stack.is_empty() {
                hdr.text_primary(
                    mix_key(header_key, 0x1),
                    module_title,
                    typography::font_size::PAGE_TITLE,
                    typography::weight::SEMIBOLD,
                );
                if !module_subtitle.is_empty() {
                    hdr.text_muted(
                        mix_key(header_key, 0x2),
                        module_subtitle,
                        typography::font_size::CAPTION,
                    );
                }
            } else {
                hdr.row_start(mix_key(header_key, 0x3), 10.0, |row| {
                    let back_key = encode_action_key(KIND_NAV_BACK, 0);
                    let prev_subpage = if view_state.subpage_stack.len() >= 2 {
                        Some(view_state.subpage_stack[view_state.subpage_stack.len() - 2].clone())
                    } else {
                        None
                    };
                    let back_ev = SettingsEvent::ModuleNavigated {
                        module_id: view_state.active_module.clone(),
                        subpage_id: prev_subpage,
                    };
                    row.unscoped(|ui| {
                        ui.button_action(
                            back_key,
                            ButtonDesc::label(strings.back)
                                .variant(ButtonVariant::Subtle)
                                .size(ButtonSize::Sm)
                                .shell_icon(FluentIcon::Back),
                            back_ev,
                        );
                    });
                    let mut resolved_segments: Vec<String> =
                        Vec::with_capacity(view_state.subpage_stack.len() + 1);
                    resolved_segments.push(module_title.to_owned());
                    for seg in &view_state.subpage_stack {
                        resolved_segments.push(
                            hooks
                                .subpage_title(&view_state.active_module, seg, config.locale)
                                .unwrap_or_else(|| seg.clone()),
                        );
                    }
                    let seg_refs: Vec<&str> =
                        resolved_segments.iter().map(String::as_str).collect();
                    row.unscoped(|ui| {
                        for seg_idx in 0..view_state.subpage_stack.len() {
                            let target_subpage = if seg_idx == 0 {
                                None
                            } else {
                                Some(view_state.subpage_stack[seg_idx - 1].clone())
                            };
                            ui.bind_action(
                                win11_breadcrumb_segment_key(
                                    SETTINGS_BREADCRUMB_HEADER_KEY,
                                    seg_idx,
                                ),
                                SettingsEvent::ModuleNavigated {
                                    module_id: view_state.active_module.clone(),
                                    subpage_id: target_subpage,
                                },
                            );
                        }
                        ui.win11_breadcrumb_header(SETTINGS_BREADCRUMB_HEADER_KEY, &seg_refs);
                    });
                });
            }
        });

        let actions = config.header_actions;
        let show_any_action = (actions.show_dirty_badge && store.is_dirty())
            || actions.show_export_button
            || actions.show_import_button
            || actions.show_page_reset_button
            || actions.show_reset_all_button;

        if show_any_action {
            let mut slot_desc = RawNodeDesc::container()
                .row()
                .align(Align::Center)
                .justify(Justify::FlexEnd)
                .gap(6.0);
            slot_desc.flex_shrink = 0.0;
            let domain_modified = module_has_modified_settings(store, &view_state.active_module);
            let any_modified = !store.modified_keys().is_empty();
            let active_domain = view_state.active_module.id_str().to_owned();

            hdr_row.container(mix_key(header_key, 0x20), slot_desc, |slot| {
                slot.unscoped(|ui| {
                    if actions.show_dirty_badge && store.is_dirty() {
                        ui.badge(
                            SETTINGS_HEADER_DIRTY_BADGE_KEY,
                            BadgeDesc::new(Rect::ZERO, strings.header_unsaved_badge)
                                .variant(BadgeVariant::Warning),
                        );
                    }
                    if actions.show_import_button {
                        ui.button_action(
                            SETTINGS_HEADER_IMPORT_KEY,
                            ButtonDesc::label(strings.header_btn_import)
                                .variant(ButtonVariant::Subtle)
                                .size(ButtonSize::Sm)
                                .shell_icon(FluentIcon::Download),
                            SettingsEvent::ImportSettingsRequested,
                        );
                    }
                    if actions.show_export_button {
                        ui.button_action(
                            SETTINGS_HEADER_EXPORT_KEY,
                            ButtonDesc::label(strings.header_btn_export)
                                .variant(ButtonVariant::Subtle)
                                .size(ButtonSize::Sm)
                                .shell_icon(FluentIcon::Share),
                            SettingsEvent::ExportSettingsRequested,
                        );
                    }
                    if actions.show_page_reset_button {
                        let page_reset_btn = ButtonDesc::label(strings.header_btn_reset_page)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm)
                            .shell_icon(FluentIcon::Refresh);
                        if domain_modified {
                            ui.button_action(
                                SETTINGS_HEADER_RESET_PAGE_KEY,
                                page_reset_btn,
                                SettingsEvent::ResetDomainRequested(active_domain),
                            );
                        } else {
                            ui.add(
                                SETTINGS_HEADER_RESET_PAGE_KEY,
                                DisabledButtonWidget::new(page_reset_btn, true),
                            );
                        }
                    }
                    if actions.show_reset_all_button {
                        let all_reset_btn = ButtonDesc::label(strings.header_btn_reset_all)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm)
                            .shell_icon(FluentIcon::Refresh);
                        if any_modified {
                            ui.button_action(
                                SETTINGS_HEADER_RESET_ALL_KEY,
                                all_reset_btn,
                                SettingsEvent::ResetAllRequested,
                            );
                        } else {
                            ui.add(
                                SETTINGS_HEADER_RESET_ALL_KEY,
                                DisabledButtonWidget::new(all_reset_btn, true),
                            );
                        }
                    }
                });
            });
        }
    });
}
