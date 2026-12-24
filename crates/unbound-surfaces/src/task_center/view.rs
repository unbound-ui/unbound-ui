//! 载体无关的任务中心声明式视图渲染器（零磁盘 I/O，与 `TaskHudState` 同源零漂移）。
//!
//! - 全部 UI 文案均取自编译期 7 语种 [`SurfaceStrings`] 与 [`TaskStatus::localized_label`]；
//! - 主滚动容器显式消费 `view_state.content_scroll.persistence`（ADR-0062）；
//! - 根容器声明无障碍地标作用域 `landmark_scope` 与语义标签（ADR-0087）。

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

/// 任务中心默认根节点语义键。
pub const TASK_CENTER_DEFAULT_KEY: u64 =
    const_fnv1a_hash("unbound_surfaces.task_center.root", 0, 0);

/// 生成指定根节点键下任务中心搜索框的确定性控件键（供宿主读取/同步 `search_query`）。
#[must_use]
pub const fn task_center_search_key(root_key: u64) -> u64 {
    mix_key(root_key, 0x5443_0004)
}

/// 任务中心声明式视图渲染配置。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskCenterViewConfig {
    /// 是否显示搜索过滤框（默认 `true`）。
    pub show_search: bool,
    /// 是否显示状态筛选条（默认 `true`）。
    pub show_filter_bar: bool,
    /// 是否允许显示历史归档区块（默认 `true`）。
    pub show_history_section: bool,
    /// 是否渲染任务线性进度条（默认 `true`）。
    pub show_progress_bar: bool,
    /// 是否渲染实时字节进度与速率摘要（默认 `true`）。
    pub show_transfer_stats: bool,
    /// 是否渲染任务可扩展 `detail` 文本槽位（默认 `true`）。
    pub show_detail: bool,
    /// 是否渲染任务自定义 `badge` 徽章槽位（默认 `true`）。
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
    /// 创建默认配置（全部区块与扩展槽位默认开启）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 设置是否显示搜索过滤框。
    #[must_use]
    pub const fn with_search(mut self, show: bool) -> Self {
        self.show_search = show;
        self
    }

    /// 设置是否显示状态筛选条。
    #[must_use]
    pub const fn with_filter_bar(mut self, show: bool) -> Self {
        self.show_filter_bar = show;
        self
    }

    /// 设置是否允许显示历史归档区块。
    #[must_use]
    pub const fn with_history_section(mut self, show: bool) -> Self {
        self.show_history_section = show;
        self
    }

    /// 设置是否显示进度条。
    #[must_use]
    pub const fn with_progress_bar(mut self, show: bool) -> Self {
        self.show_progress_bar = show;
        self
    }

    /// 设置是否显示传输速率统计摘要。
    #[must_use]
    pub const fn with_transfer_stats(mut self, show: bool) -> Self {
        self.show_transfer_stats = show;
        self
    }

    /// 设置是否显示 `detail` 扩展文本槽位。
    #[must_use]
    pub const fn with_detail(mut self, show: bool) -> Self {
        self.show_detail = show;
        self
    }

    /// 设置是否显示 `badge` 自定义徽章槽位。
    #[must_use]
    pub const fn with_badge(mut self, show: bool) -> Self {
        self.show_badge = show;
        self
    }
}

/// 渲染载体无关的任务中心面板视图（直接使用 [`TASK_CENTER_DEFAULT_KEY`] 作为根键）。
///
/// 直接借用 `&TaskHudState` 渲染活跃任务与归档历史，与浮动 `TaskHud` 同帧零漂移。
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

/// 使用显式宿主根节点键渲染任务中心面板视图（支持多实例共存）。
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
            // 顶部标题与总数摘要行。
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

            // BG-TC-01：分区切换栏（Both / Active / History）+ 历史区折叠开关。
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

            // BG-TC-02：搜索过滤框（修复 search_query 误写入 placeholder，并提供一键清空按钮）。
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

            // BG-TC-05：状态筛选栏（使用 active_selected 柔和底而非多枚 Primary，并附分类计数）。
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

            // 主滚动区域：显式传递 ScrollPersistence（ADR-0062）。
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

/// 任务分区渲染上下文。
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
            // BG-TC-03：存在终态活跃任务时暴露「清除已完成项」批量归档按钮。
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
            // 标题 + 状态标签 + 自定义 badge 槽位。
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

            // 进度条（非历史项且配置开启）。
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

            // 次级状态 / 阶段 / 速率行。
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

            // 可扩展 detail 槽位（不含任何下游业务语义）。
            if config.show_detail
                && let Some(detail) = item.detail.as_deref()
            {
                col.text_muted_wrap(mix_key(row_key, 9), detail, TextStyle::sized(11.5));
            }

            // 行级操作按钮区。
            let can_cancel = !is_history && item.cancellable && item.status.is_active();
            let can_retry = item.retryable && item.status.is_terminal();
            // BG-TC-04：运行中且不可取消的任务禁止直接移除，防止误藏在途任务。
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
