use unbound_app::prelude::TextStyle;
use unbound_app::{Role, ScopeId, ScrollViewConfig, ViewBuilder, const_fnv1a_hash, mix_key};
use unbound_i18n::Locale;
use unbound_icons::FluentIcon;
use unbound_widgets::{
    BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant, CardDesc, DividerDesc,
    ProgressDesc, SearchBoxDesc, SearchBoxMode, TaskActivityItem, TaskFilter, TaskHudState,
    TaskProgress, TaskStatus,
};

use crate::i18n::SurfaceStrings;

use super::event::{TASK_FILTER_ORDER, TaskCenterActionDecoder};
use super::state::{TaskCenterTab, TaskCenterViewState};

pub const TASK_CENTER_DEFAULT_KEY: u64 =
    const_fnv1a_hash("unbound_surfaces.task_center.root", 0, 0);

#[must_use]
pub const fn task_center_search_key(root_key: u64) -> u64 {
    mix_key(root_key, 0x5443_0004)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskCenterViewConfig {
    pub show_search: bool,
    pub show_filter_bar: bool,
    pub show_history_section: bool,
    pub show_progress_bar: bool,
    pub show_transfer_stats: bool,
    pub show_detail: bool,
    pub show_badge: bool,
}

impl Default for TaskCenterViewConfig {
    fn default() -> Self {
        Self {
            show_search: true,
            show_filter_bar: true,
            show_history_section: true,
            show_progress_bar: true,
            show_transfer_stats: true,
            show_detail: true,
            show_badge: true,
        }
    }
}

impl TaskCenterViewConfig {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn with_search(mut self, show: bool) -> Self {
        self.show_search = show;
        self
    }

    #[must_use]
    pub const fn with_filter_bar(mut self, show: bool) -> Self {
        self.show_filter_bar = show;
        self
    }

    #[must_use]
    pub const fn with_history_section(mut self, show: bool) -> Self {
        self.show_history_section = show;
        self
    }

    #[must_use]
    pub const fn with_progress_bar(mut self, show: bool) -> Self {
        self.show_progress_bar = show;
        self
    }

    #[must_use]
    pub const fn with_transfer_stats(mut self, show: bool) -> Self {
        self.show_transfer_stats = show;
        self
    }

    #[must_use]
    pub const fn with_detail(mut self, show: bool) -> Self {
        self.show_detail = show;
        self
    }

    #[must_use]
    pub const fn with_badge(mut self, show: bool) -> Self {
        self.show_badge = show;
        self
    }
}

pub fn render_task_center_view(
    vb: &mut ViewBuilder<'_>,
    state: &TaskHudState,
    view_state: &TaskCenterViewState,
    config: &TaskCenterViewConfig,
    locale: Locale,
) {
    render_task_center_view_keyed(
        vb,
        TASK_CENTER_DEFAULT_KEY,
        state,
        view_state,
        config,
        locale,
    );
}

pub fn render_task_center_view_keyed(
    vb: &mut ViewBuilder<'_>,
    key: u64,
    state: &TaskHudState,
    view_state: &TaskCenterViewState,
    config: &TaskCenterViewConfig,
    locale: Locale,
) {
    let strings = SurfaceStrings::for_locale(locale);
    let projection = view_state.collect_render_projection(state, &TASK_FILTER_ORDER);
    let active_items = projection.active_items;
    let history_items = projection.history_items;
    let has_active_filters = view_state.has_active_filters();
    let has_terminal_active = projection.has_terminal_active;
    let show_active = view_state.shows_active_section();
    let show_history = view_state.shows_history_section(config.show_history_section);

    vb.landmark_scope(ScopeId::from_raw(mix_key(key, 0x5443_f600)), |vb| {
        vb.declare_semantic(key, Role::Region, strings.task_center_title);
        vb.column(key, |root| {
            root.row_between(mix_key(key, 0x5443_0001), |header| {
                header.text_primary(
                    mix_key(key, 0x5443_0002),
                    strings.task_center_title,
                    18.0,
                    600,
                );
                let visible_total = if show_active { active_items.len() } else { 0 }
                    + if show_history { history_items.len() } else { 0 };
                let count_text = strings.fmt_task_center_count(visible_total);
                header.text_muted(mix_key(key, 0x5443_0003), count_text, 12.0);
            });

            if config.show_history_section {
                root.row_between(mix_key(key, 0x5443_0006), |bar| {
                    bar.row_center(mix_key(key, 0x5443_0007), 6.0, |tabs| {
                        for tab in TaskCenterTab::ALL {
                            let is_selected = view_state.active_tab == tab;
                            let mut tab_btn =
                                ButtonDesc::new(Default::default(), tab_label(tab, strings))
                                    .with_size(ButtonSize::Sm)
                                    .with_variant(if is_selected {
                                        ButtonVariant::Secondary
                                    } else {
                                        ButtonVariant::Subtle
                                    });
                            tab_btn.active_selected = is_selected;
                            tabs.button(TaskCenterActionDecoder::tab_key(tab), tab_btn);
                        }
                    });
                    if view_state.active_tab == TaskCenterTab::Both {
                        let toggle_label = if view_state.show_history {
                            strings.task_center_action_toggle_history_hide
                        } else {
                            strings.task_center_action_toggle_history_show
                        };
                        let mut toggle_btn = ButtonDesc::new(Default::default(), toggle_label)
                            .with_size(ButtonSize::Sm)
                            .with_variant(ButtonVariant::Subtle);
                        toggle_btn.shell_icon = Some(if view_state.show_history {
                            FluentIcon::ChevronDown
                        } else {
                            FluentIcon::ChevronRight
                        });
                        bar.button(TaskCenterActionDecoder::toggle_history_key(), toggle_btn);
                    }
                });
            }

            if config.show_search {
                root.row_start(mix_key(key, 0x5443_0008), 6.0, |search_row| {
                    let mut search_desc = SearchBoxDesc::new(Default::default())
                        .with_label(strings.task_center_title)
                        .with_placeholder(strings.task_center_search_placeholder);
                    search_desc.mode = SearchBoxMode::InlineFilter;
                    search_row.search_box(task_center_search_key(key), search_desc);

                    if !view_state.search_query.is_empty() {
                        let mut clear_search_btn =
                            ButtonDesc::icon_btn(strings.task_center_action_clear_search)
                                .with_shell_icon(FluentIcon::Close)
                                .with_variant(ButtonVariant::Subtle)
                                .with_size(ButtonSize::Sm);
                        clear_search_btn.accessible_name =
                            Some(strings.task_center_action_clear_search.to_owned());
                        search_row.button(
                            TaskCenterActionDecoder::clear_search_key(),
                            clear_search_btn,
                        );
                    }
                });
            }

            if config.show_filter_bar {
                root.row_wrap(mix_key(key, 0x5443_0005), 6.0, |filters| {
                    for (filter_idx, filter) in TASK_FILTER_ORDER.into_iter().enumerate() {
                        let count = projection.filter_counts[filter_idx];
                        let label = format!("{} ({count})", filter_label(filter, strings));
                        let is_selected = view_state.filter == filter;
                        let mut btn = ButtonDesc::new(Default::default(), label)
                            .with_size(ButtonSize::Sm)
                            .with_variant(if is_selected {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Subtle
                            });
                        btn.active_selected = is_selected;
                        filters.button(TaskCenterActionDecoder::filter_key(filter), btn);
                    }
                });
            }

            let scroll_cfg = ScrollViewConfig::vertical()
                .persistence(view_state.content_scroll.persistence.clone());
            root.scroll_view(view_state.content_scroll.id, scroll_cfg, |scroll| {
                scroll.column(mix_key(key, 0x5443_0010), |body| {
                    if show_active {
                        render_active_section(
                            body,
                            key,
                            &active_items,
                            has_terminal_active,
                            &TaskSectionRenderCtx {
                                total_count: projection.active_total,
                                has_active_filters,
                                config,
                                strings,
                                locale,
                            },
                        );
                    }

                    if show_active && show_history {
                        body.divider(
                            mix_key(key, 0x5443_0020),
                            DividerDesc::horizontal(Default::default()),
                        );
                    }

                    if show_history {
                        render_history_section(
                            body,
                            key,
                            &history_items,
                            !state.history().is_empty(),
                            &TaskSectionRenderCtx {
                                total_count: projection.history_total,
                                has_active_filters,
                                config,
                                strings,
                                locale,
                            },
                        );
                    }
                });
            });
        });
    });
}

struct TaskSectionRenderCtx<'a> {
    total_count: usize,
    has_active_filters: bool,
    config: &'a TaskCenterViewConfig,
    strings: SurfaceStrings,
    locale: Locale,
}

