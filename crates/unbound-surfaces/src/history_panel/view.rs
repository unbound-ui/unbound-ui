//! 历史面板声明式双形态只读视图渲染器（载体无关、零磁盘 I/O）。
//!
//! 严格遵循以下架构契约：
//! - **双形态渲染**：[`HistoryPanelMode::Embedded`] 不渲染浮窗外壳与关闭按钮；
//!   [`HistoryPanelMode::Floating`] 渲染悬浮模式标识与关闭操作，并配合安全区钳制偏移；
//! - **显式滚动持久化**：主滚动容器显式消费 `view_state.scroll_persistence`；
//! - **7 语种编译期词典**：全部可见文案与无障碍标签均来自 [`SurfaceStrings`]；
//! - **零业务语义耦合**：仅消费域名无关的 [`HistoryTreeSnapshot`]。

use unbound_app::prelude::{Dim, RawNodeDesc};
use unbound_app::{Role, ScopeId, ScrollViewConfig, ViewBuilder, mix_key};
use unbound_i18n::Locale;
use unbound_icons::FluentIcon;
use unbound_widgets::{BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant};

use crate::i18n::SurfaceStrings;

use super::event::{
    HISTORY_CLEAR_KEY, HISTORY_CLOSE_KEY, HISTORY_COLLAPSE_ALL_KEY, HISTORY_EXPAND_ALL_KEY,
    HISTORY_REDO_KEY, HISTORY_UNDO_KEY, HistoryPanelActionDecoder,
};
use super::model::{HistoryBadgeTone, HistoryFlatRow, HistoryTreeSnapshot};
use super::state::{HistoryPanelMode, HistoryPanelViewState};

/// 历史面板声明式渲染配置。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct HistoryPanelViewConfig {
    /// 当前界面语言（驱动 7 语种静态词典）。
    pub locale: Locale,
    /// 可选覆盖单次渲染的可见行数上限（`None` 时按视口高度与 `virtual_config` 计算）。
    pub max_visible_rows: Option<usize>,
}

impl Default for HistoryPanelViewConfig {
    fn default() -> Self {
        Self {
            locale: Locale::EnUs,
            max_visible_rows: None,
        }
    }
}

impl HistoryPanelViewConfig {
    /// 使用指定语言创建默认渲染配置。
    #[must_use]
    pub const fn new(locale: Locale) -> Self {
        Self {
            locale,
            max_visible_rows: None,
        }
    }

    /// 限制单次渲染的可见行数上限（供嵌入紧凑槽位或测试使用）。
    #[must_use]
    pub const fn with_max_visible_rows(mut self, max_visible_rows: usize) -> Self {
        self.max_visible_rows = Some(max_visible_rows);
        self
    }
}

/// 将历史徽标语义色系映射至 `unbound-widgets` 的 [`BadgeVariant`]。
#[must_use]
const fn map_badge_variant(tone: HistoryBadgeTone) -> BadgeVariant {
    match tone {
        HistoryBadgeTone::Neutral => BadgeVariant::Neutral,
        HistoryBadgeTone::Primary => BadgeVariant::Primary,
        HistoryBadgeTone::Success => BadgeVariant::Success,
        HistoryBadgeTone::Warning => BadgeVariant::Warning,
        HistoryBadgeTone::Error => BadgeVariant::Error,
    }
}

