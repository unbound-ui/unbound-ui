//! 设置视图内容区面板、[`ContentTransitionHostDesc`] 单一转场驱动、极简冻结标题头与滚动区首尾槽位。

use unbound_abi::{Align, Dim, Edges, Justify, NodeFlags, RawNodeDesc};
use unbound_app::i18n::Locale;
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_app::{
    ContentPageSpec, ContentTransitionHostDesc, LayoutTransitionConfig, ListConfig, ViewBuilder,
    mix_key, win11_breadcrumb_segment_key,
};
use unbound_icons::FluentIcon;
use unbound_input::ScopeId;
use unbound_math::Rect;
use unbound_settings_core::{SettingSurface, SettingsStore};
use unbound_theme::typography;
use unbound_widgets::layout_transition::stable_layout_item_key_pair;
use unbound_widgets::{
    BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant, InputDropdownDensity,
    InputDropdownDesc, InputDropdownFooter, InputDropdownItem, InputDropdownShortcutItem,
    NavigationViewPaneDisplayMode, TextInputDesc, WidgetIcon, input_dropdown_row_node,
};

use crate::event::{SettingsEvent, SettingsNavigationIntent, SettingsViewState};
use crate::i18n::SettingsStrings;
use crate::install_artifacts::InstallArtifactsStrings;
use crate::module::{
    BuiltinSettingsModule, SettingsModuleId, SettingsModuleKind, SettingsRegistry,
};
use crate::search::{SettingsSearchHit, SettingsSearchIndex};

