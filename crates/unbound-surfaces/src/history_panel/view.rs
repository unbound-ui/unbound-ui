use unbound_app::prelude::{
    ControlState, Dim, RawNodeDesc, Rect, TextCtx, UiWidget, Vec2, WidgetInputEvent, WidgetOutput,
    WidgetReduceCtx, WidgetReduceOutcome,
};
use unbound_app::{Edges, Role, ScopeId, ScrollViewConfig, ViewBuilder, mix_key};
use unbound_i18n::Locale;
use unbound_icons::FluentIcon;
use unbound_widgets::{
    BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant, FocusContract,
};

use crate::i18n::SurfaceStrings;

use super::event::{
    HISTORY_CLEAR_KEY, HISTORY_CLOSE_KEY, HISTORY_COLLAPSE_ALL_KEY, HISTORY_EXPAND_ALL_KEY,
    HISTORY_LOCATE_CURRENT_KEY, HISTORY_REDO_KEY, HISTORY_TOGGLE_MODE_KEY, HISTORY_UNDO_KEY,
    HistoryPanelActionDecoder,
};
use super::model::{HistoryBadgeTone, HistoryFlatRow, HistoryTreeSnapshot};
use super::state::{HistoryPanelMode, HistoryPanelViewState};

#[derive(Clone, Debug)]
struct DisabledAwareButton {
    inner: ButtonDesc,
    disabled: bool,
}

impl DisabledAwareButton {
    const fn new(inner: ButtonDesc, disabled: bool) -> Self {
        Self { inner, disabled }
    }
}

impl UiWidget for DisabledAwareButton {
    type State = <ButtonDesc as UiWidget>::State;