/// 渲染工具栏（撤销、重做、展开/折叠全部、清空历史）。
fn render_toolbar(
    view: &mut ViewBuilder<'_>,
    key: u64,
    strings: &SurfaceStrings,
    has_groups: bool,
) {
    view.row_start(mix_key(key, 0x10), 4.0, |row| {
        row.button(
            HISTORY_UNDO_KEY,
            ButtonDesc::icon_btn(strings.history_panel_action_undo)
                .with_shell_icon(FluentIcon::Undo)
                .with_variant(ButtonVariant::Subtle)
                .with_size(ButtonSize::Sm),
        );
        row.button(
            HISTORY_REDO_KEY,
            ButtonDesc::icon_btn(strings.history_panel_action_redo)
                .with_shell_icon(FluentIcon::Redo)
                .with_variant(ButtonVariant::Subtle)
                .with_size(ButtonSize::Sm),
        );
        if has_groups {
            row.button(
                HISTORY_EXPAND_ALL_KEY,
                ButtonDesc::icon_btn(strings.history_panel_action_expand_all)
                    .with_shell_icon(FluentIcon::ChevronDown)
                    .with_variant(ButtonVariant::Subtle)
                    .with_size(ButtonSize::Sm),
            );
            row.button(
                HISTORY_COLLAPSE_ALL_KEY,
                ButtonDesc::icon_btn(strings.history_panel_action_collapse_all)
                    .with_shell_icon(FluentIcon::ChevronRight)
                    .with_variant(ButtonVariant::Subtle)
                    .with_size(ButtonSize::Sm),
            );
        }
        row.spacer(mix_key(key, 0x11));
        row.button(
            HISTORY_CLEAR_KEY,
            ButtonDesc::icon_btn(strings.history_panel_action_clear)
                .with_shell_icon(FluentIcon::Delete)
                .with_variant(ButtonVariant::Subtle)
                .with_size(ButtonSize::Sm),
        );
    });
}

/// 渲染悬浮形态专属头部（模式标签与关闭按钮；嵌入形态不调用）。
fn render_floating_chrome_header(view: &mut ViewBuilder<'_>, key: u64, strings: &SurfaceStrings) {
    view.row_between(mix_key(key, 0x20), |row| {
        row.row_start_grow(mix_key(key, 0x21), 6.0, |left| {
            left.text_primary(mix_key(key, 0x22), strings.history_panel_title, 13.0, 600);
            left.badge(
                mix_key(key, 0x23),
                BadgeDesc::tag(strings.history_panel_mode_floating).variant(BadgeVariant::Neutral),
            );
        });
        row.button(
            HISTORY_CLOSE_KEY,
            ButtonDesc::icon_btn(strings.history_panel_action_close)
                .with_shell_icon(FluentIcon::Close)
                .with_variant(ButtonVariant::Subtle)
                .with_size(ButtonSize::Sm),
        );
    });
}

/// 渲染单条历史扁平行。
fn render_history_row(
    view: &mut ViewBuilder<'_>,
    base_key: u64,
    row_idx: usize,
    item: &HistoryFlatRow,
    strings: &SurfaceStrings,
) {
    let row_key = mix_key(base_key, row_idx as u64);
    view.row_start(row_key, 4.0, |row| {
        if item.is_group {
            let toggle_icon = if item.is_expanded {
                FluentIcon::ChevronDown
            } else {
                FluentIcon::ChevronRight
            };
            row.button(
                HistoryPanelActionDecoder::toggle_group_key(row_idx),
                ButtonDesc::icon_btn(strings.history_panel_action_jump)
                    .with_shell_icon(toggle_icon)
                    .with_variant(ButtonVariant::Subtle)
                    .with_size(ButtonSize::Sm),
            );
        }

        let mut btn = ButtonDesc::list_item(&item.label, item.is_active).with_size(ButtonSize::Sm);
        if item.is_branch {
            btn = btn.with_shell_icon(FluentIcon::GitBranch);
        }
        row.button(HistoryPanelActionDecoder::jump_to_key(row_idx), btn);

        if let Some(scope_tag) = &item.scope_tag {
            row.badge(
                mix_key(row_key, 0x01),
                BadgeDesc::tag(scope_tag.as_str()).variant(BadgeVariant::Neutral),
            );
        }
        if let Some(badge) = &item.badge {
            row.badge(
                mix_key(row_key, 0x02),
                BadgeDesc::tag(badge.label.as_str()).variant(map_badge_variant(badge.tone)),
            );
        }
        if item.is_branch {
            row.badge(
                mix_key(row_key, 0x03),
                BadgeDesc::tag(strings.history_panel_badge_branch).variant(BadgeVariant::Warning),
            );
        }
    });
}