fn render_active_section(
    vb: &mut ViewBuilder<'_>,
    key: u64,
    items: &[&TaskActivityItem],
    has_terminal_active: bool,
    ctx: &TaskSectionRenderCtx<'_>,
) {
    vb.column(mix_key(key, 0x5443_0100), |section| {
        section.row_between(mix_key(key, 0x5443_0101), |hdr| {
            hdr.row_start_grow(mix_key(key, 0x5443_0105), 8.0, |left| {
                left.text_primary(
                    mix_key(key, 0x5443_0102),
                    ctx.strings.task_center_active_section,
                    14.0,
                    600,
                );
                left.text_muted(
                    mix_key(key, 0x5443_0103),
                    ctx.strings.fmt_task_center_count(items.len()),
                    12.0,
                );
            });
            if has_terminal_active {
                let mut clear_completed_btn = ButtonDesc::new(
                    Default::default(),
                    ctx.strings.task_center_action_clear_completed,
                )
                .with_size(ButtonSize::Sm)
                .with_variant(ButtonVariant::Subtle);
                clear_completed_btn.shell_icon = Some(FluentIcon::Check);
                hdr.button(
                    TaskCenterActionDecoder::clear_completed_key(),
                    clear_completed_btn,
                );
            }
        });

        if items.is_empty() {
            if ctx.total_count > 0 && ctx.has_active_filters {
                section.row_between(mix_key(key, 0x5443_0106), |empty_row| {
                    empty_row.text_muted_wrap(
                        mix_key(key, 0x5443_0104),
                        ctx.strings.task_center_no_match,
                        TextStyle::sized(13.0),
                    );
                    let reset_btn = ButtonDesc::new(
                        Default::default(),
                        ctx.strings.task_center_action_reset_filters,
                    )
                    .with_size(ButtonSize::Sm)
                    .with_variant(ButtonVariant::Secondary);
                    empty_row.button(TaskCenterActionDecoder::reset_filters_key(), reset_btn);
                });
            } else {
                section.text_muted_wrap(
                    mix_key(key, 0x5443_0104),
                    ctx.strings.task_center_empty,
                    TextStyle::sized(13.0),
                );
            }
        } else {
            for item in items {
                render_task_row(section, item, false, ctx.config, ctx.strings, ctx.locale);
            }
        }
    });
}