    const FOCUS_CONTRACT: FocusContract = ButtonDesc::FOCUS_CONTRACT;

    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }

    fn sync_state(&self, state: &mut Self::State) {
        self.inner.sync_state(state);
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.inner.intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        self.inner.reduce(state, rect, event, ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let effective = ControlState {
            disabled: control.disabled || self.disabled,
            ..control
        };
        self.inner
            .emit_laid_out(node, rect, effective, state, text_ctx)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct HistoryPanelViewConfig {
    pub locale: Locale,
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
    #[must_use]
    pub const fn new(locale: Locale) -> Self {
        Self {
            locale,
            max_visible_rows: None,
        }
    }

    #[must_use]
    pub const fn with_max_visible_rows(mut self, max_visible_rows: usize) -> Self {
        self.max_visible_rows = Some(max_visible_rows);
        self
    }
}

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

fn push_toolbar_btn(view: &mut ViewBuilder<'_>, key: u64, desc: ButtonDesc, disabled: bool) {
    if disabled {
        let _ = view.add(key, DisabledAwareButton::new(desc, true));
    } else {
        let _ = view.button(key, desc);
    }
}

struct ToolbarRenderCtx {
    has_groups: bool,
    can_undo: bool,
    can_redo: bool,
    is_empty: bool,
    has_active: bool,
    all_expanded: bool,
    all_collapsed: bool,
    mode: HistoryPanelMode,
}

fn render_toolbar(
    view: &mut ViewBuilder<'_>,
    key: u64,
    strings: &SurfaceStrings,
    ctx: &ToolbarRenderCtx,
) {
    view.row_start(mix_key(key, 0x10), 4.0, |row| {
        push_toolbar_btn(
            row,
            HISTORY_UNDO_KEY,
            ButtonDesc::icon_btn(strings.history_panel_action_undo)
                .with_shell_icon(FluentIcon::Undo)
                .with_variant(ButtonVariant::Subtle)
                .with_size(ButtonSize::Sm),
            !ctx.can_undo,
        );
        push_toolbar_btn(
            row,
            HISTORY_REDO_KEY,
            ButtonDesc::icon_btn(strings.history_panel_action_redo)
                .with_shell_icon(FluentIcon::Redo)
                .with_variant(ButtonVariant::Subtle)
                .with_size(ButtonSize::Sm),
            !ctx.can_redo,
        );
        if ctx.has_groups {
            push_toolbar_btn(
                row,
                HISTORY_EXPAND_ALL_KEY,
                ButtonDesc::icon_btn(strings.history_panel_action_expand_all)
                    .with_shell_icon(FluentIcon::ChevronDown)
                    .with_variant(ButtonVariant::Subtle)
                    .with_size(ButtonSize::Sm),
                ctx.all_expanded,
            );
            push_toolbar_btn(
                row,
                HISTORY_COLLAPSE_ALL_KEY,
                ButtonDesc::icon_btn(strings.history_panel_action_collapse_all)
                    .with_shell_icon(FluentIcon::ChevronRight)
                    .with_variant(ButtonVariant::Subtle)
                    .with_size(ButtonSize::Sm),
                ctx.all_collapsed,
            );
        }
        push_toolbar_btn(
            row,
            HISTORY_LOCATE_CURRENT_KEY,
            ButtonDesc::icon_btn(strings.history_panel_action_locate_current)
                .with_shell_icon(FluentIcon::History)
                .with_variant(ButtonVariant::Subtle)
                .with_size(ButtonSize::Sm),
            !ctx.has_active,
        );
        row.spacer(mix_key(key, 0x11));
        let mode_label = match ctx.mode {
            HistoryPanelMode::Embedded => strings.history_panel_action_switch_floating,
            HistoryPanelMode::Floating => strings.history_panel_action_switch_embedded,
        };
        push_toolbar_btn(
            row,
            HISTORY_TOGGLE_MODE_KEY,
            ButtonDesc::icon_btn(mode_label)
                .with_shell_icon(FluentIcon::Pin)
                .with_variant(ButtonVariant::Subtle)
                .with_size(ButtonSize::Sm),
            false,
        );
        push_toolbar_btn(
            row,
            HISTORY_CLEAR_KEY,
            ButtonDesc::icon_btn(strings.history_panel_action_clear)
                .with_shell_icon(FluentIcon::Delete)
                .with_variant(ButtonVariant::Subtle)
                .with_size(ButtonSize::Sm),
            ctx.is_empty,
        );
    });
}

#[must_use]
pub fn history_panel_floating_frame_desc(
    locale: Locale,
) -> unbound_widgets::FloatingPanelFrameDesc {
    let strings = SurfaceStrings::for_locale(locale);
    unbound_widgets::FloatingPanelFrameDesc::new(strings.history_panel_title)
        .with_badge(strings.history_panel_mode_floating)
        .with_close_label(strings.history_panel_action_close)
        .with_drag_handle_label(strings.history_panel_title)
}

fn render_floating_chrome_header(
    view: &mut ViewBuilder<'_>,
    key: u64,
    frame_desc: &unbound_widgets::FloatingPanelFrameDesc,
) {
    view.row_between(mix_key(key, 0x20), |row| {
        row.row_start_grow(mix_key(key, 0x21), 6.0, |left| {
            left.text_primary(mix_key(key, 0x22), frame_desc.title.as_str(), 13.0, 600);
            if let Some(badge) = frame_desc.badge.as_deref() {
                left.badge(
                    mix_key(key, 0x23),
                    BadgeDesc::tag(badge).variant(BadgeVariant::Neutral),
                );
            }
        });
        row.button(
            HISTORY_CLOSE_KEY,
            ButtonDesc::icon_btn(frame_desc.close_label.as_str())
                .with_shell_icon(FluentIcon::Close)
                .with_variant(ButtonVariant::Subtle)
                .with_size(ButtonSize::Sm),
        );
    });
}

fn render_history_row(
    view: &mut ViewBuilder<'_>,
    base_key: u64,
    item: &HistoryFlatRow,
    strings: &SurfaceStrings,
    is_selected: bool,
) {
    let row_key = mix_key(
        base_key,
        super::event::history_node_id_payload(&item.node_id) as u64,
    );
    let indent_px = (item.depth as f32) * 16.0;
    let wrapper_desc = RawNodeDesc::container().padding(Edges::ltrb(indent_px, 0.0, 0.0, 0.0));
    let _ = view.container(row_key, wrapper_desc, |indent| {
        indent.row_start(mix_key(row_key, 0x09), 4.0, |row| {
            if item.is_group {
                let (toggle_icon, toggle_label) = if item.is_expanded {
                    (
                        FluentIcon::ChevronDown,
                        strings.history_panel_action_collapse_group,
                    )
                } else {
                    (
                        FluentIcon::ChevronRight,
                        strings.history_panel_action_expand_group,
                    )
                };
                row.button(
                    HistoryPanelActionDecoder::toggle_group_node_key(&item.node_id),
                    ButtonDesc::icon_btn(toggle_label)
                        .with_shell_icon(toggle_icon)
                        .with_variant(ButtonVariant::Subtle)
                        .with_size(ButtonSize::Sm),
                );
            }

            let mut btn = ButtonDesc::list_item(&item.label, item.is_active || is_selected)
                .with_size(ButtonSize::Sm);
            if item.is_branch {
                btn = btn.with_shell_icon(FluentIcon::GitBranch);
            }
            row.button(
                HistoryPanelActionDecoder::jump_to_node_key(&item.node_id),
                btn,
            );

            if let Some(detail) = &item.detail {
                if !detail.trim().is_empty() {
                    row.text_muted(mix_key(row_key, 0x04), detail.as_str(), 11.0);
                }
            }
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
                    BadgeDesc::tag(strings.history_panel_badge_branch)
                        .variant(BadgeVariant::Warning),
                );
            }
        });
    });
}