/// 渲染虚拟滚动固定高度占位节点（用于维持总滚动高度与行偏移）。
fn render_virtual_spacer(view: &mut ViewBuilder<'_>, key: u64, height_px: f32) {
    if height_px > 0.0 && height_px.is_finite() {
        let mut desc = RawNodeDesc::container();
        desc.height = Dim::px(height_px);
        desc.flex_shrink = 0.0;
        let _ = view.container(key, desc, |_| {});
    }
}

/// 渲染载体无关的只读历史记录面板视图，并自动同步 `dataset_epoch`（防止 Ghost 过渡）。
pub fn render_history_panel_view_synced(
    view: &mut ViewBuilder<'_>,
    key: u64,
    config: &HistoryPanelViewConfig,
    snapshot: &HistoryTreeSnapshot,
    view_state: &mut HistoryPanelViewState,
) {
    let _ = view_state.sync_dataset_epoch(snapshot.dataset_epoch);
    render_history_panel_view(view, key, config, snapshot, view_state);
}

/// 渲染载体无关的只读历史记录面板视图。
///
/// - `HistoryPanelMode::Embedded`：直接挂载工具栏与虚拟滚动内容区，无浮窗外壳；
/// - `HistoryPanelMode::Floating`：追加悬浮头部与关闭操作；
/// - 主滚动容器显式声明 `view_state.scroll_persistence()`（ADR-0062）；
/// - 调用方若持有 `&mut HistoryPanelViewState`，优先使用 [`render_history_panel_view_synced`]
///   或在每帧渲染前调用 `view_state.sync_dataset_epoch(snapshot.dataset_epoch)`。
pub fn render_history_panel_view(
    view: &mut ViewBuilder<'_>,
    key: u64,
    config: &HistoryPanelViewConfig,
    snapshot: &HistoryTreeSnapshot,
    view_state: &HistoryPanelViewState,
) {
    let strings = SurfaceStrings::for_locale(config.locale);
    let rows = snapshot.flatten_visible(&view_state.expanded_ids);
    let has_groups = !snapshot.collect_group_ids().is_empty();
    let viewport_h = view.viewport_rect().size.y;
    let window = view_state.virtual_window(rows.len(), viewport_h, snapshot.dataset_epoch);
    let slice_end = config.max_visible_rows.map_or(window.end_index, |limit| {
        window
            .start_index
            .saturating_add(limit)
            .min(window.end_index)
    });
    let visible_rows = rows.get(window.start_index..slice_end).unwrap_or(&[]);

    view.landmark_scope(ScopeId::from_raw(mix_key(key, 0x4850_0001)), |view| {
        view.declare_semantic(key, Role::Region, strings.history_panel_landmark_label);
        let _ = view.column(key, |col| {
            if view_state.mode == HistoryPanelMode::Floating {
                render_floating_chrome_header(col, key, &strings);
            }
            render_toolbar(col, key, &strings, has_groups);

            let scroll_key = mix_key(key, 0x30);
            let scroll_config =
                ScrollViewConfig::vertical().persistence(view_state.scroll_persistence().clone());

            let _ = col.scroll_view(scroll_key, scroll_config, |scroll| {
                if visible_rows.is_empty()
                    && window.top_spacer_px == 0.0
                    && window.bottom_spacer_px == 0.0
                {
                    let _ =
                        scroll.text_muted(mix_key(key, 0x40), strings.history_panel_empty, 12.0);
                    return;
                }
                render_virtual_spacer(scroll, mix_key(key, 0x48), window.top_spacer_px);
                for (offset, item) in visible_rows.iter().enumerate() {
                    let row_idx = window.start_index + offset;
                    render_history_row(scroll, mix_key(key, 0x50), row_idx, item, &strings);
                }
                render_virtual_spacer(scroll, mix_key(key, 0x49), window.bottom_spacer_px);
            });
        });
    });
}