fn render_history_section(
    vb: &mut ViewBuilder<'_>,
    key: u64,
    items: &[&TaskActivityItem],
    can_clear: bool,
    ctx: &TaskSectionRenderCtx<'_>,
) {
    vb.column(mix_key(key, 0x5443_0200), |section| {
        section.row_between(mix_key(key, 0x5443_0201), |hdr| {
            hdr.row_start_grow(mix_key(key, 0x5443_0202), 8.0, |left| {
                left.text_primary(
                    mix_key(key, 0x5443_0203),
                    ctx.strings.task_center_history_section,
                    14.0,
                    600,
                );
                left.text_muted(
                    mix_key(key, 0x5443_0204),
                    ctx.strings.fmt_task_center_count(items.len()),
                    12.0,
                );
            });

            if can_clear {
                let mut clear_btn = ButtonDesc::new(
                    Default::default(),
                    ctx.strings.task_center_action_clear_history,
                )
                .with_size(ButtonSize::Sm)
                .with_variant(ButtonVariant::Subtle);
                clear_btn.shell_icon = Some(FluentIcon::Delete);
                hdr.button(TaskCenterActionDecoder::clear_history_key(), clear_btn);
            }
        });

        if items.is_empty() {
            if ctx.total_count > 0 && ctx.has_active_filters {
                section.row_between(mix_key(key, 0x5443_0206), |empty_row| {
                    empty_row.text_muted_wrap(
                        mix_key(key, 0x5443_0205),
                        ctx.strings.task_center_no_match,
                        TextStyle::sized(13.0),
                    );
                    let reset_btn = ButtonDesc::new(
                        Default::default(),
                        ctx.strings.task_center_action_reset_filters,
                    )
                    .with_size(ButtonSize::Sm)
                    .with_variant(ButtonVariant::Secondary);
                    empty_row.button(TaskCenterActionDecoder::reset_filters_key(), reset_btn);
                });
            } else {
                section.text_muted_wrap(
                    mix_key(key, 0x5443_0205),
                    ctx.strings.task_center_history_empty,
                    TextStyle::sized(13.0),
                );
            }
        } else {
            for item in items {
                render_task_row(section, item, true, ctx.config, ctx.strings, ctx.locale);
            }
        }
    });
}