fn render_virtual_spacer(view: &mut ViewBuilder<'_>, key: u64, height_px: f32) {
    if height_px > 0.0 && height_px.is_finite() {
        let mut desc = RawNodeDesc::container();
        desc.height = Dim::px(height_px);
        desc.flex_shrink = 0.0;
        let _ = view.container(key, desc, |_| {});
    }
}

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

pub fn render_history_panel_view(
    view: &mut ViewBuilder<'_>,
    key: u64,
    config: &HistoryPanelViewConfig,
    snapshot: &HistoryTreeSnapshot,
    view_state: &HistoryPanelViewState,
) {
    let strings = SurfaceStrings::for_locale(config.locale);
    let all_rows = snapshot.flatten_visible(&view_state.expanded_ids);
    let rows = view_state.filter_rows(all_rows);
    let (has_groups, all_expanded, all_collapsed) =
        snapshot.group_expansion_summary(&view_state.expanded_ids);
    let has_filter = !view_state.search_query.trim().is_empty();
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
                let frame_desc = history_panel_floating_frame_desc(config.locale);
                render_floating_chrome_header(col, key, &frame_desc);
            }
            render_toolbar(
                col,
                key,
                &strings,
                &ToolbarRenderCtx {
                    has_groups,
                    can_undo: snapshot.can_undo(),
                    can_redo: snapshot.can_redo(),
                    is_empty: snapshot.is_empty(),
                    has_active: snapshot.active_id.is_some(),
                    all_expanded,
                    all_collapsed,
                    mode: view_state.mode,
                },
            );

            let scroll_key = mix_key(key, 0x30);
            let scroll_config =
                ScrollViewConfig::vertical().persistence(view_state.scroll_persistence().clone());

            let _ = col.scroll_view(scroll_key, scroll_config, |scroll| {
                if visible_rows.is_empty()
                    && window.top_spacer_px == 0.0
                    && window.bottom_spacer_px == 0.0
                {
                    let empty_text = if !snapshot.is_empty() && has_filter {
                        strings.history_panel_no_match
                    } else {
                        strings.history_panel_empty
                    };
                    let _ = scroll.text_muted(mix_key(key, 0x40), empty_text, 12.0);
                    return;
                }
                render_virtual_spacer(scroll, mix_key(key, 0x48), window.top_spacer_px);
                for item in visible_rows {
                    let is_selected = view_state
                        .selected_node_id
                        .as_ref()
                        .is_some_and(|id| id == &item.node_id);
                    render_history_row(scroll, mix_key(key, 0x50), item, &strings, is_selected);
                }
                render_virtual_spacer(scroll, mix_key(key, 0x49), window.bottom_spacer_px);
            });
        });
    });
}
