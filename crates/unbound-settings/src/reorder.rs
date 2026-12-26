use std::collections::BTreeMap;
use unbound_app::{
    AppContext, AppKey, Modifiers, UiStateScope, WidgetStateStore, const_fnv1a_hash,
};
use unbound_input::commands::builtin_commands;
use unbound_math::{Rect, Vec2};
use unbound_widgets::reorder::{
    DragFinish, DragPhase, DragUpdate, DropPlacement, LinearDropPosition, LinearOrderOverlay,
    PersistedReorderLayout, REORDER_AUTO_SCROLL_EDGE_DP, ReorderAutoScrollConfig, ReorderAxis,
    ReorderDragSession, ReorderDropTarget, ReorderLayoutOverlay, ReorderMenuAction,
    ReorderMenuLabels, ReorderMenuTargetKind, ReorderMoveDirection, SETTINGS_MAX_USER_GROUP_DEPTH,
    SanitizeConfig, UserGroupKind, build_reorder_context_menu, compute_drop_placement_in_rect,
    compute_edge_auto_scroll_delta, is_user_group_id, is_user_separator_id,
};

use unbound_widgets::scroll::ScrollState;
use unbound_widgets::text_input::TextEditState;
use unbound_widgets::{
    ContextClose, ContextMenuState, MenuDesc, MenuItem, MenuItemId, PersistKey, WidgetIcon,
};

use super::event::{SettingsEvent, SettingsViewState};
use super::module::{SettingsModuleId, SettingsRegistry, SidebarEntry, SidebarProjection};
use super::view::{
    SettingsKeyOutcome, SettingsViewConfig, encode_action_key, settings_mirror_rule_expander_key,
    settings_mirror_rule_expander_key_for_id,
};

pub const SETTINGS_SIDEBAR_LAYOUT_PERSIST_KEY: &str = "settings/sidebar/layout";

pub const SETTINGS_SIDEBAR_FOOTER_LAYOUT_PERSIST_KEY: &str = "settings/sidebar/footer_layout";

pub const SETTINGS_SIDEBAR_REORDER_WIDGET_KEY: u64 =
    const_fnv1a_hash("unbound_settings.sidebar.reorder_main", 0, 0);

pub const SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY: u64 =
    const_fnv1a_hash("unbound_settings.sidebar.reorder_footer", 0, 0);

pub const SETTINGS_SIDEBAR_CONTEXT_MENU_KEY: u64 =
    const_fnv1a_hash("unbound_settings.sidebar.context_menu", 0, 0);

pub const SETTINGS_SIDEBAR_RENAME_INPUT_KEY: u64 =
    const_fnv1a_hash("unbound_settings.sidebar.rename_input", 0, 0);

pub const SETTINGS_SIDEBAR_MAIN_LIST_KEY: u64 =
    const_fnv1a_hash("unbound_settings.sidebar.main_list", 0, 0);

#[must_use]
pub fn settings_sidebar_group_key(group_id: &str) -> u64 {
    let h = fnv1a_bytes(group_id.as_bytes());
    const_fnv1a_hash("unbound_settings.sidebar.group", (h >> 32) as u32, h as u32)
}

#[must_use]
pub fn settings_sidebar_user_sep_key(sep_id: &str) -> u64 {
    let h = fnv1a_bytes(sep_id.as_bytes());
    const_fnv1a_hash(
        "unbound_settings.sidebar.user_sep",
        (h >> 32) as u32,
        h as u32,
    )
}

const fn fnv1a_bytes(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
        i += 1;
    }
    hash
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SidebarContextTarget {
    Item { module_id: String, in_group: bool },
    UserGroup { group_id: String },
    UserSeparator { sep_id: String },
    EmptyArea,
}

impl SidebarContextTarget {
    #[must_use]
    pub const fn menu_target_kind(&self) -> ReorderMenuTargetKind {
        match self {
            Self::Item { in_group, .. } => ReorderMenuTargetKind::Item {
                in_group: *in_group,
            },
            Self::UserGroup { .. } => ReorderMenuTargetKind::UserGroup,
            Self::UserSeparator { .. } => ReorderMenuTargetKind::UserSeparator,
            Self::EmptyArea => ReorderMenuTargetKind::EmptyArea,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarGroupRenameState {
    pub group_id: String,
    pub original_title: String,
    pub draft_title: String,
    pub is_new_group: bool,
    pub needs_focus_and_select_all: bool,
}

#[derive(Clone, Debug)]
pub struct SettingsSidebarReorderState {
    pub main_drag: ReorderDragSession,
    pub footer_drag: ReorderDragSession,
    pub context_menu: ContextMenuState,
    pub context_target: Option<SidebarContextTarget>,
    pub context_actions: Vec<ReorderMenuAction>,
    pub renaming_group: Option<SidebarGroupRenameState>,
    pub mirror_drag: ReorderDragSession,
    pub mirror_drop_index: Option<usize>,
    pub mirror_drop_after: bool,
    pub cached_main_overlay: Option<ReorderLayoutOverlay>,
    pub cached_footer_overlay: Option<LinearOrderOverlay>,
    pub last_item_rects: BTreeMap<u64, Rect>,
}

impl PartialEq for SettingsSidebarReorderState {
    fn eq(&self, other: &Self) -> bool {
        self.main_drag == other.main_drag
            && self.footer_drag == other.footer_drag
            && self.context_menu.is_open() == other.context_menu.is_open()
            && self.context_target == other.context_target
            && self.context_actions == other.context_actions
            && self.renaming_group == other.renaming_group
            && self.mirror_drag == other.mirror_drag
            && self.mirror_drop_index == other.mirror_drop_index
            && self.mirror_drop_after == other.mirror_drop_after
            && self.cached_main_overlay == other.cached_main_overlay
            && self.cached_footer_overlay == other.cached_footer_overlay
            && self.last_item_rects == other.last_item_rects
    }
}

impl Default for SettingsSidebarReorderState {
    fn default() -> Self {
        Self {
            main_drag: ReorderDragSession::new(ReorderAxis::Vertical),
            footer_drag: ReorderDragSession::new(ReorderAxis::Vertical),
            context_menu: ContextMenuState::new(),
            context_target: None,
            context_actions: Vec::new(),
            renaming_group: None,
            mirror_drag: ReorderDragSession::new(ReorderAxis::Vertical),
            mirror_drop_index: None,
            mirror_drop_after: false,
            cached_main_overlay: None,
            cached_footer_overlay: None,
            last_item_rects: BTreeMap::new(),
        }
    }
}

impl SettingsSidebarReorderState {
    #[must_use]
    pub const fn is_any_dragging(&self) -> bool {
        self.main_drag.is_dragging()
            || self.footer_drag.is_dragging()
            || self.mirror_drag.is_dragging()
    }

    #[must_use]
    pub const fn is_any_drag_active(&self) -> bool {
        !matches!(self.main_drag.phase(), DragPhase::Idle)
            || !matches!(self.footer_drag.phase(), DragPhase::Idle)
            || !matches!(self.mirror_drag.phase(), DragPhase::Idle)
    }

    pub fn close_context_menu(&mut self) {
        self.context_menu.close(ContextClose::Escape);
        self.context_target = None;
        self.context_actions.clear();
    }
}

#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "keep public SidebarReorderOutcome::Event payload unboxed for API compatibility"
)]
pub enum SidebarReorderOutcome {
    Ignored,
    Consumed {
        focus_node: Option<u64>,
    },
    Event {
        event: SettingsEvent,
        focus_node: Option<u64>,
    },
}

#[must_use]
pub fn parse_reorder_command(command_id: &str) -> Option<ReorderMoveDirection> {
    match command_id {
        builtin_commands::REORDER_MOVE_UP => Some(ReorderMoveDirection::Up),
        builtin_commands::REORDER_MOVE_DOWN => Some(ReorderMoveDirection::Down),
        builtin_commands::REORDER_MOVE_TOP => Some(ReorderMoveDirection::Top),
        builtin_commands::REORDER_MOVE_BOTTOM => Some(ReorderMoveDirection::Bottom),
        _ => None,
    }
}

#[must_use]
pub fn settings_sidebar_sanitize_config(config: &SettingsViewConfig<'_>) -> SanitizeConfig {
    let strings = config.resolved_strings();
    SanitizeConfig::settings_sidebar()
        .with_fallback_group_title(strings.sidebar_reorder_default_group_title)
}

#[must_use]
pub fn resolve_sidebar_overlays(
    store: &WidgetStateStore,
    config: &SettingsViewConfig<'_>,
) -> (Option<ReorderLayoutOverlay>, Option<LinearOrderOverlay>) {
    if !config.allow_sidebar_reorder {
        return (None, None);
    }
    let main_scope = config.resolved_sidebar_reorder_scope();
    let footer_scope = config.resolved_sidebar_footer_reorder_scope();
    let main = store
        .reorder_layouts()
        .resolve(SETTINGS_SIDEBAR_REORDER_WIDGET_KEY, &main_scope)
        .and_then(|layout| match layout {
            PersistedReorderLayout::Hierarchical(overlay) => Some(overlay.clone()),
            PersistedReorderLayout::Linear(_) => None,
        });
    let footer = store
        .reorder_layouts()
        .resolve(SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY, &footer_scope)
        .and_then(|layout| match layout {
            PersistedReorderLayout::Linear(overlay) => Some(overlay.clone()),
            PersistedReorderLayout::Hierarchical(_) => None,
        });
    (main, footer)
}

#[must_use]
pub fn project_settings_sidebar_for_store(
    store: &WidgetStateStore,
    registry: &SettingsRegistry,
    config: &SettingsViewConfig<'_>,
) -> SidebarProjection {
    let (main_overlay, footer_overlay) = resolve_sidebar_overlays(store, config);
    let strings = config.resolved_strings();
    registry.project_sidebar_with_overlay(
        config.locale,
        main_overlay.as_ref(),
        footer_overlay.as_ref(),
        strings.sidebar_reorder_default_group_title,
    )
}

pub struct SettingsSidebarReorderOps;

impl SettingsSidebarReorderOps {
    pub fn sync_cached_overlays(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        config: &SettingsViewConfig<'_>,
    ) {
        let (main, footer) = resolve_sidebar_overlays(&ctx.state_store(), config);
        view_state.sidebar_reorder.cached_main_overlay = main;
        view_state.sidebar_reorder.cached_footer_overlay = footer;
    }