fn render_task_row(
    vb: &mut ViewBuilder<'_>,
    item: &TaskActivityItem,
    is_history: bool,
    config: &TaskCenterViewConfig,
    strings: SurfaceStrings,
    locale: Locale,
) {
    let salt = if is_history { 0x5443_2000 } else { 0x5443_1000 };
    let row_key = mix_key(item.id, salt);
    let card_desc = CardDesc::new(Default::default());

    vb.card(row_key, card_desc, |card| {
        card.column(mix_key(row_key, 1), |col| {
            col.row_between(mix_key(row_key, 2), |top| {
                top.text_primary_wrap(
                    mix_key(row_key, 3),
                    item.title.clone(),
                    TextStyle::sized(13.0),
                );
                top.row_center(mix_key(row_key, 4), 6.0, |badges| {
                    if config.show_badge
                        && let Some(custom_badge) = item.badge.as_deref()
                    {
                        badges.badge(mix_key(row_key, 5), BadgeDesc::tag(custom_badge));
                    }
                    let mut status_badge = BadgeDesc::tag(item.status.localized_label(locale));
                    status_badge.variant = status_badge_variant(item.status);
                    status_badge.dot = item.status.is_active();
                    badges.badge(mix_key(row_key, 6), status_badge);
                });
            });

            if !is_history && config.show_progress_bar && item.status.is_active() {
                let mut progress_desc = ProgressDesc::new(Default::default());
                match item.progress_mode {
                    TaskProgress::Determinate(fraction) => {
                        let safe_fraction = if fraction.is_finite() {
                            fraction.clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        progress_desc.value = Some(safe_fraction);
                    }
                    TaskProgress::Indeterminate => {
                        progress_desc.value = None;
                    }
                }
                progress_desc.label = item.title.clone();
                col.progress(mix_key(row_key, 7), progress_desc);
            }

            if config.show_transfer_stats
                && let Some(transfer) = item.transfer
            {
                col.text_muted(mix_key(row_key, 8), transfer.format_summary(), 11.5);
            } else {
                let subtitle = item.subtitle_text();
                if !subtitle.trim().is_empty() {
                    col.text_muted_wrap(mix_key(row_key, 8), subtitle, TextStyle::sized(11.5));
                }
            }

            if config.show_detail
                && let Some(detail) = item.detail.as_deref()
            {
                col.text_muted_wrap(mix_key(row_key, 9), detail, TextStyle::sized(11.5));
            }

            let can_cancel = !is_history && item.cancellable && item.status.is_active();
            let can_retry = item.retryable && item.status.is_terminal();
            let can_dismiss = !is_history && (item.status.is_terminal() || item.cancellable);
            if can_cancel || can_retry || can_dismiss {
                col.row_start(mix_key(row_key, 10), 6.0, |actions| {
                    if can_cancel {
                        let mut cancel_btn =
                            ButtonDesc::new(Default::default(), strings.task_center_action_cancel)
                                .with_size(ButtonSize::Sm)
                                .with_variant(ButtonVariant::Subtle);
                        cancel_btn.shell_icon = Some(FluentIcon::Stop);
                        actions.button(TaskCenterActionDecoder::cancel_key(item.id), cancel_btn);
                    }
                    if can_retry {
                        let mut retry_btn =
                            ButtonDesc::new(Default::default(), strings.task_center_action_retry)
                                .with_size(ButtonSize::Sm)
                                .with_variant(ButtonVariant::Secondary);
                        retry_btn.shell_icon = Some(FluentIcon::Refresh);
                        actions.button(TaskCenterActionDecoder::retry_key(item.id), retry_btn);
                    }
                    if can_dismiss {
                        let mut dismiss_btn =
                            ButtonDesc::new(Default::default(), strings.task_center_action_dismiss)
                                .with_size(ButtonSize::Sm)
                                .with_variant(ButtonVariant::Subtle);
                        dismiss_btn.shell_icon = Some(FluentIcon::Close);
                        actions.button(TaskCenterActionDecoder::dismiss_key(item.id), dismiss_btn);
                    }
                });
            }
        });
    });
}

const fn tab_label(tab: TaskCenterTab, strings: SurfaceStrings) -> &'static str {
    match tab {
        TaskCenterTab::Both => strings.task_center_tab_both,
        TaskCenterTab::Active => strings.task_center_tab_active,
        TaskCenterTab::History => strings.task_center_tab_history,
    }
}

const fn filter_label(filter: TaskFilter, strings: SurfaceStrings) -> &'static str {
    match filter {
        TaskFilter::All => strings.task_center_filter_all,
        TaskFilter::Active => strings.task_center_filter_active,
        TaskFilter::Warning => strings.task_center_filter_warning,
        TaskFilter::Completed => strings.task_center_filter_completed,
        TaskFilter::Failed => strings.task_center_filter_failed,
        TaskFilter::Cancelled => strings.task_center_filter_cancelled,
    }
}

const fn status_badge_variant(status: TaskStatus) -> BadgeVariant {
    match status {
        TaskStatus::Queued => BadgeVariant::Neutral,
        TaskStatus::Running => BadgeVariant::Primary,
        TaskStatus::Warning => BadgeVariant::Warning,
        TaskStatus::Completed => BadgeVariant::Success,
        TaskStatus::Failed => BadgeVariant::Error,
        TaskStatus::Cancelled => BadgeVariant::Neutral,
    }
}