use super::builtin_pages::{render_builtin_module_cards_with_hooks, render_settings_preview_card};
use super::declarative::{render_declarative_module_definitions, render_soft_restart_banner};
use super::keys::*;
use super::overlays::{DisabledAwareWidget, SettingsSearchDropdownWidget};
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
    projection: &crate::module::SidebarProjection,
    full_page_search_hits: Option<&[SettingsSearchHit]>,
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
        .module_contains_builtin(&view_state.active_module, BuiltinSettingsModule::Background);
    let show_module_preview = !full_page_search_active
        && config.show_preview_card
        && module_has_preview_host
        && view_state.current_subpage().is_none();
    let mut inline_config = config.clone();
    if show_module_preview {
        inline_config.show_preview_card = false;
    }

    let active_desc = registry.find_module(&view_state.active_module);
    let module_subtitle = active_desc
        .map(|d| d.description_for(config.locale))
        .unwrap_or("");

    let (content_scroll_id, content_scroll_persistence) =
        config.resolve_content_scroll_target(view_state.current_route_id());

    let mut pane_desc = RawNodeDesc::container()
        .column()
        .height(Dim::percent(100.0));
    pane_desc.flex_grow = 1.0;
    pane_desc.min_width = Dim::px(0.0);
    pane_desc.min_height = Dim::px(0.0);

    let active_page_id =
        settings_route_page_id(&view_state.active_module, &view_state.subpage_stack);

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
            // 极简冻结标题头：顶层模块页、二级子页（返回 + 面包屑）与全页搜索结果页共享同一冻结容器，
            // 严格仅渲染单行大标题或面包屑，杜绝滚动区外横幅、副标题、操作槽与预览卡制造假底错觉。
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
                    0.0,
                    |col| {
                        let sidebar_hosts_search = config.show_sidebar
                            && col.viewport_rect().size.x
                                >= typography::geometry::SETTINGS_NAV_COLLAPSE_BREAKPOINT;
                        if registry.search_enabled()
                            && config.show_search_bar
                            && !sidebar_hosts_search
                        {
                            render_centered_search_bar(
                                col,
                                root_key,
                                config,
                                store,
                                view_state,
                                registry,
                                strings,
                            );
                        }
                        render_minimal_sticky_header(
                            col,
                            root_key,
                            full_page_search_active,
                            config,
                            view_state,
                            registry,
                            strings,
                            hooks,
                        );
                    },
                );
            });

            if full_page_search_active {
                render_full_page_search_results(
                    pane,
                    root_key,
                    page_pad_x,
                    config,
                    store,
                    view_state,
                    registry,
                    strings,
                    full_page_search_hits,
                    hooks,
                );
                return;
            }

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

                        body_ui.scroll_view(
                            content_scroll_id,
                            unbound_app::ScrollViewConfig::vertical()
                                .layout(scroll_desc)
                                .persistence(content_scroll_persistence.clone()),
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
                                                // 滚动区首部依次承载（无内容时均零占位）：
                                                // 1. 内置 SoftRestart 三态提交栏；
                                                // 2. 宿主 SettingsExtensionSlot::PageTopBanner；
                                                // 3. 模块描述文字 module_subtitle（空串或子页零占位）。
                                                render_soft_restart_banner(
                                                    page,
                                                    root_key,
                                                    store,
                                                    view_state,
                                                    config.locale,
                                                    strings,
                                                );
                                                hooks.render_slot(
                                                    page,
                                                    SettingsExtensionSlot::PageTopBanner,
                                                    store,
                                                );
                                                if view_state.current_subpage().is_none()
                                                    && !module_subtitle.trim().is_empty()
                                                {
                                                    let sub_key = mix_key(root_key, 0xc017_50b1);
                                                    page.custom_block(sub_key, |sub| {
                                                        sub.text_muted(
                                                            mix_key(sub_key, 0x1),
                                                            module_subtitle,
                                                            typography::font_size::CAPTION,
                                                        );
                                                    });
                                                }

                                                // 优先允许宿主接管任意模块的子页面渲染；返回 `false` 时回退内置复合子页或默认渲染。
                                                let mut subpage_handled = view_state
                                                    .current_subpage()
                                                    .is_some_and(|subpage_id| {
                                                        hooks.render_subpage(
                                                            page,
                                                            &view_state.active_module,
                                                            subpage_id,
                                                            store,
                                                        )
                                                    });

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

                                                if !subpage_handled
                                                    && let Some(subpage_id) =
                                                        view_state.current_subpage()
                                                    && let Some(target_builtin) =
                                                        crate::module::parse_composite_builtin_subpage_id(
                                                            subpage_id,
                                                        )
                                                    && let Some((_, builtins)) = composite_builtins
                                                    && builtins.contains(&target_builtin)
                                                {
                                                    render_builtin_module_cards_with_hooks(
                                                        page,
                                                        root_key,
                                                        target_builtin,
                                                        &inline_config,
                                                        store,
                                                        view_state,
                                                        registry,
                                                        hooks,
                                                    );
                                                    render_declarative_module_definitions(
                                                        page,
                                                        root_key,
                                                        target_builtin.id(),
                                                        None,
                                                        true,
                                                        &inline_config,
                                                        store,
                                                        view_state,
                                                        hooks,
                                                    );
                                                    subpage_handled = true;
                                                }

                                                if !subpage_handled {
                                                    if let Some((composite_id, builtins)) =
                                                        composite_builtins
                                                    {
                                                        if let Some(&primary) = builtins.first() {
                                                            if show_module_preview {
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
                                                                                            primary,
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
                                                                    primary,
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
                                                                primary.id(),
                                                                view_state.current_subpage(),
                                                                true,
                                                                &inline_config,
                                                                store,
                                                                view_state,
                                                                hooks,
                                                            );
                                                        }

                                                        // 次级内置子模块按 Win11 渐进钻入规范收拢为标准钻入卡（`>`），点击进入 `builtin:<id>` 二级子页。
                                                        if builtins.len() >= 2 {
                                                            let drill_group_key =
                                                                mix_key(root_key, 0xc017_d211);
                                                            page.card_group(
                                                                drill_group_key,
                                                                |group| {
                                                                    for &secondary in &builtins[1..] {
                                                                        let sec_desc =
                                                                            crate::module::builtin_module_descriptor(
                                                                                secondary,
                                                                            );
                                                                        let card_key =
                                                                            encode_action_key(
                                                                                KIND_COMPOSITE_BUILTIN_DRILL_IN,
                                                                                builtin_module_index(
                                                                                    secondary,
                                                                                ),
                                                                            );
                                                                        let subpage_id =
                                                                            crate::module::composite_builtin_subpage_id(
                                                                                secondary,
                                                                            );
                                                                        let target_module =
                                                                            view_state
                                                                                .active_module
                                                                                .clone();
                                                                        group.drill_in_card(
                                                                            card_key,
                                                                            SettingsIconSlot::fluent(
                                                                                secondary.icon(),
                                                                            ),
                                                                            sec_desc
                                                                                .title_for(
                                                                                    config.locale,
                                                                                )
                                                                                .to_owned(),
                                                                            sec_desc
                                                                                .description_for(
                                                                                    config.locale,
                                                                                )
                                                                                .to_owned(),
                                                                            move |ui, _| {
                                                                                ui.bind_action(
                                                                                    card_key,
                                                                                    SettingsEvent::ModuleNavigated {
                                                                                        module_id: target_module,
                                                                                        subpage_id: Some(subpage_id),
                                                                                    },
                                                                                );
                                                                            },
                                                                        );
                                                                    }
                                                                },
                                                            );
                                                        }

                                                        if !builtins
                                                            .iter()
                                                            .any(|b| b.id() == composite_id)
                                                        {
                                                            render_declarative_module_definitions(
                                                                page,
                                                                root_key,
                                                                composite_id,
                                                                view_state.current_subpage(),
                                                                false,
                                                                &inline_config,
                                                                store,
                                                                view_state,
                                                                hooks,
                                                            );
                                                        }
                                                        hooks.render_slot(
                                                            page,
                                                            SettingsExtensionSlot::CompositeFooterSections(composite_id),
                                                            store,
                                                        );
                                                    } else {
                                                        match &view_state.active_module {
                                                            SettingsModuleId::Builtin(builtin) => {
                                                                if show_module_preview {
                                                                    page.custom_block(
                                                                        mix_key(
                                                                            root_key,
                                                                            0xc017_a005,
                                                                        ),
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
                                                }

                                                // 滚动区底部统一标准页尾动作区（覆盖内置、复合与自定义模块）。
                                                render_page_footer_actions(
                                                    page, root_key, config, store, view_state,
                                                    registry, strings,
                                                );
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

/// 将设置模块标识映射为确定性内容切换页面 ID（内置模块 `1..=15`，自定义模块高位 FNV-1a 哈希）。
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
/// 显式声明 ADR-0062 `ScrollPersistence::Ephemeral`（按查询词隔离节点 ID），顶部共享极简冻结大标题，
/// 滚动区首部依次承载 `SoftRestart` 横幅、`PageTopBanner` 插槽与搜索命中摘要。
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
    precomputed_hits: Option<&[SettingsSearchHit]>,
    hooks: &mut dyn SettingsRenderHooks,
) {
    let owned_hits;
    let hits: &[SettingsSearchHit] = match precomputed_hits {
        Some(cached) => cached,
        None => {
            owned_hits = SettingsSearchIndex::search_with_store(
                registry,
                store,
                Some(view_state),
                &view_state.search_query,
                config.locale,
                usize::MAX,
            );
            &owned_hits
        }
    };
    let (search_scroll_id, search_scroll_persistence) =
        config.resolve_search_results_scroll_target(&view_state.search_query);

    let mut scroll_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .padding(Edges::ltrb(page_pad_x, 4.0, page_pad_x, 32.0));
    scroll_desc.flex_grow = 1.0;
    scroll_desc.min_width = Dim::px(0.0);
    scroll_desc.min_height = Dim::px(0.0);

    trans.scroll_view(
        search_scroll_id,
        unbound_app::ScrollViewConfig::vertical()
            .layout(scroll_desc)
            .persistence(search_scroll_persistence),
        |scroll| {
            let mut center_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .align(Align::Center);
            center_desc.flex_shrink = 0.0;

            scroll.container(mix_key(root_key, 0x5ea2_c001), center_desc, |center| {
                center.settings_page_with_width(
                    mix_key(root_key, 0x5ea2_c002),
                    config.max_content_width,
                    |page| {
                        render_soft_restart_banner(
                            page,
                            root_key,
                            store,
                            view_state,
                            config.locale,
                            strings,
                        );
                        hooks.render_slot(page, SettingsExtensionSlot::PageTopBanner, store);

                        let summary_key = mix_key(root_key, 0x5ea2_c010);
                        page.custom_block(summary_key, |hdr| {
                            let summary =
                                format!("\"{}\" · {}", view_state.search_query.trim(), hits.len());
                            hdr.text_muted(
                                mix_key(summary_key, 0x2),
                                summary,
                                typography::font_size::CAPTION,
                            );
                        });

                        if hits.is_empty() {
                            page.custom_block(mix_key(root_key, 0x5ea2_c020), |col| {
                                col.settings_card(mix_key(root_key, 0x5ea2_c022), |card| {
                                    card.row_with_icon(
                                        mix_key(root_key, 0x5ea2_c021),
                                        FluentIcon::Search,
                                        strings.search_no_results,
                                        "",
                                        |right, _| {
                                            right.unscoped(|ui| {
                                                ui.button(
                                                    SETTINGS_SEARCH_CLEAR_KEY,
                                                    ButtonDesc::label(
                                                        strings.search_shortcut_clear,
                                                    )
                                                    .variant(ButtonVariant::Secondary)
                                                    .size(ButtonSize::Sm),
                                                );
                                            });
                                        },
                                    );
                                });
                            });
                        } else {
                            page.custom_block(mix_key(root_key, 0x5ea2_c02f), |col| {
                                col.unscoped(|ui| {
                                    for (idx, hit) in hits.iter().enumerate() {
                                        let hit_key =
                                            encode_action_key(KIND_SEARCH_HIT, idx as u32);
                                        ui.bind_action(hit_key, search_hit_event(hit));
                                    }
                                    let indexed_hits: Vec<(usize, &SettingsSearchHit)> =
                                        hits.iter().enumerate().collect();
                                    ui.list_with_config(
                                        mix_key(root_key, 0x5ea2_c030),
                                        &indexed_hits,
                                        ListConfig::vertical(
                                            typography::geometry::SETTINGS_CARD_STACK_GAP,
                                        ),
                                        LayoutTransitionConfig::default(),
                                        |(_, hit)| {
                                            stable_layout_item_key_pair(
                                                "settings.search_hit",
                                                hit.module_id.id_str(),
                                                &hit.item_id,
                                            )
                                        },
                                        |item_ui, (idx, hit)| {
                                            let hit_key =
                                                encode_action_key(KIND_SEARCH_HIT, *idx as u32);
                                            let subtitle = if hit.description.trim().is_empty() {
                                                hit.module_title.clone()
                                            } else {
                                                format!(
                                                    "{} · {}",
                                                    hit.module_title, hit.description
                                                )
                                            };
                                            item_ui.settings_card_group(
                                                mix_key(hit_key, 0x5ea2_0001),
                                                |group| {
                                                    group.drill_in_card(
                                                        hit_key,
                                                        SettingsIconSlot::fluent(
                                                            FluentIcon::Search,
                                                        ),
                                                        hit.title.clone(),
                                                        subtitle,
                                                        |_, _| {},
                                                    );
                                                },
                                            );
                                        },
                                    );
                                });
                            });
                        }
                    },
                );
            });
        },
    );
}

pub(super) fn builtin_module_display_title(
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

fn single_module_has_modified_settings(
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

/// 判断当前激活模块下是否存在偏离默认值的设置项（用于本页重置按钮启用态判定）。
///
/// 对复合模块（[`SettingsModuleKind::Composite`]）同步展开检查其所有内置子模块域。
pub(super) fn module_has_modified_settings(
    store: &SettingsStore,
    module_id: &SettingsModuleId,
    registry: &SettingsRegistry,
) -> bool {
    if single_module_has_modified_settings(store, module_id) {
        return true;
    }
    if let Some(meta) = registry.find_module(module_id)
        && let SettingsModuleKind::Composite { builtins } = &meta.kind
    {
        return builtins.iter().any(|builtin| {
            single_module_has_modified_settings(store, &SettingsModuleId::Builtin(*builtin))
        });
    }
    false
}

/// 渲染极简冻结标题头：顶层模块页仅渲染单行大标题，二级子页仅渲染「返回按钮 + 面包屑大标题」，
/// 全页搜索结果页仅渲染单行搜索结果大标题；严禁包含描述文字、右侧操作槽、横幅或预览卡。
#[expect(clippy::too_many_arguments)]
fn render_minimal_sticky_header(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    full_page_search_active: bool,
    config: &SettingsViewConfig<'_>,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    hooks: &dyn SettingsRenderHooks,
) {
    let header_key = mix_key(root_key, 0x4ead_0001);
    let mut row_desc = RawNodeDesc::container()
        .row()
        .width(Dim::percent(100.0))
        .align(Align::Center);
    row_desc.flex_shrink = 0.0;
    row_desc.min_width = Dim::px(0.0);

    col.container(header_key, row_desc, |hdr| {
        if full_page_search_active {
            hdr.text_primary(
                mix_key(header_key, 0x1),
                strings.search_results_title,
                typography::font_size::PAGE_TITLE,
                typography::weight::SEMIBOLD,
            );
            return;
        }

        let active_desc = registry.find_module(&view_state.active_module);
        let module_title = active_desc
            .map(|d| d.title_for(config.locale))
            .unwrap_or_else(|| view_state.active_module.id_str());

        if view_state.subpage_stack.is_empty() {
            hdr.text_primary(
                mix_key(header_key, 0x1),
                module_title,
                typography::font_size::PAGE_TITLE,
                typography::weight::SEMIBOLD,
            );
        } else {
            let mut sub_row_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .align(Align::Center)
                .gap(10.0);
            sub_row_desc.min_width = Dim::px(0.0);
            sub_row_desc.flex_grow = 1.0;
            sub_row_desc.flex_shrink = 1.0;
            hdr.container(mix_key(header_key, 0x3), sub_row_desc, |row| {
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
                let mut back_wrap = RawNodeDesc::container().row().align(Align::Center);
                back_wrap.flex_shrink = 0.0;
                row.container(mix_key(header_key, 0x4), back_wrap, |back_slot| {
                    back_slot.unscoped(|ui| {
                        ui.button_action(
                            back_key,
                            ButtonDesc::label(strings.back)
                                .variant(ButtonVariant::Subtle)
                                .size(ButtonSize::Sm)
                                .shell_icon(FluentIcon::Back),
                            back_ev,
                        );
                    });
                });
                let mut resolved_segments: Vec<String> =
                    Vec::with_capacity(view_state.subpage_stack.len() + 1);
                resolved_segments.push(module_title.to_owned());
                for seg in &view_state.subpage_stack {
                    resolved_segments.push(
                        hooks
                            .subpage_title(&view_state.active_module, seg, config.locale)
                            .or_else(|| {
                                crate::module::parse_composite_builtin_subpage_id(seg).map(|b| {
                                    crate::module::builtin_module_descriptor(b)
                                        .title_for(config.locale)
                                        .to_owned()
                                })
                            })
                            .unwrap_or_else(|| seg.clone()),
                    );
                }
                let seg_refs: Vec<&str> = resolved_segments.iter().map(String::as_str).collect();
                row.unscoped(|ui| {
                    for seg_idx in 0..view_state.subpage_stack.len() {
                        let target_subpage = if seg_idx == 0 {
                            None
                        } else {
                            Some(view_state.subpage_stack[seg_idx - 1].clone())
                        };
                        ui.bind_action(
                            win11_breadcrumb_segment_key(SETTINGS_BREADCRUMB_HEADER_KEY, seg_idx),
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
}

/// 渲染滚动区底部的统一标准页尾动作区（默认仅呈现脏态徽章与本页重置按钮，随正文自然滚动）。
fn render_page_footer_actions(
    page: &mut SettingsPage<'_, '_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
) {
    let actions = config.page_footer_actions;
    let show_any_action = (actions.show_dirty_badge && store.is_dirty())
        || actions.show_export_button
        || actions.show_import_button
        || actions.show_page_reset_button
        || actions.show_reset_all_button;
    if !show_any_action {
        return;
    }

    let domain_modified = module_has_modified_settings(store, &view_state.active_module, registry);
    let any_modified = !store.modified_keys().is_empty();
    let can_reset_all = any_modified || view_state.reset_runtime.has_cleanable_targets();
    let active_domain = view_state.active_module.id_str().to_owned();
    let footer_key = mix_key(root_key, 0xc017_f007);

    page.custom_block(footer_key, |block| {
        let mut slot_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(Align::Center)
            .justify(Justify::FlexStart)
            .gap(8.0)
            .flags(NodeFlags::WRAP);
        slot_desc.flex_shrink = 0.0;
        slot_desc.min_width = Dim::px(0.0);

        block.container(mix_key(footer_key, 0x1), slot_desc, |slot| {
            slot.unscoped(|ui| {
                if actions.show_dirty_badge && store.is_dirty() {
                    ui.badge(
                        SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY,
                        BadgeDesc::new(Rect::ZERO, strings.header_unsaved_badge)
                            .variant(BadgeVariant::Warning),
                    );
                }
                if actions.show_page_reset_button {
                    let page_reset_btn = ButtonDesc::label(strings.header_btn_reset_page)
                        .variant(ButtonVariant::Subtle)
                        .size(ButtonSize::Sm)
                        .shell_icon(FluentIcon::Refresh);
                    if domain_modified {
                        ui.button_action(
                            SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY,
                            page_reset_btn,
                            SettingsEvent::ResetDomainRequested(active_domain),
                        );
                    } else {
                        ui.add(
                            SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY,
                            DisabledAwareWidget {
                                inner: page_reset_btn,
                                disabled: true,
                            },
                        );
                    }
                }
                if actions.show_import_button {
                    ui.button_action(
                        SETTINGS_PAGE_FOOTER_IMPORT_KEY,
                        ButtonDesc::label(strings.header_btn_import)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm)
                            .shell_icon(FluentIcon::Download),
                        SettingsEvent::ImportSettingsRequested,
                    );
                }
                if actions.show_export_button {
                    ui.button_action(
                        SETTINGS_PAGE_FOOTER_EXPORT_KEY,
                        ButtonDesc::label(strings.header_btn_export)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm)
                            .shell_icon(FluentIcon::Share),
                        SettingsEvent::ExportSettingsRequested,
                    );
                }
                if actions.show_reset_all_button {
                    let all_reset_btn = ButtonDesc::label(strings.header_btn_reset_all)
                        .variant(ButtonVariant::Subtle)
                        .size(ButtonSize::Sm)
                        .shell_icon(FluentIcon::Refresh);
                    if can_reset_all {
                        ui.button_action(
                            SETTINGS_PAGE_FOOTER_RESET_ALL_KEY,
                            all_reset_btn,
                            SettingsEvent::ResetAllRequested,
                        );
                    } else {
                        ui.add(
                            SETTINGS_PAGE_FOOTER_RESET_ALL_KEY,
                            DisabledAwareWidget {
                                inner: all_reset_btn,
                                disabled: true,
                            },
                        );
                    }
                }
            });
        });
    });
}

/// 渲染框架级可复用「配置导入、导出与全局重置」标准卡片组（供宿主按需挂载至存储或运维类模块）。
///
/// 卡片内操作按钮分配独立于页尾动作区的专属动作键（即使同一模块同时启用
/// [`SettingsPageFooterActionsConfig::all`] 也不会发生节点键冲突），自动绑定并解码为
/// [`SettingsEvent::ImportSettingsRequested`]、[`SettingsEvent::ExportSettingsRequested`] 与
/// [`SettingsEvent::ResetAllRequested`]（全局重置继续走标准化二次确认弹窗）。
///
/// 当宿主未接入 [`crate::reset::ResetBridge`] 时，保持既有 `store.modified_keys().is_empty()` 禁用语义；
/// 若需在配置全部为默认值但存在可清理目标时仍允许触发，请使用
/// [`render_settings_backup_and_reset_section_with_targets`]。
pub fn render_settings_backup_and_reset_section(
    page: &mut SettingsPage<'_, '_>,
    key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
) {
    render_settings_backup_and_reset_section_with_targets(page, key, store, strings, false);
}

/// 同 [`render_settings_backup_and_reset_section`]，但在 `has_cleanable_targets` 为 `true` 时
/// 解除对 `store.modified_keys().is_empty()` 的禁用。
pub fn render_settings_backup_and_reset_section_with_targets(
    page: &mut SettingsPage<'_, '_>,
    key: u64,
    store: &SettingsStore,
    strings: &SettingsStrings,
    has_cleanable_targets: bool,
) {
    let any_modified = !store.modified_keys().is_empty() || has_cleanable_targets;
    page.section(key, strings.backup_reset_section_title, |sec| {
        sec.card(
            mix_key(key, 0x101),
            SettingsIconSlot::fluent(FluentIcon::Download),
            strings.backup_import_title,
            strings.backup_import_desc,
            |right, _| {
                right.unscoped(|ui| {
                    ui.button_action(
                        SETTINGS_BACKUP_SECTION_IMPORT_KEY,
                        ButtonDesc::label(strings.header_btn_import)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm)
                            .shell_icon(FluentIcon::Download),
                        SettingsEvent::ImportSettingsRequested,
                    );
                });
            },
        );
        sec.card(
            mix_key(key, 0x102),
            SettingsIconSlot::fluent(FluentIcon::Share),
            strings.backup_export_title,
            strings.backup_export_desc,
            |right, _| {
                right.unscoped(|ui| {
                    ui.button_action(
                        SETTINGS_BACKUP_SECTION_EXPORT_KEY,
                        ButtonDesc::label(strings.header_btn_export)
                            .variant(ButtonVariant::Subtle)
                            .size(ButtonSize::Sm)
                            .shell_icon(FluentIcon::Share),
                        SettingsEvent::ExportSettingsRequested,
                    );
                });
            },
        );
        sec.card(
            mix_key(key, 0x103),
            SettingsIconSlot::fluent(FluentIcon::Refresh),
            strings.backup_reset_all_title,
            strings.backup_reset_all_desc,
            |right, _| {
                let all_reset_btn = ButtonDesc::label(strings.header_btn_reset_all)
                    .variant(ButtonVariant::Subtle)
                    .size(ButtonSize::Sm)
                    .shell_icon(FluentIcon::Refresh);
                right.unscoped(|ui| {
                    if any_modified {
                        ui.button_action(
                            SETTINGS_BACKUP_SECTION_RESET_ALL_KEY,
                            all_reset_btn,
                            SettingsEvent::ResetAllRequested,
                        );
                    } else {
                        ui.add(
                            SETTINGS_BACKUP_SECTION_RESET_ALL_KEY,
                            DisabledAwareWidget {
                                inner: all_reset_btn,
                                disabled: true,
                            },
                        );
                    }
                });
            },
        );
    });
}

/// 独立渲染设置搜索框及其锚定联想下拉浮层（复用 [`SETTINGS_SEARCH_INPUT_KEY`] 与
/// [`SETTINGS_SEARCH_DROPDOWN_KEY`]，供宿主在融合标题栏等外部槽位中直接挂载）。
///
/// 当 `max_width` 或 `input_height` 为 `None` 时保留默认自适应宽度与标准输入框高度；
/// 传入紧凑高度（如 `Some(28.0)`）可适配融合标题栏内联槽位。
/// 联想下拉面板经 `OverlaySurface::popover` 输出至独立浮层通道，不会被带
/// `NodeFlags::CLIP` 的父容器裁剪。
#[expect(clippy::too_many_arguments)]
pub fn render_settings_search_bar(
    parent: &mut ViewBuilder<'_>,
    container_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    max_width: Option<f32>,
    input_height: Option<f32>,
) {
    let strings = config.resolved_strings();
    render_settings_search_bar_with_strings(
        parent,
        container_key,
        config,
        store,
        view_state,
        registry,
        &strings,
        max_width,
        input_height,
    );
}

fn render_centered_search_bar(
    parent: &mut ViewBuilder<'_>,
    root_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
) {
    let mut wrap_desc = RawNodeDesc::container()
        .row()
        .width(Dim::percent(100.0))
        .justify(Justify::FlexStart)
        .align(Align::Center)
        .padding(Edges::ltrb(0.0, 0.0, 0.0, 12.0));
    wrap_desc.flex_shrink = 0.0;
    wrap_desc.min_width = Dim::px(0.0);

    parent.container(mix_key(root_key, 0xc017_5ea0), wrap_desc, |row| {
        render_settings_search_bar_with_strings(
            row,
            mix_key(root_key, 0xc017_5ea1),
            config,
            store,
            view_state,
            registry,
            strings,
            Some(480.0),
            None,
        );
    });
}

#[expect(clippy::too_many_arguments)]
pub(super) fn render_settings_search_bar_with_strings(
    parent: &mut ViewBuilder<'_>,
    container_key: u64,
    config: &SettingsViewConfig<'_>,
    store: &SettingsStore,
    view_state: &SettingsViewState,
    registry: &SettingsRegistry,
    strings: &SettingsStrings,
    max_width: Option<f32>,
    input_height: Option<f32>,
) {
    if !registry.search_enabled() {
        return;
    }

    let viewport_rect = parent.viewport_rect();
    let has_query = !view_state.search_query.trim().is_empty();
    let effective_max_width = max_width.filter(|w| w.is_finite() && *w > 0.0);
    let effective_height = input_height.filter(|h| h.is_finite() && *h > 0.0);

    let mut slot_desc = RawNodeDesc::container().column().width(Dim::percent(100.0));
    if let Some(w) = effective_max_width {
        slot_desc.max_width = Dim::px(w);
    }
    slot_desc.min_width = Dim::px(0.0);
    slot_desc.flex_shrink = 1.0;

    parent.container(container_key, slot_desc, |slot| {
        let effective_anchor = slot
            .widget_rect(SETTINGS_SEARCH_INPUT_KEY)
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| {
                compute_search_anchor_fallback(
                    viewport_rect,
                    config.show_sidebar,
                    config.resolved_sidebar_width(viewport_rect.size.x),
                    effective_max_width,
                    effective_height,
                )
            });

        let full_page_search_active = config.search_result_mode
            == SettingsSearchResultMode::DropdownAndFullPage
            && registry.search_enabled()
            && has_query;

        slot.unscoped(|ui| {
            let input_desc = TextInputDesc::new(Rect::ZERO)
                .placeholder(strings.search_placeholder)
                .clearable(true);
            if let Some(h) = effective_height {
                let mut input_layout = RawNodeDesc::container()
                    .width(Dim::percent(100.0))
                    .height(Dim::px(h))
                    .flags(NodeFlags::CLIP);
                input_layout.min_width = Dim::px(0.0);
                input_layout.flex_shrink = 1.0;
                ui.add_with_layout(SETTINGS_SEARCH_INPUT_KEY, input_layout, input_desc);
            } else {
                ui.text_input(SETTINGS_SEARCH_INPUT_KEY, input_desc);
            }

            if should_show_search_dropdown(
                view_state.search_dropdown_open,
                has_query,
                full_page_search_active,
            ) {
                let hits = SettingsSearchIndex::search_with_store(
                    registry,
                    store,
                    Some(view_state),
                    &view_state.search_query,
                    config.locale,
                    config.max_search_results.max(1),
                );
                let dropdown_items: Vec<InputDropdownItem> = if hits.is_empty() {
                    vec![
                        InputDropdownItem::new(
                            "settings.search.no_results",
                            strings.search_no_results,
                        )
                        .with_enabled(false),
                    ]
                } else {
                    hits.iter()
                        .enumerate()
                        .map(|(idx, hit)| {
                            let row_key =
                                input_dropdown_row_node(SETTINGS_SEARCH_DROPDOWN_KEY, idx);
                            ui.bind_action(row_key, search_hit_event(hit));
                            let leading_icon = registry
                                .find_module(&hit.module_id)
                                .map(|m| m.icon.clone())
                                .unwrap_or_else(|| WidgetIcon::from(FluentIcon::Search));
                            InputDropdownItem::new(hit.item_id.clone(), hit.title.clone())
                                .with_leading_icon(leading_icon)
                                .with_trailing_text(hit.module_title.clone())
                        })
                        .collect()
                };

                let selected_index = if hits.is_empty() {
                    None
                } else {
                    view_state
                        .search_highlighted_index
                        .map(|idx| idx.min(hits.len() - 1))
                };

                let mut dropdown_desc = InputDropdownDesc::new(effective_anchor, viewport_rect)
                    .with_density(InputDropdownDensity::Comfortable)
                    .with_min_panel_width(360.0)
                    .with_items(dropdown_items)
                    .with_show_leading_icons(!hits.is_empty())
                    .with_selected_index(selected_index);

                let show_footer = config.show_search_shortcut_footer
                    && store
                        .builtin()
                        .input_and_search
                        .show_dropdown_shortcut_footer;
                if show_footer {
                    dropdown_desc = dropdown_desc.with_footer(
                        InputDropdownFooter::new()
                            .with_caption(strings.search_shortcut_footer_caption)
                            .with_shortcut_popover_title(strings.search_shortcut_popover_title)
                            .with_shortcuts(vec![
                                InputDropdownShortcutItem::new(
                                    strings.search_shortcut_navigate,
                                    "Up / Down",
                                )
                                .with_keys(vec!["Up".to_owned(), "Down".to_owned()]),
                                InputDropdownShortcutItem::new(
                                    strings.search_shortcut_open,
                                    "Enter",
                                ),
                                InputDropdownShortcutItem::new(
                                    strings.search_shortcut_clear,
                                    "Esc",
                                ),
                            ]),
                    );
                }

                ui.add(
                    SETTINGS_SEARCH_DROPDOWN_KEY,
                    SettingsSearchDropdownWidget::new(dropdown_desc),
                );
            }
        });
    });
}

/// 计算搜索联想浮层首帧回退锚点：
/// - 宽屏且启用内置侧栏时锚定至左侧边栏标题下方（`x = viewport.x + SETTINGS_SIDEBAR_PADDING_X`）；
/// - 窄屏抽屉态或无侧栏时回退左对齐至内容区左缘，消除首帧浮层跨区瞬移闪烁。
fn compute_search_anchor_fallback(
    viewport_rect: Rect,
    show_sidebar: bool,
    sidebar_width: f32,
    effective_max_width: Option<f32>,
    effective_height: Option<f32>,
) -> Rect {
    let narrow = viewport_rect.size.x < typography::geometry::SETTINGS_NAV_COLLAPSE_BREAKPOINT;
    let h = effective_height.unwrap_or(typography::geometry::INPUT_HEIGHT);
    if show_sidebar && !narrow {
        let pad_x = typography::geometry::SETTINGS_SIDEBAR_PADDING_X;
        let net_w = (sidebar_width - pad_x * 2.0).max(120.0);
        let w = match effective_max_width {
            Some(max_w) => net_w.min(max_w.max(120.0)),
            None => net_w,
        };
        // 侧栏顶部内边距 16px + TITLE_LARGE 标题行约 36px + 头部间距 10px = 62px。
        return Rect::new(
            viewport_rect.origin.x + pad_x,
            viewport_rect.origin.y + 62.0,
            w,
            h,
        );
    }
    let page_pad_x = if narrow {
        typography::geometry::SETTINGS_PAGE_PADDING_NARROW
    } else {
        typography::geometry::SETTINGS_PAGE_PADDING_WIDE
    };
    let fallback_max = effective_max_width.unwrap_or(480.0);
    let available = (viewport_rect.width() - page_pad_x * 2.0).max(200.0);
    let w = available.clamp(200.0, fallback_max.max(200.0));
    let x = viewport_rect.origin.x + page_pad_x;
    Rect::new(x, viewport_rect.origin.y + 24.0, w, h)
}

/// 判断搜索联想下拉浮层是否应显示（`DropdownAndFullPage` 全页搜索激活时互斥隐藏下拉，G1 BG-12）。
const fn should_show_search_dropdown(
    dropdown_open: bool,
    has_query: bool,
    full_page_search_active: bool,
) -> bool {
    dropdown_open && has_query && !full_page_search_active
}

#[cfg(test)]
mod t04_header_tests {
    use super::*;

    #[test]
    fn search_dropdown_mutually_exclusive_with_full_page_search() {
        assert!(should_show_search_dropdown(true, true, false));
        assert!(!should_show_search_dropdown(true, true, true));
        assert!(!should_show_search_dropdown(true, false, false));
        assert!(!should_show_search_dropdown(false, true, false));
    }

    #[test]
    fn search_anchor_fallback_left_aligns_wide_and_narrow() {
        let wide = Rect::new(0.0, 0.0, 1280.0, 800.0);
        // 宽屏侧栏态：锚定至左侧边栏标题行下方，左缘齐平 12px，宽度占满侧栏净宽 (260 - 24 = 236)。
        let anchor_sidebar = compute_search_anchor_fallback(wide, true, 260.0, None, None);
        assert_eq!(
            anchor_sidebar.origin.x,
            typography::geometry::SETTINGS_SIDEBAR_PADDING_X
        );
        assert_eq!(anchor_sidebar.width(), 236.0);
        assert!(anchor_sidebar.origin.y > 24.0);

        // 宽屏无侧栏态：回退至内容区左缘。
        let anchor_no_sidebar =
            compute_search_anchor_fallback(wide, false, 260.0, Some(480.0), None);
        assert_eq!(
            anchor_no_sidebar.origin.x,
            typography::geometry::SETTINGS_PAGE_PADDING_WIDE
        );
        assert_eq!(anchor_no_sidebar.width(), 480.0);

        // 窄屏抽屉态：回退至内容区左缘（窄屏内边距）。
        let narrow = Rect::new(0.0, 0.0, 400.0, 720.0);
        let anchor_narrow = compute_search_anchor_fallback(narrow, true, 240.0, Some(480.0), None);
        assert_eq!(
            anchor_narrow.origin.x,
            typography::geometry::SETTINGS_PAGE_PADDING_NARROW
        );
        assert!(anchor_narrow.width() <= 400.0);
    }
}