    #[must_use]
    pub fn load_or_default_main_overlay(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> ReorderLayoutOverlay {
        let scope = config.resolved_sidebar_reorder_scope();
        let committed = ctx
            .state_store()
            .reorder_layouts()
            .get(SETTINGS_SIDEBAR_REORDER_WIDGET_KEY, &scope)
            .cloned();
        match committed {
            Some(PersistedReorderLayout::Hierarchical(overlay)) => {
                let sanitize_cfg = settings_sidebar_sanitize_config(config);
                let source_items: Vec<_> = registry
                    .default_sidebar_overlay()
                    .nodes
                    .into_iter()
                    .filter_map(|n| match n {
                        unbound_widgets::reorder::ReorderNode::ItemRef(id) => {
                            Some(unbound_widgets::reorder::SourceItem::new(id))
                        }
                        _ => None,
                    })
                    .collect();
                unbound_widgets::reorder::reconcile_hierarchical(
                    &source_items,
                    &overlay,
                    &sanitize_cfg,
                )
                .export_overlay
            }
            _ => registry.default_sidebar_overlay(),
        }
    }

    #[must_use]
    pub fn load_or_default_footer_overlay(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> LinearOrderOverlay {
        let scope = config.resolved_sidebar_footer_reorder_scope();
        let committed = ctx
            .state_store()
            .reorder_layouts()
            .get(SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY, &scope)
            .cloned();
        match committed {
            Some(PersistedReorderLayout::Linear(overlay)) => {
                let source_ids: Vec<String> = registry
                    .default_footer_overlay()
                    .nodes
                    .into_iter()
                    .map(|n| n.id().to_owned())
                    .collect();
                unbound_widgets::reorder::reconcile_linear(&source_ids, &overlay, 0).export_overlay
            }
            _ => registry.default_footer_overlay(),
        }
    }

    pub fn commit_main_overlay(
        ctx: &AppContext,
        config: &SettingsViewConfig<'_>,
        overlay: ReorderLayoutOverlay,
    ) -> bool {
        if !config.allow_sidebar_reorder {
            return false;
        }
        let scope = config.resolved_sidebar_reorder_scope();
        let sanitize_cfg = settings_sidebar_sanitize_config(config);
        ctx.state_store_mut().reorder_layouts_mut().set_with_config(
            SETTINGS_SIDEBAR_REORDER_WIDGET_KEY,
            &scope,
            PersistedReorderLayout::Hierarchical(overlay),
            &sanitize_cfg,
        )
    }

    pub fn commit_footer_overlay(
        ctx: &AppContext,
        config: &SettingsViewConfig<'_>,
        overlay: LinearOrderOverlay,
    ) -> bool {
        if !config.allow_sidebar_reorder {
            return false;
        }
        let scope = config.resolved_sidebar_footer_reorder_scope();
        let sanitize_cfg = settings_sidebar_sanitize_config(config);
        ctx.state_store_mut().reorder_layouts_mut().set_with_config(
            SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY,
            &scope,
            PersistedReorderLayout::Linear(overlay),
            &sanitize_cfg,
        )
    }

    pub fn insert_separator_adjacent(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        target_id: &str,
        after: bool,
    ) -> Option<String> {
        if !config.allow_sidebar_reorder {
            return None;
        }
        let mut overlay = Self::load_or_default_main_overlay(ctx, registry, config);
        let sep_id = overlay.insert_separator_adjacent(target_id, after)?;
        Self::commit_main_overlay(ctx, config, overlay);
        Some(sep_id)
    }

    pub fn add_separator(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> Option<String> {
        if !config.allow_sidebar_reorder {
            return None;
        }
        let mut overlay = Self::load_or_default_main_overlay(ctx, registry, config);
        let sep_id = overlay.append_separator();
        Self::commit_main_overlay(ctx, config, overlay);
        Some(sep_id)
    }

    pub fn delete_separator(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        sep_id: &str,
    ) -> bool {
        if !config.allow_sidebar_reorder {
            return false;
        }
        let mut overlay = Self::load_or_default_main_overlay(ctx, registry, config);
        if !overlay.remove_user_separator(sep_id) {
            return false;
        }
        Self::commit_main_overlay(ctx, config, overlay);
        true
    }

    pub fn create_group(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        initial_item_id: Option<&str>,
        title: Option<&str>,
    ) -> Option<String> {
        if !config.allow_sidebar_reorder {
            return None;
        }
        if let Some(item_id) = initial_item_id
            && is_footer_module_id(registry, item_id)
        {
            return None;
        }
        let strings = config.resolved_strings();
        let fallback = strings.sidebar_reorder_default_group_title;
        let requested_title = title.unwrap_or(fallback);
        let mut overlay = Self::load_or_default_main_overlay(ctx, registry, config);
        let group_id = overlay.create_group(
            requested_title,
            fallback,
            UserGroupKind::Collapsible,
            initial_item_id,
            SETTINGS_MAX_USER_GROUP_DEPTH,
        )?;
        Self::commit_main_overlay(ctx, config, overlay);
        Some(group_id)
    }

    pub fn rename_group(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        group_id: &str,
        new_title: &str,
    ) -> bool {
        if !config.allow_sidebar_reorder {
            return false;
        }
        let fallback = config
            .resolved_strings()
            .sidebar_reorder_default_group_title;
        let mut overlay = Self::load_or_default_main_overlay(ctx, registry, config);
        if !overlay.rename_group(group_id, new_title, fallback) {
            return false;
        }
        Self::commit_main_overlay(ctx, config, overlay);
        true
    }

    pub fn toggle_group_collapsed(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        group_id: &str,
    ) -> Option<bool> {
        if !config.allow_sidebar_reorder {
            return None;
        }
        let mut overlay = Self::load_or_default_main_overlay(ctx, registry, config);
        let collapsed = overlay.toggle_group_collapsed(group_id)?;
        Self::commit_main_overlay(ctx, config, overlay);
        Some(collapsed)
    }

    pub fn ungroup(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        group_id: &str,
    ) -> bool {
        if !config.allow_sidebar_reorder {
            return false;
        }
        let mut overlay = Self::load_or_default_main_overlay(ctx, registry, config);
        if !overlay.ungroup(group_id) {
            return false;
        }
        Self::commit_main_overlay(ctx, config, overlay);
        true
    }

    pub fn move_item_out_of_group(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        item_id: &str,
    ) -> bool {
        if !config.allow_sidebar_reorder {
            return false;
        }
        let mut overlay = Self::load_or_default_main_overlay(ctx, registry, config);
        if !overlay.move_item_out_of_group(item_id) {
            return false;
        }
        Self::commit_main_overlay(ctx, config, overlay);
        true
    }

    pub fn move_main_node(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        source_id: &str,
        target: &ReorderDropTarget,
    ) -> bool {
        if !config.allow_sidebar_reorder {
            return false;
        }
        if is_footer_module_id(registry, source_id)
            || is_footer_module_id(registry, &target.target_id)
        {
            return false;
        }
        let mut overlay = Self::load_or_default_main_overlay(ctx, registry, config);
        if !overlay.move_node(source_id, target, SETTINGS_MAX_USER_GROUP_DEPTH) {
            return false;
        }
        Self::commit_main_overlay(ctx, config, overlay);
        true
    }

    pub fn move_footer_item(
        ctx: &AppContext,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        source_id: &str,
        target_id: &str,
        position: LinearDropPosition,
    ) -> bool {
        if !config.allow_sidebar_reorder {
            return false;
        }
        if !is_footer_module_id(registry, source_id) || !is_footer_module_id(registry, target_id) {
            return false;
        }
        let mut overlay = Self::load_or_default_footer_overlay(ctx, registry, config);
        if !overlay.move_node(source_id, target_id, position) {
            return false;
        }
        Self::commit_footer_overlay(ctx, config, overlay);
        true
    }

    pub fn reset_to_default(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        config: &SettingsViewConfig<'_>,
    ) -> bool {
        view_state.sidebar_reorder.main_drag.cancel();
        view_state.sidebar_reorder.footer_drag.cancel();
        view_state.sidebar_reorder.renaming_group = None;
        view_state.sidebar_reorder.close_context_menu();

        let main_scope = config.resolved_sidebar_reorder_scope();
        let footer_scope = config.resolved_sidebar_footer_reorder_scope();
        let mut store = ctx.state_store_mut();
        let removed_main = store
            .reorder_layouts_mut()
            .remove(SETTINGS_SIDEBAR_REORDER_WIDGET_KEY, &main_scope);
        let removed_footer = store
            .reorder_layouts_mut()
            .remove(SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY, &footer_scope);
        removed_main || removed_footer
    }

    pub fn begin_inline_rename(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        group_id: impl Into<String>,
        current_title: impl Into<String>,
        is_new_group: bool,
    ) {
        let group_id = group_id.into();
        let current_title = current_title.into();
        {
            let mut store = ctx.state_store_mut();
            let input_state = store.entry::<TextEditState>(SETTINGS_SIDEBAR_RENAME_INPUT_KEY);
            input_state.set_text(current_title.clone());
            input_state.select_all();
        }
        view_state.sidebar_reorder.renaming_group = Some(SidebarGroupRenameState {
            group_id,
            original_title: current_title.clone(),
            draft_title: current_title,
            is_new_group,
            needs_focus_and_select_all: true,
        });
    }

    pub fn commit_inline_rename(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> bool {
        let Some(mut rename) = view_state.sidebar_reorder.renaming_group.take() else {
            return false;
        };
        if let Some(live_text) = ctx.text_input_value(SETTINGS_SIDEBAR_RENAME_INPUT_KEY) {
            rename.draft_title = live_text;
        }
        Self::rename_group(ctx, registry, config, &rename.group_id, &rename.draft_title)
    }

    pub fn cancel_inline_rename(view_state: &mut SettingsViewState) -> bool {
        view_state.sidebar_reorder.renaming_group.take().is_some()
    }

    pub fn sync_inline_rename(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> bool {
        let Some(rename) = view_state.sidebar_reorder.renaming_group.as_mut() else {
            return false;
        };
        if let Some(live_text) = ctx.text_input_value(SETTINGS_SIDEBAR_RENAME_INPUT_KEY) {
            rename.draft_title = live_text;
        }
        if rename.needs_focus_and_select_all {
            if ctx.focused_raw() == Some(SETTINGS_SIDEBAR_RENAME_INPUT_KEY) {
                rename.needs_focus_and_select_all = false;
            }
            return false;
        }
        if ctx.focused_raw() != Some(SETTINGS_SIDEBAR_RENAME_INPUT_KEY) {
            return Self::commit_inline_rename(ctx, view_state, registry, config);
        }
        false
    }

    pub fn open_context_menu(
        view_state: &mut SettingsViewState,
        target: SidebarContextTarget,
        anchor: Vec2,
        target_node_key: Option<u64>,
        config: &SettingsViewConfig<'_>,
    ) -> bool {
        if !config.allow_sidebar_reorder {
            return false;
        }
        let labels = config.resolved_strings().reorder_menu_labels();
        let allow_groups = !matches!(target, SidebarContextTarget::Item { in_group: true, .. });
        let entries = build_reorder_context_menu(target.menu_target_kind(), allow_groups, &labels);
        crate::event::dismiss_recent_accent_context_menu(view_state);
        view_state.sidebar_reorder.context_actions = entries.iter().map(|e| e.action).collect();
        view_state.sidebar_reorder.context_target = Some(target);
        view_state
            .sidebar_reorder
            .context_menu
            .open_at(anchor, target_node_key.unwrap_or(0), None);
        true
    }

    #[must_use]
    pub fn build_context_menu_desc(
        view_state: &SettingsViewState,
        config: &SettingsViewConfig<'_>,
    ) -> Option<MenuDesc> {
        let target = view_state.sidebar_reorder.context_target.as_ref()?;
        let labels: ReorderMenuLabels = config.resolved_strings().reorder_menu_labels();
        let allow_groups = !matches!(target, SidebarContextTarget::Item { in_group: true, .. });
        let entries = build_reorder_context_menu(target.menu_target_kind(), allow_groups, &labels);
        let items: Vec<MenuItem> = entries
            .into_iter()
            .enumerate()
            .map(|(idx, entry)| {
                MenuItem::action(entry.label)
                    .with_id(MenuItemId::new(format!("settings_reorder_{idx}")))
                    .with_icon(WidgetIcon::from(entry.icon))
            })
            .collect();
        Some(MenuDesc::context_menu(Rect::ZERO, items))
    }

    pub fn apply_context_menu_action(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        action: ReorderMenuAction,
    ) -> SidebarReorderOutcome {
        let target = view_state.sidebar_reorder.context_target.clone();
        view_state.sidebar_reorder.close_context_menu();
        let Some(target) = target else {
            return SidebarReorderOutcome::Ignored;
        };

        let strings = config.resolved_strings();
        let default_title = strings.sidebar_reorder_default_group_title;

        match action {
            ReorderMenuAction::InsertSeparatorAbove => {
                let target_id = match target {
                    SidebarContextTarget::Item { module_id, .. } => module_id,
                    SidebarContextTarget::UserGroup { group_id } => group_id,
                    SidebarContextTarget::UserSeparator { sep_id } => sep_id,
                    SidebarContextTarget::EmptyArea => return SidebarReorderOutcome::Ignored,
                };
                if Self::insert_separator_adjacent(ctx, registry, config, &target_id, false)
                    .is_some()
                {
                    SidebarReorderOutcome::Consumed { focus_node: None }
                } else {
                    SidebarReorderOutcome::Ignored
                }
            }
            ReorderMenuAction::InsertSeparatorBelow => {
                let target_id = match target {
                    SidebarContextTarget::Item { module_id, .. } => module_id,
                    SidebarContextTarget::UserGroup { group_id } => group_id,
                    SidebarContextTarget::UserSeparator { sep_id } => sep_id,
                    SidebarContextTarget::EmptyArea => return SidebarReorderOutcome::Ignored,
                };
                if Self::insert_separator_adjacent(ctx, registry, config, &target_id, true)
                    .is_some()
                {
                    SidebarReorderOutcome::Consumed { focus_node: None }
                } else {
                    SidebarReorderOutcome::Ignored
                }
            }
            ReorderMenuAction::MoveIntoNewGroup => {
                let SidebarContextTarget::Item { module_id, .. } = target else {
                    return SidebarReorderOutcome::Ignored;
                };
                if let Some(group_id) =
                    Self::create_group(ctx, registry, config, Some(&module_id), Some(default_title))
                {
                    Self::begin_inline_rename(ctx, view_state, group_id, default_title, true);
                    SidebarReorderOutcome::Consumed {
                        focus_node: Some(SETTINGS_SIDEBAR_RENAME_INPUT_KEY),
                    }
                } else {
                    SidebarReorderOutcome::Ignored
                }
            }
            ReorderMenuAction::RemoveFromGroup => {
                let SidebarContextTarget::Item { module_id, .. } = target else {
                    return SidebarReorderOutcome::Ignored;
                };
                if Self::move_item_out_of_group(ctx, registry, config, &module_id) {
                    SidebarReorderOutcome::Consumed { focus_node: None }
                } else {
                    SidebarReorderOutcome::Ignored
                }
            }
            ReorderMenuAction::NewGroup => {
                if let Some(group_id) =
                    Self::create_group(ctx, registry, config, None, Some(default_title))
                {
                    Self::begin_inline_rename(ctx, view_state, group_id, default_title, true);
                    SidebarReorderOutcome::Consumed {
                        focus_node: Some(SETTINGS_SIDEBAR_RENAME_INPUT_KEY),
                    }
                } else {
                    SidebarReorderOutcome::Ignored
                }
            }
            ReorderMenuAction::AddSeparator => {
                if Self::add_separator(ctx, registry, config).is_some() {
                    SidebarReorderOutcome::Consumed { focus_node: None }
                } else {
                    SidebarReorderOutcome::Ignored
                }
            }
            ReorderMenuAction::RenameGroup => {
                let SidebarContextTarget::UserGroup { group_id } = target else {
                    return SidebarReorderOutcome::Ignored;
                };
                let overlay = Self::load_or_default_main_overlay(ctx, registry, config);
                let current_title = find_group_title(&overlay, &group_id)
                    .unwrap_or(default_title)
                    .to_owned();
                Self::begin_inline_rename(ctx, view_state, group_id, current_title, false);
                SidebarReorderOutcome::Consumed {
                    focus_node: Some(SETTINGS_SIDEBAR_RENAME_INPUT_KEY),
                }
            }
            ReorderMenuAction::Ungroup => {
                let SidebarContextTarget::UserGroup { group_id } = target else {
                    return SidebarReorderOutcome::Ignored;
                };
                if Self::ungroup(ctx, registry, config, &group_id) {
                    SidebarReorderOutcome::Consumed { focus_node: None }
                } else {
                    SidebarReorderOutcome::Ignored
                }
            }
            ReorderMenuAction::DeleteSeparator => {
                let SidebarContextTarget::UserSeparator { sep_id } = target else {
                    return SidebarReorderOutcome::Ignored;
                };
                if Self::delete_separator(ctx, registry, config, &sep_id) {
                    SidebarReorderOutcome::Consumed { focus_node: None }
                } else {
                    SidebarReorderOutcome::Ignored
                }
            }
            ReorderMenuAction::ResetToDefault => {
                let _ = Self::reset_to_default(ctx, view_state, config);
                SidebarReorderOutcome::Consumed { focus_node: None }
            }
        }
    }

    pub fn activate_context_menu_index(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        item_index: usize,
    ) -> SidebarReorderOutcome {
        let Some(&action) = view_state.sidebar_reorder.context_actions.get(item_index) else {
            return SidebarReorderOutcome::Ignored;
        };
        Self::apply_context_menu_action(ctx, view_state, registry, config, action)
    }

    pub fn cancel_active_drags(ctx: &AppContext, view_state: &mut SettingsViewState) -> bool {
        let mut canceled = false;
        if view_state.sidebar_reorder.main_drag.cancel() {
            let _ = ctx
                .state_store_mut()
                .reorder_layouts_mut()
                .cancel_preview(SETTINGS_SIDEBAR_REORDER_WIDGET_KEY);
            canceled = true;
        }
        if view_state.sidebar_reorder.footer_drag.cancel() {
            let _ = ctx
                .state_store_mut()
                .reorder_layouts_mut()
                .cancel_preview(SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY);
            canceled = true;
        }
        if view_state.sidebar_reorder.mirror_drag.cancel() {
            view_state.sidebar_reorder.mirror_drop_index = None;
            view_state.sidebar_reorder.mirror_drop_after = false;
            canceled = true;
        }
        canceled
    }

    pub fn handle_pointer_down(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        target_node: Option<u64>,
        pos: Vec2,
    ) -> SidebarReorderOutcome {
        let Some(node_key) = target_node else {
            return SidebarReorderOutcome::Ignored;
        };
        let now_ms = (ctx.time.max(0.0) * 1000.0).round() as u64;

        if config.allow_sidebar_reorder {
            let projection =
                project_settings_sidebar_for_store(&ctx.state_store(), registry, config);
            if let Some(footer_id) = find_footer_module_by_key(&projection, node_key) {
                view_state
                    .sidebar_reorder
                    .footer_drag
                    .begin_press_at(footer_id, pos, now_ms);
                return SidebarReorderOutcome::Consumed { focus_node: None };
            }
            if let Some(main_id) = find_main_node_id_by_key(&projection, node_key) {
                view_state
                    .sidebar_reorder
                    .main_drag
                    .begin_press_at(main_id, pos, now_ms);
                return SidebarReorderOutcome::Consumed { focus_node: None };
            }
        }

        if config.allow_mirror_rule_reorder
            && registry.module_contains_builtin(
                &view_state.active_module,
                super::module::BuiltinSettingsModule::Network,
            )
        {
            for (idx, rule) in view_state.network_draft.mirror_rules.iter().enumerate() {
                if node_key == settings_mirror_rule_expander_key_for_id(&rule.id)
                    || node_key == settings_mirror_rule_expander_key(idx)
                {
                    view_state.sidebar_reorder.mirror_drag.begin_press_at(
                        idx.to_string(),
                        pos,
                        now_ms,
                    );
                    view_state.sidebar_reorder.mirror_drop_index = None;
                    view_state.sidebar_reorder.mirror_drop_after = false;
                    return SidebarReorderOutcome::Consumed { focus_node: None };
                }
            }
        }

        SidebarReorderOutcome::Ignored
    }

    pub fn handle_pointer_move(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        pos: Vec2,
        dt_s: f32,
    ) -> SidebarReorderOutcome {
        let now_ms = (ctx.time.max(0.0) * 1000.0).round() as u64;
        if !matches!(
            view_state.sidebar_reorder.main_drag.phase(),
            DragPhase::Idle
        ) {
            let update = view_state
                .sidebar_reorder
                .main_drag
                .update_pointer_at(pos, now_ms);
            if matches!(update, DragUpdate::StartedDragging | DragUpdate::Dragging) {
                let source_id = view_state
                    .sidebar_reorder
                    .main_drag
                    .source_id()
                    .unwrap_or_default()
                    .to_owned();
                let dragging_group = is_user_group_id(&source_id);
                let projection =
                    project_settings_sidebar_for_store(&ctx.state_store(), registry, config);
                let drop_target = hit_test_sidebar_main_drop_target(
                    &view_state.sidebar_reorder.last_item_rects,
                    &projection,
                    &source_id,
                    dragging_group,
                    pos,
                );
                view_state
                    .sidebar_reorder
                    .main_drag
                    .set_drop_target(drop_target.clone());

                if let Some(target) = drop_target {
                    let mut preview_overlay =
                        Self::load_or_default_main_overlay(ctx, registry, config);
                    if preview_overlay.move_node(&source_id, &target, SETTINGS_MAX_USER_GROUP_DEPTH)
                    {
                        ctx.state_store_mut().reorder_layouts_mut().set_preview(
                            SETTINGS_SIDEBAR_REORDER_WIDGET_KEY,
                            PersistedReorderLayout::Hierarchical(preview_overlay),
                        );
                    }
                } else {
                    let _ = ctx
                        .state_store_mut()
                        .reorder_layouts_mut()
                        .cancel_preview(SETTINGS_SIDEBAR_REORDER_WIDGET_KEY);
                }

                let scroll_rect = view_state.nav_scroll.viewport;
                if !scroll_rect.is_empty() && dt_s.is_finite() && dt_s > 0.0 {
                    let auto_cfg = ReorderAutoScrollConfig::default();
                    let delta = compute_edge_auto_scroll_delta(
                        pos.y,
                        scroll_rect.origin.y,
                        scroll_rect.size.y,
                        dt_s,
                        auto_cfg,
                    );
                    if delta.abs() > f32::EPSILON && REORDER_AUTO_SCROLL_EDGE_DP > 0.0 {
                        let desc = view_state.nav_scroll.to_scroll_view_desc();
                        let mut store = ctx.state_store_mut();
                        let scroll_state = store.entry::<ScrollState>(view_state.nav_scroll.id);
                        let _ = scroll_state.scroll_by_immediate(&desc, Vec2::new(0.0, delta));
                    }
                }
            }
            return SidebarReorderOutcome::Consumed { focus_node: None };
        }

        if !matches!(
            view_state.sidebar_reorder.footer_drag.phase(),
            DragPhase::Idle
        ) {
            let update = view_state
                .sidebar_reorder
                .footer_drag
                .update_pointer_at(pos, now_ms);
            if matches!(update, DragUpdate::StartedDragging | DragUpdate::Dragging) {
                let source_id = view_state
                    .sidebar_reorder
                    .footer_drag
                    .source_id()
                    .unwrap_or_default()
                    .to_owned();
                let projection =
                    project_settings_sidebar_for_store(&ctx.state_store(), registry, config);
                let drop_target = hit_test_sidebar_footer_drop_target(
                    &view_state.sidebar_reorder.last_item_rects,
                    &projection,
                    &source_id,
                    pos,
                );
                view_state
                    .sidebar_reorder
                    .footer_drag
                    .set_drop_target(drop_target.clone());

                if let Some(target) = drop_target {
                    let linear_pos = match target.placement {
                        DropPlacement::Before | DropPlacement::IntoGroup => {
                            LinearDropPosition::Before
                        }
                        DropPlacement::After => LinearDropPosition::After,
                    };
                    let mut preview_overlay =
                        Self::load_or_default_footer_overlay(ctx, registry, config);
                    if preview_overlay.move_node(&source_id, &target.target_id, linear_pos) {
                        ctx.state_store_mut().reorder_layouts_mut().set_preview(
                            SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY,
                            PersistedReorderLayout::Linear(preview_overlay),
                        );
                    }
                } else {
                    let _ = ctx
                        .state_store_mut()
                        .reorder_layouts_mut()
                        .cancel_preview(SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY);
                }
            }
            return SidebarReorderOutcome::Consumed { focus_node: None };
        }

        if !matches!(
            view_state.sidebar_reorder.mirror_drag.phase(),
            DragPhase::Idle
        ) {
            let update = view_state
                .sidebar_reorder
                .mirror_drag
                .update_pointer_at(pos, now_ms);
            if matches!(update, DragUpdate::StartedDragging | DragUpdate::Dragging) {
                let source_idx = view_state
                    .sidebar_reorder
                    .mirror_drag
                    .source_id()
                    .and_then(|s| s.parse::<usize>().ok());
                let mut hit = None;
                for (idx, rule) in view_state.network_draft.mirror_rules.iter().enumerate() {
                    let key_id = settings_mirror_rule_expander_key_for_id(&rule.id);
                    let key_idx = settings_mirror_rule_expander_key(idx);
                    if let Some(rect) = view_state
                        .sidebar_reorder
                        .last_item_rects
                        .get(&key_id)
                        .or_else(|| view_state.sidebar_reorder.last_item_rects.get(&key_idx))
                        .copied()
                        && !rect.is_empty()
                        && pos.y >= rect.origin.y
                        && pos.y <= rect.origin.y + rect.size.y
                    {
                        let placement =
                            compute_drop_placement_in_rect(pos, rect, ReorderAxis::Vertical, false);
                        let after = matches!(placement, DropPlacement::After);
                        if source_idx != Some(idx) {
                            hit = Some((idx, after, placement));
                        }
                        break;
                    }
                }
                if let Some((idx, after, placement)) = hit {
                    view_state.sidebar_reorder.mirror_drop_index = Some(idx);
                    view_state.sidebar_reorder.mirror_drop_after = after;
                    view_state
                        .sidebar_reorder
                        .mirror_drag
                        .set_drop_target(Some(ReorderDropTarget::new(idx.to_string(), placement)));
                } else {
                    view_state.sidebar_reorder.mirror_drop_index = None;
                    view_state.sidebar_reorder.mirror_drop_after = false;
                    view_state.sidebar_reorder.mirror_drag.set_drop_target(None);
                }
            }
            return SidebarReorderOutcome::Consumed { focus_node: None };
        }

        SidebarReorderOutcome::Ignored
    }

    pub fn handle_pointer_up(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        _pos: Vec2,
    ) -> SidebarReorderOutcome {
        let now_ms = (ctx.time.max(0.0) * 1000.0).round() as u64;
        if !matches!(
            view_state.sidebar_reorder.main_drag.phase(),
            DragPhase::Idle
        ) {
            let finish = view_state
                .sidebar_reorder
                .main_drag
                .finish_pointer_up_at(now_ms);
            return match finish {
                DragFinish::None => SidebarReorderOutcome::Ignored,
                DragFinish::Click { item_id } => {
                    if is_user_group_id(&item_id) {
                        let _ = Self::toggle_group_collapsed(ctx, registry, config, &item_id);
                        return SidebarReorderOutcome::Consumed {
                            focus_node: Some(settings_sidebar_group_key(&item_id)),
                        };
                    }
                    if let Some(module) =
                        registry.modules().iter().find(|m| m.id.id_str() == item_id)
                    {
                        view_state.navigate_to(module.id.clone(), None);
                        view_state.highlighted_item_id = None;
                        return SidebarReorderOutcome::Event {
                            event: SettingsEvent::ModuleNavigated {
                                module_id: module.id.clone(),
                                subpage_id: None,
                            },
                            focus_node: None,
                        };
                    }
                    SidebarReorderOutcome::Consumed { focus_node: None }
                }
                DragFinish::Drop { source_id, target } => {
                    let sanitize_cfg = settings_sidebar_sanitize_config(config);
                    let scope = config.resolved_sidebar_reorder_scope();
                    let committed = if let Some(drop_target) = target {
                        let has_preview = ctx
                            .state_store()
                            .reorder_layouts()
                            .has_preview(SETTINGS_SIDEBAR_REORDER_WIDGET_KEY);
                        if has_preview {
                            ctx.state_store_mut()
                                .reorder_layouts_mut()
                                .commit_preview_with_config(
                                    SETTINGS_SIDEBAR_REORDER_WIDGET_KEY,
                                    &scope,
                                    &sanitize_cfg,
                                )
                        } else {
                            Self::move_main_node(ctx, registry, config, &source_id, &drop_target)
                        }
                    } else {
                        let _ = ctx
                            .state_store_mut()
                            .reorder_layouts_mut()
                            .cancel_preview(SETTINGS_SIDEBAR_REORDER_WIDGET_KEY);
                        false
                    };
                    let _ = committed;
                    SidebarReorderOutcome::Consumed { focus_node: None }
                }
            };
        }

        if !matches!(
            view_state.sidebar_reorder.footer_drag.phase(),
            DragPhase::Idle
        ) {
            let finish = view_state
                .sidebar_reorder
                .footer_drag
                .finish_pointer_up_at(now_ms);
            return match finish {
                DragFinish::None => SidebarReorderOutcome::Ignored,
                DragFinish::Click { item_id } => {
                    if let Some(module) =
                        registry.modules().iter().find(|m| m.id.id_str() == item_id)
                    {
                        view_state.navigate_to(module.id.clone(), None);
                        view_state.highlighted_item_id = None;
                        return SidebarReorderOutcome::Event {
                            event: SettingsEvent::ModuleNavigated {
                                module_id: module.id.clone(),
                                subpage_id: None,
                            },
                            focus_node: None,
                        };
                    }
                    SidebarReorderOutcome::Consumed { focus_node: None }
                }
                DragFinish::Drop { source_id, target } => {
                    let sanitize_cfg = settings_sidebar_sanitize_config(config);
                    let scope = config.resolved_sidebar_footer_reorder_scope();
                    if let Some(drop_target) = target {
                        let has_preview = ctx
                            .state_store()
                            .reorder_layouts()
                            .has_preview(SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY);
                        if has_preview {
                            let _ = ctx
                                .state_store_mut()
                                .reorder_layouts_mut()
                                .commit_preview_with_config(
                                    SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY,
                                    &scope,
                                    &sanitize_cfg,
                                );
                        } else {
                            let linear_pos = match drop_target.placement {
                                DropPlacement::Before | DropPlacement::IntoGroup => {
                                    LinearDropPosition::Before
                                }
                                DropPlacement::After => LinearDropPosition::After,
                            };
                            let _ = Self::move_footer_item(
                                ctx,
                                registry,
                                config,
                                &source_id,
                                &drop_target.target_id,
                                linear_pos,
                            );
                        }
                    } else {
                        let _ = ctx
                            .state_store_mut()
                            .reorder_layouts_mut()
                            .cancel_preview(SETTINGS_SIDEBAR_FOOTER_REORDER_WIDGET_KEY);
                    }
                    SidebarReorderOutcome::Consumed { focus_node: None }
                }
            };
        }

        if !matches!(
            view_state.sidebar_reorder.mirror_drag.phase(),
            DragPhase::Idle
        ) {
            let finish = view_state
                .sidebar_reorder
                .mirror_drag
                .finish_pointer_up_at(now_ms);
            let drop_after = view_state.sidebar_reorder.mirror_drop_after;
            view_state.sidebar_reorder.mirror_drop_index = None;
            view_state.sidebar_reorder.mirror_drop_after = false;

            return match finish {
                DragFinish::None => SidebarReorderOutcome::Ignored,
                DragFinish::Click { item_id } => {
                    if let Ok(idx) = item_id.parse::<usize>()
                        && let Some(rule) = view_state.network_draft.mirror_rules.get(idx)
                    {
                        let section_key = super::view::mirror_rule_section_key(&rule.id, idx);
                        view_state.toggle_section(section_key);
                        return SidebarReorderOutcome::Consumed {
                            focus_node: Some(settings_mirror_rule_expander_key(idx)),
                        };
                    }
                    SidebarReorderOutcome::Consumed { focus_node: None }
                }
                DragFinish::Drop { source_id, target } => {
                    let len = view_state.network_draft.mirror_rules.len();
                    let Some(from) = source_id.parse::<usize>().ok().filter(|&i| i < len) else {
                        return SidebarReorderOutcome::Consumed { focus_node: None };
                    };
                    let Some(drop_target) = target else {
                        return SidebarReorderOutcome::Consumed { focus_node: None };
                    };
                    let Some(target_idx) = drop_target
                        .target_id
                        .parse::<usize>()
                        .ok()
                        .filter(|&i| i < len)
                    else {
                        return SidebarReorderOutcome::Consumed { focus_node: None };
                    };
                    let to = compute_mirror_drop_index(from, target_idx, drop_after, len);
                    if to != from {
                        SidebarReorderOutcome::Event {
                            event: SettingsEvent::MirrorRuleReordered { from, to },
                            focus_node: Some(settings_mirror_rule_expander_key(to)),
                        }
                    } else {
                        SidebarReorderOutcome::Consumed { focus_node: None }
                    }
                }
            };
        }

        SidebarReorderOutcome::Ignored
    }

    pub fn handle_reorder_command(
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
        command_id: &str,
    ) -> SidebarReorderOutcome {
        let Some(direction) = parse_reorder_command(command_id) else {
            return SidebarReorderOutcome::Ignored;
        };
        let Some(focused) = ctx.focused_raw() else {
            return SidebarReorderOutcome::Ignored;
        };

        if config.allow_sidebar_reorder {
            let projection =
                project_settings_sidebar_for_store(&ctx.state_store(), registry, config);
            if let Some(footer_id) = find_footer_module_by_key(&projection, focused) {
                let mut overlay = Self::load_or_default_footer_overlay(ctx, registry, config);
                if overlay.reorder_step(&footer_id, direction) {
                    Self::commit_footer_overlay(ctx, config, overlay);
                }
                return SidebarReorderOutcome::Consumed {
                    focus_node: Some(focused),
                };
            }
            if let Some(main_id) = find_main_node_id_by_key(&projection, focused) {
                let mut overlay = Self::load_or_default_main_overlay(ctx, registry, config);
                if overlay.reorder_step(&main_id, direction) {
                    Self::commit_main_overlay(ctx, config, overlay);
                }
                return SidebarReorderOutcome::Consumed {
                    focus_node: Some(focused),
                };
            }
        }

        if config.allow_mirror_rule_reorder
            && registry.module_contains_builtin(
                &view_state.active_module,
                super::module::BuiltinSettingsModule::Network,
            )
        {
            let len = view_state.network_draft.mirror_rules.len();
            if len >= 2 {
                for (idx, rule) in view_state.network_draft.mirror_rules.iter().enumerate() {
                    let key_id = settings_mirror_rule_expander_key_for_id(&rule.id);
                    let matched_by_id = focused == key_id;
                    if matched_by_id || focused == settings_mirror_rule_expander_key(idx) {
                        let to = match direction {
                            ReorderMoveDirection::Up => idx.saturating_sub(1),
                            ReorderMoveDirection::Down => (idx + 1).min(len - 1),
                            ReorderMoveDirection::Top => 0,
                            ReorderMoveDirection::Bottom => len - 1,
                        };
                        if to != idx {
                            let focus_node = if matched_by_id {
                                key_id
                            } else {
                                settings_mirror_rule_expander_key(to)
                            };
                            return SidebarReorderOutcome::Event {
                                event: SettingsEvent::MirrorRuleReordered { from: idx, to },
                                focus_node: Some(focus_node),
                            };
                        }
                        return SidebarReorderOutcome::Consumed {
                            focus_node: Some(focused),
                        };
                    }
                }
            }
        }

        SidebarReorderOutcome::Ignored
    }

    pub fn handle_key_event(
        key: AppKey,
        modifiers: Modifiers,
        ctx: &AppContext,
        view_state: &mut SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> SettingsKeyOutcome {
        if key == AppKey::Escape && view_state.sidebar_reorder.is_any_drag_active() {
            let _ = Self::cancel_active_drags(ctx, view_state);
            return SettingsKeyOutcome::Consumed;
        }

        if view_state.sidebar_reorder.renaming_group.is_some()
            && !modifiers.ctrl
            && !modifiers.alt
            && !modifiers.meta
        {
            match key {
                AppKey::Enter => {
                    let _ = Self::commit_inline_rename(ctx, view_state, registry, config);
                    return SettingsKeyOutcome::Consumed;
                }
                AppKey::Escape => {
                    let _ = Self::cancel_inline_rename(view_state);
                    return SettingsKeyOutcome::Consumed;
                }
                _ => {}
            }
        }

        if key == AppKey::Escape && view_state.sidebar_reorder.context_menu.is_open() {
            view_state.sidebar_reorder.close_context_menu();
            return SettingsKeyOutcome::Consumed;
        }

        SettingsKeyOutcome::Ignored
    }

    #[must_use]
    pub fn is_reorderable_item_focused(
        ctx: &AppContext,
        view_state: &SettingsViewState,
        registry: &SettingsRegistry,
        config: &SettingsViewConfig<'_>,
    ) -> bool {
        let Some(focused) = ctx.focused_raw() else {
            return false;
        };
        if config.allow_sidebar_reorder {
            let projection =
                project_settings_sidebar_for_store(&ctx.state_store(), registry, config);
            if find_footer_module_by_key(&projection, focused).is_some()
                || find_main_node_id_by_key(&projection, focused).is_some()
            {
                return true;
            }
        }
        if config.allow_mirror_rule_reorder
            && registry.module_contains_builtin(
                &view_state.active_module,
                super::module::BuiltinSettingsModule::Network,
            )
        {
            for (idx, rule) in view_state.network_draft.mirror_rules.iter().enumerate() {
                if focused == settings_mirror_rule_expander_key_for_id(&rule.id)
                    || focused == settings_mirror_rule_expander_key(idx)
                {
                    return true;
                }
            }
        }
        false
    }
}

const NAV_MODULE_ACTION_KIND: u16 = 0x0001;

fn is_footer_module_id(registry: &SettingsRegistry, id: &str) -> bool {
    let target = SettingsModuleId::from(id);
    registry.find_module(&target).is_some() && registry.zone_of(&target).is_none()
}

fn find_group_title<'a>(overlay: &'a ReorderLayoutOverlay, group_id: &str) -> Option<&'a str> {
    for node in &overlay.nodes {
        if let unbound_widgets::reorder::ReorderNode::UserGroup { id, title, .. } = node
            && id == group_id
        {
            return Some(title.as_str());
        }
    }
    None
}

fn find_footer_module_by_key(projection: &SidebarProjection, key: u64) -> Option<String> {
    projection.footer_items.iter().find_map(|item| {
        let item_key = encode_action_key(NAV_MODULE_ACTION_KIND, item.module_index as u32);
        (item_key == key).then(|| item.module_id.id_str().to_owned())
    })
}

fn find_main_node_id_by_key(projection: &SidebarProjection, key: u64) -> Option<String> {
    fn walk(entries: &[SidebarEntry], key: u64) -> Option<String> {
        for entry in entries {
            match entry {
                SidebarEntry::Item {
                    module_index,
                    module_id,
                } => {
                    if encode_action_key(NAV_MODULE_ACTION_KIND, *module_index as u32) == key {
                        return Some(module_id.id_str().to_owned());
                    }
                }
                SidebarEntry::CollapsibleGroup { id, children, .. } => {
                    if settings_sidebar_group_key(id) == key {
                        return Some(id.clone());
                    }
                    if let Some(found) = walk(children, key) {
                        return Some(found);
                    }
                }
                SidebarEntry::UserSeparator { id } => {
                    if settings_sidebar_user_sep_key(id) == key {
                        return Some(id.clone());
                    }
                }
                SidebarEntry::Header { .. } | SidebarEntry::Separator => {}
            }
        }
        None
    }
    walk(&projection.entries, key)
}

fn hit_test_sidebar_main_drop_target(
    item_rects: &BTreeMap<u64, Rect>,
    projection: &SidebarProjection,
    source_id: &str,
    dragging_group: bool,
    pos: Vec2,
) -> Option<ReorderDropTarget> {
    fn walk(
        item_rects: &BTreeMap<u64, Rect>,
        entries: &[SidebarEntry],
        source_id: &str,
        dragging_group: bool,
        pos: Vec2,
    ) -> Option<ReorderDropTarget> {
        for entry in entries {
            match entry {
                SidebarEntry::Item {
                    module_index,
                    module_id,
                } => {
                    let id = module_id.id_str();
                    let key = encode_action_key(NAV_MODULE_ACTION_KIND, *module_index as u32);
                    if id != source_id
                        && let Some(rect) = item_rects.get(&key).copied()
                        && !rect.is_empty()
                        && pos.y >= rect.origin.y
                        && pos.y <= rect.origin.y + rect.size.y
                    {
                        let placement =
                            compute_drop_placement_in_rect(pos, rect, ReorderAxis::Vertical, false);
                        return Some(ReorderDropTarget::new(id, placement));
                    }
                }
                SidebarEntry::CollapsibleGroup {
                    id,
                    collapsed,
                    children,
                    ..
                } => {
                    let key = settings_sidebar_group_key(id);
                    if id != source_id
                        && let Some(rect) = item_rects.get(&key).copied()
                        && !rect.is_empty()
                        && pos.y >= rect.origin.y
                        && pos.y <= rect.origin.y + rect.size.y
                    {
                        let allow_into_group = !dragging_group;
                        let placement = compute_drop_placement_in_rect(
                            pos,
                            rect,
                            ReorderAxis::Vertical,
                            allow_into_group,
                        );
                        return Some(ReorderDropTarget::new(id.clone(), placement));
                    }
                    if !collapsed
                        && let Some(hit) =
                            walk(item_rects, children, source_id, dragging_group, pos)
                    {
                        return Some(hit);
                    }
                }
                SidebarEntry::UserSeparator { id } => {
                    let key = settings_sidebar_user_sep_key(id);
                    if id != source_id
                        && let Some(rect) = item_rects.get(&key).copied()
                        && !rect.is_empty()
                        && pos.y >= rect.origin.y
                        && pos.y <= rect.origin.y + rect.size.y
                    {
                        let placement =
                            compute_drop_placement_in_rect(pos, rect, ReorderAxis::Vertical, false);
                        return Some(ReorderDropTarget::new(id.clone(), placement));
                    }
                }
                SidebarEntry::Header { .. } | SidebarEntry::Separator => {}
            }
        }
        None
    }
    walk(
        item_rects,
        &projection.entries,
        source_id,
        dragging_group,
        pos,
    )
}

fn hit_test_sidebar_footer_drop_target(
    item_rects: &BTreeMap<u64, Rect>,
    projection: &SidebarProjection,
    source_id: &str,
    pos: Vec2,
) -> Option<ReorderDropTarget> {
    for item in &projection.footer_items {
        let id = item.module_id.id_str();
        if id == source_id {
            continue;
        }
        let key = encode_action_key(NAV_MODULE_ACTION_KIND, item.module_index as u32);
        if let Some(rect) = item_rects.get(&key).copied()
            && !rect.is_empty()
            && pos.y >= rect.origin.y
            && pos.y <= rect.origin.y + rect.size.y
        {
            let placement = compute_drop_placement_in_rect(pos, rect, ReorderAxis::Vertical, false);
            return Some(ReorderDropTarget::new(id, placement));
        }
    }
    None
}

#[must_use]
pub fn compute_mirror_drop_index(
    from: usize,
    target_idx: usize,
    drop_after: bool,
    len: usize,
) -> usize {
    if len == 0 || from >= len || target_idx >= len {
        return from;
    }
    let raw_insert = if drop_after {
        target_idx.saturating_add(1)
    } else {
        target_idx
    };
    let adjusted = if from < raw_insert {
        raw_insert.saturating_sub(1)
    } else {
        raw_insert
    };
    adjusted.min(len.saturating_sub(1))
}

#[must_use]
pub fn resolve_sidebar_context_target(
    projection: &SidebarProjection,
    node_key: Option<u64>,
) -> Option<SidebarContextTarget> {
    let key = node_key?;
    if key == SETTINGS_SIDEBAR_MAIN_LIST_KEY {
        return Some(SidebarContextTarget::EmptyArea);
    }
    fn walk(entries: &[SidebarEntry], key: u64, in_group: bool) -> Option<SidebarContextTarget> {
        for entry in entries {
            match entry {
                SidebarEntry::Item {
                    module_index,
                    module_id,
                } => {
                    if encode_action_key(NAV_MODULE_ACTION_KIND, *module_index as u32) == key {
                        return Some(SidebarContextTarget::Item {
                            module_id: module_id.id_str().to_owned(),
                            in_group,
                        });
                    }
                }
                SidebarEntry::CollapsibleGroup { id, children, .. } => {
                    if settings_sidebar_group_key(id) == key {
                        return Some(SidebarContextTarget::UserGroup {
                            group_id: id.clone(),
                        });
                    }
                    if let Some(found) = walk(children, key, true) {
                        return Some(found);
                    }
                }
                SidebarEntry::UserSeparator { id } => {
                    if settings_sidebar_user_sep_key(id) == key {
                        return Some(SidebarContextTarget::UserSeparator { sep_id: id.clone() });
                    }
                }
                SidebarEntry::Header { .. } | SidebarEntry::Separator => {}
            }
        }
        None
    }
    if let Some(found) = walk(&projection.entries, key, false) {
        return Some(found);
    }
    let _ = is_user_separator_id;
    None
}

#[must_use]
pub fn default_sidebar_persist_scope(prefix: Option<&str>) -> UiStateScope {
    match prefix.map(str::trim) {
        Some(p) if !p.is_empty() => UiStateScope::Persistent(PersistKey::new(format!(
            "{p}/{SETTINGS_SIDEBAR_LAYOUT_PERSIST_KEY}"
        ))),
        _ => UiStateScope::Persistent(PersistKey::new(SETTINGS_SIDEBAR_LAYOUT_PERSIST_KEY)),
    }
}

#[must_use]
pub fn derive_footer_scope(main_scope: &UiStateScope) -> UiStateScope {
    match main_scope {
        UiStateScope::Ephemeral => UiStateScope::Ephemeral,
        UiStateScope::Scoped { scope_id, key } => UiStateScope::Scoped {
            scope_id: *scope_id,
            key: format!("{key}/footer"),
        },
        UiStateScope::Session(key) => UiStateScope::Session(format!("{key}/footer")),
        UiStateScope::Persistent(key) => {
            if key.as_str() == SETTINGS_SIDEBAR_LAYOUT_PERSIST_KEY {
                UiStateScope::Persistent(PersistKey::new(
                    SETTINGS_SIDEBAR_FOOTER_LAYOUT_PERSIST_KEY,
                ))
            } else {
                UiStateScope::Persistent(PersistKey::new(format!("{}/footer", key.as_str())))
            }
        }
    }
}
