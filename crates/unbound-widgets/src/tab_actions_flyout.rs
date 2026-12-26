use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{
    BlendMode, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement, pack_rgba8,
};
use unbound_icons::{FluentIcon, IconRenderOptions, IconSource};
use unbound_input::{
    CommandId, CommandRegistry, CursorKind, HitLayer, HitRegion, InputChord, KeyDisplayDialect,
    KeymapOverrides, ShortcutDisplaySpec, builtin_commands,
};
use unbound_math::{Rect, Vec2};
use unbound_text::search::{
    SearchConfig, SearchField, SearchMatcher, SearchOutcome, build_highlight_spans,
};
use unbound_text::{TextSpan, TextStyle};
use unbound_theme::Token;
use unbound_workspace::{ClosedEntry, ClosedTabHistory};

use crate::icon_renderer::IconDrawCommand;
use crate::kbd::{KbdSize, KbdVariant};
use crate::menu::{arbitrate_row_shortcut_aligned, measure_shortcut_column_width};
use crate::overlay::{
    AnchoredFlyoutFrame, AnchoredFlyoutStyle, FixedRowVirtualWindow, OverlayPaddingPreset,
    Placement,
};
use crate::primitive::{glyphs, glyphs_colored, instance, surface, surface_colored};
use crate::rich_text_line::{ColoredGlyphQuad, RichTextLineDesc};
use crate::search_box::{
    SearchBoxDesc, SearchBoxEscapeStage, SearchBoxEvent, SearchBoxKey, SearchBoxMode,
    SearchBoxOutcome, SearchBoxState, SearchBoxVisual, emit_search_box_with_shaper,
    reduce_search_box,
};
use crate::selection_indicator::{SelectionIndicatorState, push_selection_indicator};
use crate::shortcut_hint::emit_shortcut_hint;
use crate::surface_chrome::OverlayElevationTier;
use crate::text_input::TextInputVisual;
use crate::workspace_chrome::WorkspaceTabColorGroupTag;
use crate::{
    AlignX, AlignY, ControlState, OverlaySurface, TextCtx, UiWidget, WidgetInputEvent,
    WidgetOutput, WidgetReduceCtx, WidgetReduceOutcome,
};

pub const TAB_ACTIONS_FLYOUT_WIDTH: f32 = 336.0;
pub const TAB_ACTIONS_FLYOUT_RADIUS: f32 = 8.0;
pub const TAB_ACTIONS_FLYOUT_PADDING: f32 = 8.0;
pub const TAB_ACTIONS_ROW_HEIGHT: f32 = 32.0;
pub const TAB_ACTIONS_SEARCH_HEIGHT: f32 = 32.0;
pub const TAB_ACTIONS_SECTION_HEADER_HEIGHT: f32 = 24.0;
pub const TAB_ACTIONS_RESULT_ROW_HEIGHT: f32 = 32.0;
pub const TAB_ACTIONS_FLYOUT_BLUR: f32 = 16.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TabActionsTopAction {
    ToggleVerticalTabs,
    ToggleHoverPreview,
    OrganizeTabs,
    ManageWorkspaces,
}

impl TabActionsTopAction {
    const fn stable_offset(self) -> u64 {
        match self {
            Self::ToggleVerticalTabs => 1,
            Self::OrganizeTabs => 2,
            Self::ManageWorkspaces => 3,
            Self::ToggleHoverPreview => 4,
        }
    }
}

#[must_use]
pub const fn tab_actions_flyout_overlay_node(base_key: u64) -> u64 {
    base_key ^ 0x5441_464C_0000_0001u64
}

#[must_use]
pub const fn tab_actions_flyout_action_node(base_key: u64, action: TabActionsTopAction) -> u64 {
    base_key ^ (0x5441_464C_0000_0100u64 + action.stable_offset())
}

#[must_use]
pub const fn tab_actions_flyout_search_node(base_key: u64) -> u64 {
    base_key ^ 0x5441_464C_0000_0200u64
}

#[must_use]
pub const fn tab_actions_flyout_scroll_node(base_key: u64) -> u64 {
    base_key ^ 0x5441_464C_0000_0300u64
}

#[must_use]
pub const fn tab_actions_flyout_item_node(base_key: u64, row_index: usize) -> u64 {
    base_key ^ (0x5441_464C_1000_0000u64 + row_index as u64)
}

#[must_use]
pub const fn tab_actions_flyout_item_close_node(base_key: u64, row_index: usize) -> u64 {
    base_key ^ (0x5441_464C_2000_0000u64 + row_index as u64)
}

#[must_use]
pub const fn resolve_tab_actions_flyout_item_close_index(
    base_key: u64,
    node: u64,
    row_count: usize,
) -> Option<usize> {
    let raw = node ^ base_key;
    if raw < 0x5441_464C_2000_0000u64 {
        return None;
    }
    let idx = (raw - 0x5441_464C_2000_0000u64) as usize;
    if idx < row_count { Some(idx) } else { None }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TabFlyoutSection {
    OpenTabs,
    RecentlyClosed,
    OtherWorkspaces,
}

impl TabFlyoutSection {
    pub const ALL: [Self; 3] = [Self::OpenTabs, Self::RecentlyClosed, Self::OtherWorkspaces];

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::OpenTabs => "Open tabs",
            Self::RecentlyClosed => "Recently closed",
            Self::OtherWorkspaces => "Other workspaces",
        }
    }

    #[must_use]
    pub const fn localized_title(self, locale: crate::Locale) -> &'static str {
        let cat =
            crate::i18n::catalogs::tab_actions_flyout::TabActionsFlyoutCatalog::for_locale(locale);
        match self {
            Self::OpenTabs => cat.section_open_tabs,
            Self::RecentlyClosed => cat.section_recently_closed,
            Self::OtherWorkspaces => cat.section_other_workspaces,
        }
    }

    const fn stable_offset(self) -> u64 {
        match self {
            Self::OpenTabs => 1,
            Self::RecentlyClosed => 2,
            Self::OtherWorkspaces => 3,
        }
    }
}

#[must_use]
pub const fn tab_actions_flyout_section_node(base_key: u64, section: TabFlyoutSection) -> u64 {
    base_key ^ (0x5441_464C_0400_0000u64 + section.stable_offset())
}

#[must_use]
pub const fn resolve_tab_actions_flyout_section_node(
    base_key: u64,
    node: u64,
) -> Option<TabFlyoutSection> {
    if node == tab_actions_flyout_section_node(base_key, TabFlyoutSection::OpenTabs) {
        Some(TabFlyoutSection::OpenTabs)
    } else if node == tab_actions_flyout_section_node(base_key, TabFlyoutSection::RecentlyClosed) {
        Some(TabFlyoutSection::RecentlyClosed)
    } else if node == tab_actions_flyout_section_node(base_key, TabFlyoutSection::OtherWorkspaces) {
        Some(TabFlyoutSection::OtherWorkspaces)
    } else {
        None
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TabFlyoutKeyActivation {
    ToggledSection(TabFlyoutSection),
    ActivateRow(usize),
}

#[must_use]
pub fn resolve_tab_search_shortcut_label(
    registry: &CommandRegistry,
    overrides: &KeymapOverrides,
    dialect: KeyDisplayDialect,
) -> Option<String> {
    registry
        .display_spec_for(&CommandId::new(builtin_commands::TAB_SEARCH), overrides)
        .map(|spec| spec.plain_text(dialect))
        .filter(|label| !label.trim().is_empty())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTabFlyoutEntry {
    pub group_id: u64,
    pub slot_id: u64,
    pub content_id: u64,
    pub title: String,
    pub active: bool,
    pub pinned: bool,
    pub color_group: Option<WorkspaceTabColorGroupTag>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentlyClosedFlyoutEntry {
    pub entry_id: u64,
    pub batch_index: Option<usize>,
    pub title: String,
    pub subtitle: Option<String>,
    pub closed_at_epoch_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalSpaceTabEntry {
    pub space_id: String,
    pub space_name: String,
    pub tab_id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub keywords: Option<String>,
    pub accent_rgba: Option<[u8; 4]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrossSpaceJumpRequest {
    pub space_id: String,
    pub space_name: String,
    pub tab_id: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabFlyoutRowKind {
    SectionHeader {
        section: TabFlyoutSection,
        title: String,
        collapsed: bool,
    },
    OpenTab(OpenTabFlyoutEntry),
    RecentlyClosed(RecentlyClosedFlyoutEntry),
    ExternalSpaceTab(ExternalSpaceTabEntry),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabFlyoutRow {
    pub kind: TabFlyoutRowKind,
    pub title: String,
    pub subtitle: Option<String>,
    pub title_char_ranges: Vec<(usize, usize)>,
    pub score: u32,
}

impl TabFlyoutRow {
    #[must_use]
    pub const fn is_interactive(&self) -> bool {
        true
    }
}

#[must_use]
pub fn format_relative_closed_time(closed_at_epoch_ms: u64, now_epoch_ms: u64) -> String {
    if closed_at_epoch_ms == 0 {
        return String::new();
    }
    let elapsed_ms = now_epoch_ms.saturating_sub(closed_at_epoch_ms);
    const MINUTE_MS: u64 = 60_000;
    const HOUR_MS: u64 = 60 * MINUTE_MS;
    const DAY_MS: u64 = 24 * HOUR_MS;
    if elapsed_ms < MINUTE_MS {
        "Just now".to_owned()
    } else if elapsed_ms < HOUR_MS {
        format!("{}m ago", elapsed_ms / MINUTE_MS)
    } else if elapsed_ms < DAY_MS {
        format!("{}h ago", elapsed_ms / HOUR_MS)
    } else if elapsed_ms < 2 * DAY_MS {
        "Yesterday".to_owned()
    } else {
        format!("{}d ago", elapsed_ms / DAY_MS)
    }
}

#[must_use]
pub fn format_recently_closed_subtitle(
    subtitle: Option<&str>,
    closed_at_epoch_ms: u64,
    now_epoch_ms: u64,
) -> String {
    let rel = format_relative_closed_time(closed_at_epoch_ms, now_epoch_ms);
    let base = subtitle.map(str::trim).filter(|s| !s.is_empty());
    match (base, rel.is_empty()) {
        (Some(sub), false) => format!("{sub} · {rel}"),
        (Some(sub), true) => sub.to_owned(),
        (None, false) => rel,
        (None, true) => String::new(),
    }
}

fn current_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[must_use]
pub fn collect_recently_closed_entries(
    history: &ClosedTabHistory,
    max_entries: usize,
) -> Vec<RecentlyClosedFlyoutEntry> {
    let mut out = Vec::new();
    for entry in history.entries() {
        if out.len() >= max_entries {
            break;
        }
        match entry {
            ClosedEntry::SingleTab {
                entry_id,
                closed_at_epoch_ms,
                payload,
                ..
            } => {
                let title = if payload.title.trim().is_empty() {
                    format!("Tab {}", payload.content_id.raw())
                } else {
                    payload.title.clone()
                };
                out.push(RecentlyClosedFlyoutEntry {
                    entry_id: *entry_id,
                    batch_index: None,
                    title,
                    subtitle: payload.pinned.then(|| "Pinned".to_owned()),
                    closed_at_epoch_ms: *closed_at_epoch_ms,
                });
            }
            ClosedEntry::BatchTabs {
                entry_id,
                closed_at_epoch_ms,
                entries,
                ..
            } => {
                for (idx, item) in entries.iter().enumerate() {
                    if out.len() >= max_entries {
                        break;
                    }
                    let title = if item.payload.title.trim().is_empty() {
                        format!("Tab {}", item.payload.content_id.raw())
                    } else {
                        item.payload.title.clone()
                    };
                    out.push(RecentlyClosedFlyoutEntry {
                        entry_id: *entry_id,
                        batch_index: Some(idx),
                        title,
                        subtitle: Some("Batch closed".to_owned()),
                        closed_at_epoch_ms: *closed_at_epoch_ms,
                    });
                }
            }
            ClosedEntry::NestedWorkbench {
                entry_id,
                closed_at_epoch_ms,
                title,
                payloads,
                ..
            } => {
                let display = title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("Workbench ({})", payloads.len()));
                out.push(RecentlyClosedFlyoutEntry {
                    entry_id: *entry_id,
                    batch_index: None,
                    title: display,
                    subtitle: Some("Workbench".to_owned()),
                    closed_at_epoch_ms: *closed_at_epoch_ms,
                });
            }
            ClosedEntry::ClosedWindow {
                entry_id,
                closed_at_epoch_ms,
                payloads,
                ..
            } => {
                let first_title = payloads
                    .first()
                    .map(|p| p.title.trim())
                    .filter(|s| !s.is_empty());
                let display = match first_title {
                    Some(first) if payloads.len() > 1 => {
                        format!("{first} +{}", payloads.len() - 1)
                    }
                    Some(first) => first.to_owned(),
                    None => format!("Window ({} tabs)", payloads.len()),
                };
                out.push(RecentlyClosedFlyoutEntry {
                    entry_id: *entry_id,
                    batch_index: None,
                    title: display,
                    subtitle: Some("Closed window".to_owned()),
                    closed_at_epoch_ms: *closed_at_epoch_ms,
                });
            }
        }
    }
    out
}

#[must_use]
pub const fn localized_top_action_label(
    action: TabActionsTopAction,
    vertical_tabs: bool,
    hover_preview_suppressed: bool,
    locale: crate::Locale,
) -> &'static str {
    let cat =
        crate::i18n::catalogs::tab_actions_flyout::TabActionsFlyoutCatalog::for_locale(locale);
    match action {
        TabActionsTopAction::ToggleVerticalTabs => {
            if vertical_tabs {
                cat.turn_off_vertical_tabs
            } else {
                cat.turn_on_vertical_tabs
            }
        }
        TabActionsTopAction::ToggleHoverPreview => {
            if hover_preview_suppressed {
                cat.turn_on_hover_preview
            } else {
                cat.turn_off_hover_preview
            }
        }
        TabActionsTopAction::OrganizeTabs => cat.organize_tabs,
        TabActionsTopAction::ManageWorkspaces => cat.manage_workspaces,
    }
}

#[must_use]
const fn localized_search_placeholder(locale: crate::Locale) -> &'static str {
    crate::i18n::catalogs::tab_actions_flyout::TabActionsFlyoutCatalog::for_locale(locale)
        .search_placeholder
}

#[must_use]
const fn localized_empty_tabs_label(locale: crate::Locale) -> &'static str {
    crate::i18n::catalogs::tab_actions_flyout::TabActionsFlyoutCatalog::for_locale(locale)
        .empty_tabs
}

#[must_use]
pub fn flyout_search_box_desc(rect: Rect) -> SearchBoxDesc {
    let placeholder = localized_search_placeholder(crate::i18n::global_locale());
    SearchBoxDesc::new(rect)
        .with_mode(SearchBoxMode::InlineFilter)
        .with_label(placeholder)
        .with_placeholder(placeholder)
        .with_search_config(SearchConfig::new())
}

#[derive(Clone, Debug)]
pub struct TabActionsFlyoutState {
    pub open: bool,
    pub search: SearchBoxState,
    pub highlighted_row: Option<usize>,
    pub scroll_y: f32,
    pub tab_list_group_id: Option<u64>,
    pub anchor_override: Option<Rect>,
    pub open_tabs_collapsed: bool,
    pub recently_closed_collapsed: bool,
    pub other_workspaces_collapsed: bool,
    pub hover_preview_suppressed: bool,
}

impl Default for TabActionsFlyoutState {
    fn default() -> Self {
        Self::new()
    }
}

impl TabActionsFlyoutState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            open: false,
            search: SearchBoxState::new(),
            highlighted_row: None,
            scroll_y: 0.0,
            tab_list_group_id: None,
            anchor_override: None,
            open_tabs_collapsed: false,
            recently_closed_collapsed: false,
            other_workspaces_collapsed: false,
            hover_preview_suppressed: false,
        }
    }

    pub fn open_and_focus(&mut self) {
        self.open = true;
        self.search.focused = true;
        self.search.open = true;
        self.search.search_bar_expanded = true;
        self.scroll_y = 0.0;
        self.highlighted_row = None;
        self.tab_list_group_id = None;
        self.anchor_override = None;
    }

    pub fn open_tab_list_anchored(&mut self, anchor_rect: Rect, group_id: u64) {
        self.open = true;
        self.search.focused = true;
        self.search.open = true;
        self.search.search_bar_expanded = true;
        self.scroll_y = 0.0;
        self.highlighted_row = None;
        self.tab_list_group_id = Some(group_id);
        self.anchor_override = Some(anchor_rect);
    }

    pub fn close(&mut self) {
        self.open = false;
        self.search.focused = false;
        self.search.open = false;
        self.search.edit.set_text("");
        self.search.cache.invalidate();
        self.highlighted_row = None;
        self.scroll_y = 0.0;
        self.tab_list_group_id = None;
        self.anchor_override = None;
    }

    #[must_use]
    pub const fn is_section_collapsed(&self, section: TabFlyoutSection) -> bool {
        match section {
            TabFlyoutSection::OpenTabs => self.open_tabs_collapsed,
            TabFlyoutSection::RecentlyClosed => self.recently_closed_collapsed,
            TabFlyoutSection::OtherWorkspaces => self.other_workspaces_collapsed,
        }
    }

    pub fn toggle_section(&mut self, section: TabFlyoutSection) {
        match section {
            TabFlyoutSection::OpenTabs => {
                self.open_tabs_collapsed = !self.open_tabs_collapsed;
            }
            TabFlyoutSection::RecentlyClosed => {
                self.recently_closed_collapsed = !self.recently_closed_collapsed;
            }
            TabFlyoutSection::OtherWorkspaces => {
                self.other_workspaces_collapsed = !self.other_workspaces_collapsed;
            }
        }
        self.scroll_y = 0.0;
    }

    #[must_use]
    pub fn is_section_effectively_expanded(&self, section: TabFlyoutSection) -> bool {
        if !self.search.query().trim().is_empty() {
            return true;
        }
        !self.is_section_collapsed(section)
    }

    pub fn reduce_search(&mut self, rect: Rect, event: &SearchBoxEvent) -> SearchBoxOutcome {
        let desc = flyout_search_box_desc(rect);
        let outcome = reduce_search_box(&desc, &mut self.search, event);
        if outcome.query_changed {
            self.scroll_y = 0.0;
            self.highlighted_row = None;
        }
        if outcome.escape_stage == Some(SearchBoxEscapeStage::Blurred) {
            self.close();
        }
        outcome
    }

    pub fn handle_escape(&mut self) -> Option<SearchBoxEscapeStage> {
        if !self.open {
            return None;
        }
        let outcome = self.reduce_search(
            Rect::new(0.0, 0.0, 280.0, TAB_ACTIONS_SEARCH_HEIGHT),
            &SearchBoxEvent::Key {
                key: SearchBoxKey::Escape,
                ctrl: false,
                alt: false,
                shift: false,
            },
        );
        outcome.escape_stage
    }

    #[must_use]
    pub fn resolve_rows(
        &self,
        open_tabs: &[OpenTabFlyoutEntry],
        recently_closed: &[RecentlyClosedFlyoutEntry],
        external_space_tabs: &[ExternalSpaceTabEntry],
    ) -> Vec<TabFlyoutRow> {
        self.resolve_rows_with_now(
            open_tabs,
            recently_closed,
            external_space_tabs,
            current_epoch_ms(),
        )
    }

    #[must_use]
    pub fn resolve_rows_with_now(
        &self,
        open_tabs: &[OpenTabFlyoutEntry],
        recently_closed: &[RecentlyClosedFlyoutEntry],
        external_space_tabs: &[ExternalSpaceTabEntry],
        now_epoch_ms: u64,
    ) -> Vec<TabFlyoutRow> {
        let trimmed = self.search.query().trim();
        let matcher = SearchMatcher::with_config(SearchConfig::new());
        let mut rows = Vec::new();

        let locale = crate::i18n::global_locale();
        let open_rows = match_open_tabs(open_tabs, trimmed, &matcher);
        if !open_rows.is_empty() {
            let collapsed = !self.is_section_effectively_expanded(TabFlyoutSection::OpenTabs);
            let title = TabFlyoutSection::OpenTabs
                .localized_title(locale)
                .to_owned();
            rows.push(TabFlyoutRow {
                kind: TabFlyoutRowKind::SectionHeader {
                    section: TabFlyoutSection::OpenTabs,
                    title: title.clone(),
                    collapsed,
                },
                title,
                subtitle: None,
                title_char_ranges: Vec::new(),
                score: 0,
            });
            if !collapsed {
                rows.extend(open_rows);
            }
        }

        let closed_rows = match_recently_closed(recently_closed, trimmed, &matcher, now_epoch_ms);
        if !closed_rows.is_empty() {
            let collapsed = !self.is_section_effectively_expanded(TabFlyoutSection::RecentlyClosed);
            let title = TabFlyoutSection::RecentlyClosed
                .localized_title(locale)
                .to_owned();
            rows.push(TabFlyoutRow {
                kind: TabFlyoutRowKind::SectionHeader {
                    section: TabFlyoutSection::RecentlyClosed,
                    title: title.clone(),
                    collapsed,
                },
                title,
                subtitle: None,
                title_char_ranges: Vec::new(),
                score: 0,
            });
            if !collapsed {
                rows.extend(closed_rows);
            }
        }

        let external_rows = match_external_space_tabs(external_space_tabs, trimmed, &matcher);
        if !external_rows.is_empty() {
            let collapsed =
                !self.is_section_effectively_expanded(TabFlyoutSection::OtherWorkspaces);
            let title = TabFlyoutSection::OtherWorkspaces
                .localized_title(locale)
                .to_owned();
            rows.push(TabFlyoutRow {
                kind: TabFlyoutRowKind::SectionHeader {
                    section: TabFlyoutSection::OtherWorkspaces,
                    title: title.clone(),
                    collapsed,
                },
                title,
                subtitle: None,
                title_char_ranges: Vec::new(),
                score: 0,
            });
            if !collapsed {
                rows.extend(external_rows);
            }
        }

        rows
    }

    pub fn move_highlight(&mut self, rows: &[TabFlyoutRow], delta: isize) {
        let interactive_indices: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.is_interactive().then_some(i))
            .collect();
        if interactive_indices.is_empty() {
            self.highlighted_row = None;
            return;
        }
        let current_pos = self
            .highlighted_row
            .and_then(|idx| interactive_indices.iter().position(|&i| i == idx));
        let next_pos = match current_pos {
            Some(pos) => {
                let len = interactive_indices.len() as isize;
                ((pos as isize + delta).rem_euclid(len)) as usize
            }
            None => {
                if delta >= 0 {
                    0
                } else {
                    interactive_indices.len() - 1
                }
            }
        };
        self.highlighted_row = Some(interactive_indices[next_pos]);
    }

    pub fn handle_row_activation_key(
        &mut self,
        rows: &[TabFlyoutRow],
        is_space: bool,
    ) -> Option<TabFlyoutKeyActivation> {
        let idx = self.effective_highlighted_row(rows)?;
        match rows.get(idx).map(|r| &r.kind) {
            Some(TabFlyoutRowKind::SectionHeader { section, .. }) => {
                if is_space && self.highlighted_row != Some(idx) {
                    return None;
                }
                let section = *section;
                self.toggle_section(section);
                Some(TabFlyoutKeyActivation::ToggledSection(section))
            }
            Some(_) if !is_space => Some(TabFlyoutKeyActivation::ActivateRow(idx)),
            _ => None,
        }
    }

    #[must_use]
    pub fn effective_highlighted_row(&self, rows: &[TabFlyoutRow]) -> Option<usize> {
        if let Some(idx) = self.highlighted_row {
            if rows.get(idx).is_some_and(TabFlyoutRow::is_interactive) {
                return Some(idx);
            }
        }
        rows.iter()
            .position(|row| {
                row.is_interactive() && !matches!(row.kind, TabFlyoutRowKind::SectionHeader { .. })
            })
            .or_else(|| rows.iter().position(TabFlyoutRow::is_interactive))
    }
}

fn match_open_tabs(
    items: &[OpenTabFlyoutEntry],
    trimmed_query: &str,
    matcher: &SearchMatcher,
) -> Vec<TabFlyoutRow> {
    if trimmed_query.is_empty() {
        return items
            .iter()
            .map(|entry| TabFlyoutRow {
                kind: TabFlyoutRowKind::OpenTab(entry.clone()),
                title: entry.title.clone(),
                subtitle: entry
                    .color_group
                    .as_ref()
                    .map(|cg| cg.title.clone())
                    .filter(|t| !t.trim().is_empty()),
                title_char_ranges: Vec::new(),
                score: 0,
            })
            .collect();
    }

    let mut matched: Vec<(usize, TabFlyoutRow)> = Vec::new();
    for (idx, entry) in items.iter().enumerate() {
        let group_title = entry
            .color_group
            .as_ref()
            .map(|cg| cg.title.as_str())
            .unwrap_or("");
        let fields = [
            SearchField::new(&entry.title, 100),
            SearchField::new(group_title, 50),
        ];
        if let Some(outcome) = matcher.match_fields(&fields, trimmed_query) {
            matched.push((
                idx,
                TabFlyoutRow {
                    kind: TabFlyoutRowKind::OpenTab(entry.clone()),
                    title: entry.title.clone(),
                    subtitle: (!group_title.trim().is_empty()).then(|| group_title.to_owned()),
                    title_char_ranges: title_ranges_from_outcome(&outcome),
                    score: outcome.score,
                },
            ));
        }
    }
    matched.sort_by(|(ia, ra), (ib, rb)| rb.score.cmp(&ra.score).then_with(|| ia.cmp(ib)));
    matched.into_iter().map(|(_, row)| row).collect()
}

fn match_recently_closed(
    items: &[RecentlyClosedFlyoutEntry],
    trimmed_query: &str,
    matcher: &SearchMatcher,
    now_epoch_ms: u64,
) -> Vec<TabFlyoutRow> {
    if trimmed_query.is_empty() {
        return items
            .iter()
            .map(|entry| {
                let formatted_sub = format_recently_closed_subtitle(
                    entry.subtitle.as_deref(),
                    entry.closed_at_epoch_ms,
                    now_epoch_ms,
                );
                TabFlyoutRow {
                    kind: TabFlyoutRowKind::RecentlyClosed(entry.clone()),
                    title: entry.title.clone(),
                    subtitle: (!formatted_sub.is_empty()).then_some(formatted_sub),
                    title_char_ranges: Vec::new(),
                    score: 0,
                }
            })
            .collect();
    }

    let mut matched: Vec<(usize, TabFlyoutRow)> = Vec::new();
    for (idx, entry) in items.iter().enumerate() {
        let sub = entry.subtitle.as_deref().unwrap_or("");
        let fields = [
            SearchField::new(&entry.title, 100),
            SearchField::new(sub, 40),
        ];
        if let Some(outcome) = matcher.match_fields(&fields, trimmed_query) {
            let formatted_sub = format_recently_closed_subtitle(
                entry.subtitle.as_deref(),
                entry.closed_at_epoch_ms,
                now_epoch_ms,
            );
            matched.push((
                idx,
                TabFlyoutRow {
                    kind: TabFlyoutRowKind::RecentlyClosed(entry.clone()),
                    title: entry.title.clone(),
                    subtitle: (!formatted_sub.is_empty()).then_some(formatted_sub),
                    title_char_ranges: title_ranges_from_outcome(&outcome),
                    score: outcome.score,
                },
            ));
        }
    }
    matched.sort_by(|(ia, ra), (ib, rb)| rb.score.cmp(&ra.score).then_with(|| ia.cmp(ib)));
    matched.into_iter().map(|(_, row)| row).collect()
}

fn match_external_space_tabs(
    items: &[ExternalSpaceTabEntry],
    trimmed_query: &str,
    matcher: &SearchMatcher,
) -> Vec<TabFlyoutRow> {
    if trimmed_query.is_empty() {
        return items
            .iter()
            .map(|entry| TabFlyoutRow {
                kind: TabFlyoutRowKind::ExternalSpaceTab(entry.clone()),
                title: entry.title.clone(),
                subtitle: Some(entry.space_name.clone()),
                title_char_ranges: Vec::new(),
                score: 0,
            })
            .collect();
    }

    let mut matched: Vec<(usize, TabFlyoutRow)> = Vec::new();
    for (idx, entry) in items.iter().enumerate() {
        let kw = entry.keywords.as_deref().unwrap_or("");
        let sub = entry.subtitle.as_deref().unwrap_or("");
        let fields = [
            SearchField::new(&entry.title, 100),
            SearchField::new(&entry.space_name, 65),
            SearchField::new(sub, 50),
            SearchField::new(kw, 40),
        ];
        if let Some(outcome) = matcher.match_fields(&fields, trimmed_query) {
            matched.push((
                idx,
                TabFlyoutRow {
                    kind: TabFlyoutRowKind::ExternalSpaceTab(entry.clone()),
                    title: entry.title.clone(),
                    subtitle: Some(entry.space_name.clone()),
                    title_char_ranges: title_ranges_from_outcome(&outcome),
                    score: outcome.score,
                },
            ));
        }
    }
    matched.sort_by(|(ia, ra), (ib, rb)| rb.score.cmp(&ra.score).then_with(|| ia.cmp(ib)));
    matched.into_iter().map(|(_, row)| row).collect()
}

fn title_ranges_from_outcome(outcome: &SearchOutcome) -> Vec<(usize, usize)> {
    outcome
        .field_matches
        .iter()
        .find(|fm| fm.field_index == 0)
        .map(|fm| fm.char_ranges.clone())
        .unwrap_or_default()
}

#[derive(Clone, Debug)]
pub struct TabActionsFlyoutWidget {
    pub base_key: u64,
    pub anchor_rect: Rect,
    pub viewport: Rect,
    pub vertical_tabs: bool,
    pub can_organize_tabs: bool,
    pub state: TabActionsFlyoutState,
    pub open_tabs: Vec<OpenTabFlyoutEntry>,
    pub recently_closed: Vec<RecentlyClosedFlyoutEntry>,
    pub external_space_tabs: Vec<ExternalSpaceTabEntry>,
}

impl TabActionsFlyoutWidget {
    #[must_use]
    pub fn compute_geometry(&self, row_count: usize) -> TabActionsFlyoutGeometry {
        let top_actions = self.top_actions();
        let top_h = top_actions.len() as f32 * TAB_ACTIONS_ROW_HEIGHT;
        let divider_h = if top_actions.is_empty() {
            0.0_f32
        } else {
            9.0_f32
        };
        let search_h = TAB_ACTIONS_SEARCH_HEIGHT;
        let list_natural_h = if row_count == 0 {
            TAB_ACTIONS_RESULT_ROW_HEIGHT
        } else {
            row_count as f32 * TAB_ACTIONS_RESULT_ROW_HEIGHT
        };
        let natural_h = (TAB_ACTIONS_FLYOUT_PADDING * 2.0
            + top_h
            + divider_h
            + search_h
            + 8.0
            + list_natural_h)
            .max(210.0);
        let min_h = 210.0_f32.min(natural_h);

        let popup_w = TAB_ACTIONS_FLYOUT_WIDTH.min((self.viewport.width() - 8.0).max(200.0));
        let frame = AnchoredFlyoutFrame::place_adaptive(
            self.anchor_rect,
            Vec2::new(popup_w, natural_h),
            Vec2::new(popup_w, min_h),
            self.viewport,
            Placement::BottomStart,
            crate::overlay::TOOLTIP_VIEWPORT_MARGIN,
            tab_actions_flyout_style(),
        );
        let popup_rect = frame.popup_rect();
        let inner_x = frame.inner_rect.origin.x;
        let inner_w = frame.inner_rect.width();
        let mut cursor_y = frame.inner_rect.origin.y;

        let mut action_rects = Vec::with_capacity(top_actions.len());
        for action in top_actions {
            let r = Rect::new(inner_x, cursor_y, inner_w, TAB_ACTIONS_ROW_HEIGHT);
            action_rects.push((action, r));
            cursor_y += TAB_ACTIONS_ROW_HEIGHT;
        }

        let divider_rect = if divider_h > 0.0 {
            Rect::new(inner_x + 4.0, cursor_y + 4.0, (inner_w - 8.0).max(0.0), 1.0)
        } else {
            Rect::new(inner_x, cursor_y, 0.0, 0.0)
        };
        cursor_y += divider_h;

        let search_rect = Rect::new(inner_x, cursor_y, inner_w, search_h);
        cursor_y += search_h + 6.0;

        let list_h = (popup_rect.max().y - TAB_ACTIONS_FLYOUT_PADDING - cursor_y).max(32.0);
        let list_viewport = Rect::new(inner_x, cursor_y, inner_w, list_h);

        TabActionsFlyoutGeometry {
            popup_rect,
            chosen_placement: frame.placed.chosen_placement,
            action_rects,
            divider_rect,
            search_rect,
            list_viewport,
        }
    }

    fn top_actions(&self) -> Vec<TabActionsTopAction> {
        let mut actions = vec![
            TabActionsTopAction::ToggleVerticalTabs,
            TabActionsTopAction::ToggleHoverPreview,
        ];
        if self.can_organize_tabs {
            actions.push(TabActionsTopAction::OrganizeTabs);
        }
        actions.push(TabActionsTopAction::ManageWorkspaces);
        actions
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabActionsFlyoutGeometry {
    pub popup_rect: Rect,
    pub chosen_placement: Placement,
    pub action_rects: Vec<(TabActionsTopAction, Rect)>,
    pub divider_rect: Rect,
    pub search_rect: Rect,
    pub list_viewport: Rect,
}

impl UiWidget for TabActionsFlyoutWidget {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::OverlayHost;

    fn initial_state(&self) -> Self::State {}

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::ZERO
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::ignored()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        _rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut out = WidgetOutput::default();
        if !self.state.open {
            return out;
        }

        let rows = self.state.resolve_rows(
            &self.open_tabs,
            &self.recently_closed,
            &self.external_space_tabs,
        );
        let geom = self.compute_geometry(rows.len());
        let overlay_key = tab_actions_flyout_overlay_node(self.base_key);
        let mut overlay =
            AnchoredFlyoutFrame::from_rect(geom.popup_rect, tab_actions_flyout_style())
                .build_popover_surface(overlay_key)
                .with_placement(geom.chosen_placement);

        let registry = CommandRegistry::with_builtin_defaults();
        let overrides = KeymapOverrides::new();
        let dialect = KeyDisplayDialect::host_default();
        let top_action_spec = |action: TabActionsTopAction| -> Option<ShortcutDisplaySpec> {
            if action == TabActionsTopAction::ToggleVerticalTabs {
                registry
                    .effective_binding_for(
                        &CommandId::new(builtin_commands::TAB_TOGGLE_VERTICAL),
                        &overrides,
                    )
                    .and_then(|eff| ShortcutDisplaySpec::from_effective_binding(&eff))
                    .or_else(|| {
                        Some(ShortcutDisplaySpec::from_chord(
                            InputChord::character(',').with_ctrl().with_shift(),
                        ))
                    })
            } else {
                None
            }
        };
        let aligned_shortcut_col_w = measure_shortcut_column_width(
            geom.action_rects
                .iter()
                .filter_map(|(action, _)| top_action_spec(*action)),
            dialect,
            KbdSize::Xs,
            KbdVariant::Plain,
            Some(text_ctx),
        );
        let aligned_shortcut_col = (aligned_shortcut_col_w > 0.0).then_some(aligned_shortcut_col_w);

        let locale = crate::i18n::global_locale();
        for (action, row_r) in &geom.action_rects {
            let act_key = tab_actions_flyout_action_node(self.base_key, *action);
            let label = localized_top_action_label(
                *action,
                self.vertical_tabs,
                self.state.hover_preview_suppressed,
                locale,
            );
            let icon = match action {
                TabActionsTopAction::ToggleVerticalTabs => FluentIcon::Layers,
                TabActionsTopAction::ToggleHoverPreview => FluentIcon::Eye,
                TabActionsTopAction::OrganizeTabs => FluentIcon::Snap,
                TabActionsTopAction::ManageWorkspaces => FluentIcon::Grid,
            };

            let icon_rect = Rect::new(
                row_r.origin.x + 8.0,
                row_r.origin.y + (row_r.size.y - 16.0) * 0.5,
                16.0,
                16.0,
            );
            overlay.icons.push(IconDrawCommand::centered(
                IconSource::fluent(icon),
                icon_rect,
                16.0,
                IconRenderOptions::new(Token::TEXT_PRIMARY).with_z(2),
            ));

            let content_left = icon_rect.max().x + 8.0;
            let content_right = (row_r.max().x - 8.0).max(content_left);
            let full_label_w = text_ctx.measure_line(label, 13.0, 500).x;
            let spec = top_action_spec(*action);
            let arb = arbitrate_row_shortcut_aligned(
                content_left,
                content_right,
                row_r.origin.y,
                row_r.size.y,
                full_label_w,
                spec.as_ref(),
                dialect,
                KbdSize::Xs,
                KbdVariant::Plain,
                2,
                aligned_shortcut_col,
                Some(text_ctx),
            );
            let label_rect = Rect::new(
                content_left,
                row_r.origin.y,
                arb.label_max_width,
                row_r.size.y,
            );
            let shaped = text_ctx.shape_line_ellipsized(
                label,
                label_rect,
                13.0,
                500,
                AlignX::Left,
                AlignY::Middle,
            );
            glyphs(
                &shaped,
                Token::TEXT_PRIMARY,
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );

            if let Some(hint_desc) = arb.shortcut_hint {
                let hint_out = emit_shortcut_hint(
                    act_key ^ 0x4849_4E54,
                    &hint_desc,
                    ControlState::default(),
                    Some(text_ctx),
                );
                overlay.append_child_primitives(hint_out);
            }

            overlay.hits.push(
                HitRegion::new(act_key, HitLayer::TransientPopup, 3, *row_r)
                    .with_cursor(CursorKind::Pointer),
            );
            overlay.push_focus_node(unbound_input::FocusNode::new(unbound_input::FocusId::new(
                act_key,
            )));
            overlay.a11y.push((
                act_key,
                A11yNode::new(Role::Button, label.to_owned(), *row_r),
            ));
        }

        if geom.divider_rect.size.y > 0.0 {
            overlay
                .primitives
                .push(surface(geom.divider_rect, 0.0, Token::DIVIDER, 1));
        }

        let search_node = tab_actions_flyout_search_node(self.base_key);
        let search_shortcut_label =
            resolve_tab_search_shortcut_label(&registry, &overrides, dialect);
        let sb_desc = flyout_search_box_desc(geom.search_rect)
            .with_z(2)
            .with_shortcut_badge(search_shortcut_label.clone());
        let mut sb_state = self.state.search.clone();
        let ti_desc = sb_desc.text_input_desc();
        let right_reserve = if sb_state.edit.text().is_empty() && search_shortcut_label.is_some() {
            100.0
        } else {
            52.0
        };
        let text_r = Rect::new(
            ti_desc.rect.origin.x + 28.0,
            ti_desc.rect.origin.y + 2.0,
            (ti_desc.rect.width() - right_reserve).max(16.0),
            (ti_desc.rect.height() - 4.0).max(12.0),
        );
        let display_str = if !sb_state.edit.text().is_empty() {
            sb_state.edit.text().to_owned()
        } else {
            ti_desc.placeholder.clone()
        };
        let input_glyphs = text_ctx.shape_line(
            &display_str,
            text_r,
            ti_desc.font_size,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        let caret_x = if sb_state.edit.text().is_empty() || sb_state.edit.cursor() == 0 {
            text_r.origin.x
        } else {
            let cursor_byte = sb_state.edit.cursor().min(sb_state.edit.text().len());
            let char_idx = sb_state
                .edit
                .text()
                .get(..cursor_byte)
                .unwrap_or("")
                .chars()
                .count();
            input_glyphs
                .get(char_idx.saturating_sub(1))
                .or_else(|| input_glyphs.last())
                .map_or(text_r.origin.x, |g| g.rect.max().x.max(text_r.origin.x))
        };
        let sb_visual = SearchBoxVisual {
            text_visual: TextInputVisual {
                caret: Rect::new(
                    caret_x,
                    ti_desc.rect.origin.y + 6.0,
                    1.5,
                    (ti_desc.rect.height() - 12.0).max(1.0),
                ),
                caret_visible: sb_state.focused
                    && !sb_desc.disabled
                    && sb_state.edit.selection().is_none()
                    && (sb_state.edit.preedit().is_some() || text_ctx.caret_blink_visible),
                ..TextInputVisual::default()
            },
            input_glyphs: &input_glyphs,
            ghost_glyphs: &[],
            shortcut_glyphs: &[],
            validation_glyphs: &[],
            row_colored_glyphs: &[],
            row_decorations: &[],
        };
        let sb_control = ControlState {
            focused: sb_state.focused,
            ..ControlState::default()
        };
        let sb_out = emit_search_box_with_shaper(
            search_node,
            &sb_desc,
            &mut sb_state,
            sb_control,
            geom.popup_rect,
            &sb_visual,
            |text, pos, font_size| {
                text_ctx.shape_line(
                    text,
                    Rect::new(pos.x, pos.y, 160.0, font_size + 4.0),
                    font_size,
                    400,
                    AlignX::Left,
                    AlignY::Top,
                )
            },
        );
        overlay.append_child_output(search_node, sb_out);

        let row_h = TAB_ACTIONS_RESULT_ROW_HEIGHT;
        let window =
            FixedRowVirtualWindow::new(geom.list_viewport, row_h, rows.len(), self.state.scroll_y);
        let scroll_node = tab_actions_flyout_scroll_node(self.base_key);
        window.register_popup_ephemeral_scroll(scroll_node, geom.popup_rect, &mut out);
        let highlighted = self.state.effective_highlighted_row(&rows);

        if rows.is_empty() {
            let empty_rect = Rect::new(
                geom.list_viewport.origin.x + 8.0,
                geom.list_viewport.origin.y,
                (geom.list_viewport.width() - 16.0).max(20.0),
                row_h,
            );
            let shaped = text_ctx.shape_line_ellipsized(
                localized_empty_tabs_label(locale),
                empty_rect,
                12.0,
                400,
                AlignX::Left,
                AlignY::Middle,
            );
            glyphs(
                &shaped,
                Token::TEXT_SECONDARY,
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
        } else {
            let list_clip_idx = window.push_viewport_clip(&mut overlay);
            let list_prim_start = overlay.primitives.len();
            let list_icon_start = overlay.icons.len();
            for (offset, row) in rows[window.visible_range()].iter().enumerate() {
                let idx = window.first_visible + offset;
                let row_rect = window.row_rect(idx);
                if !window.is_row_visible(row_rect) {
                    continue;
                }

                let row_key = tab_actions_flyout_item_node(self.base_key, idx);
                match &row.kind {
                    TabFlyoutRowKind::SectionHeader {
                        section,
                        title: header_title,
                        collapsed,
                    } => {
                        let section_key = tab_actions_flyout_section_node(self.base_key, *section);
                        let is_highlighted = highlighted == Some(idx);
                        let fill = if is_highlighted {
                            Token::NAV_SELECTED
                        } else {
                            Token::NONE
                        };
                        overlay.primitives.push(surface(row_rect, 4.0, fill, 1));
                        push_selection_indicator(
                            &mut overlay.primitives,
                            row_rect,
                            SelectionIndicatorState::new(is_highlighted, false, false, false),
                            2,
                        );
                        let chevron_rect = Rect::new(
                            (row_rect.max().x - 24.0).max(row_rect.origin.x + 8.0),
                            row_rect.origin.y + (row_rect.height() - 12.0) * 0.5,
                            12.0,
                            12.0,
                        );
                        let header_rect = Rect::new(
                            row_rect.origin.x + 10.0,
                            row_rect.origin.y,
                            (chevron_rect.origin.x - row_rect.origin.x - 14.0).max(20.0),
                            row_rect.height(),
                        );
                        let shaped = text_ctx.shape_line_ellipsized(
                            header_title,
                            header_rect,
                            11.0,
                            600,
                            AlignX::Left,
                            AlignY::Middle,
                        );
                        glyphs(
                            &shaped,
                            Token::TEXT_SECONDARY,
                            2,
                            &mut overlay.primitives,
                            &mut overlay.payloads,
                        );
                        let chevron_icon = if *collapsed {
                            FluentIcon::ChevronDown
                        } else {
                            FluentIcon::ChevronUp
                        };
                        overlay.icons.push(IconDrawCommand::centered(
                            IconSource::fluent(chevron_icon),
                            chevron_rect,
                            12.0,
                            IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(2),
                        ));
                        overlay.hits.push(
                            HitRegion::new(section_key, HitLayer::TransientPopup, 3, row_rect)
                                .with_cursor(CursorKind::Pointer),
                        );
                        overlay.push_focus_node(unbound_input::FocusNode::new(
                            unbound_input::FocusId::new(section_key),
                        ));
                        overlay.a11y.push((
                            section_key,
                            A11yNode::new(Role::Button, header_title.clone(), row_rect).clickable(),
                        ));
                    }
                    TabFlyoutRowKind::OpenTab(entry) => {
                        let close_node = (!entry.pinned)
                            .then(|| tab_actions_flyout_item_close_node(self.base_key, idx));
                        emit_result_row(
                            row_key,
                            row_rect,
                            row,
                            highlighted == Some(idx),
                            highlighted.is_some(),
                            entry.color_group.as_ref().map(|cg| cg.rgba),
                            entry.active,
                            None,
                            close_node,
                            text_ctx,
                            &mut overlay,
                        );
                    }
                    TabFlyoutRowKind::RecentlyClosed(_) => {
                        emit_result_row(
                            row_key,
                            row_rect,
                            row,
                            highlighted == Some(idx),
                            highlighted.is_some(),
                            None,
                            false,
                            Some(FluentIcon::Undo),
                            None,
                            text_ctx,
                            &mut overlay,
                        );
                    }
                    TabFlyoutRowKind::ExternalSpaceTab(entry) => {
                        emit_result_row(
                            row_key,
                            row_rect,
                            row,
                            highlighted == Some(idx),
                            highlighted.is_some(),
                            entry.accent_rgba,
                            false,
                            Some(FluentIcon::Layers),
                            None,
                            text_ctx,
                            &mut overlay,
                        );
                    }
                }
            }
            window.apply_viewport_clip(&mut overlay, list_prim_start, list_clip_idx);
            if let Some(icon_slice) = overlay.icons.get_mut(list_icon_start..) {
                for cmd in icon_slice {
                    if cmd.clip_idx == unbound_gpu::CLIP_NONE {
                        cmd.clip_idx = list_clip_idx;
                    }
                }
            }
        }

        out.overlays.push(overlay);
        out
    }
}

#[must_use]
fn tab_actions_flyout_style() -> AnchoredFlyoutStyle {
    AnchoredFlyoutStyle::default()
        .with_padding_preset(OverlayPaddingPreset::Compact)
        .with_elevation(OverlayElevationTier::Flyout)
}

#[allow(clippy::too_many_arguments)]
fn emit_result_row(
    row_key: u64,
    row_rect: Rect,
    row: &TabFlyoutRow,
    is_highlighted: bool,
    has_highlight: bool,
    dot_rgba: Option<[u8; 4]>,
    is_active: bool,
    leading_icon: Option<FluentIcon>,
    close_node: Option<u64>,
    text_ctx: &mut TextCtx<'_>,
    overlay: &mut OverlaySurface,
) {
    let show_indicator = is_highlighted || (!has_highlight && is_active);
    let fill = if show_indicator {
        Token::NAV_SELECTED
    } else if is_active {
        Token::CONTROL_FILL
    } else {
        Token::NONE
    };
    overlay.primitives.push(surface(row_rect, 4.0, fill, 1));
    push_selection_indicator(
        &mut overlay.primitives,
        row_rect,
        SelectionIndicatorState::new(show_indicator, false, false, false),
        2,
    );

    let mut text_left = row_rect.origin.x + 10.0;
    if let Some(rgba) = dot_rgba {
        let dot_rect = Rect::new(
            text_left,
            row_rect.origin.y + (row_rect.height() - 8.0) * 0.5,
            8.0,
            8.0,
        );
        overlay
            .primitives
            .push(rgba_dot(dot_rect, 4.0, rgba, 2, 1.0));
        text_left += 14.0;
    } else if let Some(icon) = leading_icon {
        let icon_rect = Rect::new(
            text_left,
            row_rect.origin.y + (row_rect.height() - 14.0) * 0.5,
            14.0,
            14.0,
        );
        overlay.icons.push(IconDrawCommand::centered(
            IconSource::fluent(icon),
            icon_rect,
            14.0,
            IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(2),
        ));
        text_left += 20.0;
    }

    let close_reserve = if close_node.is_some() { 28.0 } else { 8.0 };
    let sub_width = row
        .subtitle
        .as_deref()
        .map(|sub| text_ctx.measure_line(sub, 11.0, 400).x.clamp(40.0, 140.0))
        .unwrap_or(0.0);
    let sub_reserve = if sub_width > 0.0 {
        sub_width + 8.0 + close_reserve
    } else {
        close_reserve
    };
    let title_rect = Rect::new(
        text_left,
        row_rect.origin.y,
        (row_rect.max().x - text_left - sub_reserve).max(32.0),
        row_rect.height(),
    );
    let base_style = TextStyle::sized(13.0);
    let spans: Vec<TextSpan> = build_highlight_spans(
        &row.title,
        &row.title_char_ranges,
        base_style.clone(),
        Token::TEXT_PRIMARY,
        Token::PRIMARY,
        Some(Token::PRIMARY_SOFT),
    );
    let rich_desc = RichTextLineDesc::new(title_rect, row.title.clone(), spans)
        .with_base_style(base_style)
        .with_z(2);
    let (colored_quads, decorations) = text_ctx.shape_rich_line(&rich_desc);
    for deco in decorations {
        overlay
            .primitives
            .push(surface_colored(deco.rect, 2.0, deco.color, 2));
    }
    for ColoredGlyphQuad {
        quad,
        color,
        opacity,
    } in colored_quads
    {
        glyphs_colored(
            core::slice::from_ref(&quad),
            color,
            opacity,
            3,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    }

    if let Some(sub) = row.subtitle.as_deref() {
        let sub_right = row_rect.max().x - close_reserve;
        let sub_rect = Rect::new(
            (sub_right - sub_width).max(title_rect.max().x + 4.0),
            row_rect.origin.y,
            sub_width,
            row_rect.height(),
        );
        let shaped_sub =
            text_ctx.shape_line_ellipsized(sub, sub_rect, 11.0, 400, AlignX::Right, AlignY::Middle);
        glyphs(
            &shaped_sub,
            Token::TEXT_SECONDARY,
            2,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    }

    if let Some(close_key) = close_node {
        let close_size = 20.0;
        let close_rect = Rect::new(
            (row_rect.max().x - close_size - 4.0).max(row_rect.origin.x),
            row_rect.origin.y + (row_rect.height() - close_size) * 0.5,
            close_size,
            close_size,
        );
        overlay.icons.push(IconDrawCommand::centered(
            IconSource::fluent(FluentIcon::Close),
            close_rect,
            12.0,
            IconRenderOptions::new(Token::TEXT_SECONDARY).with_z(3),
        ));
        overlay.hits.push(
            HitRegion::new(close_key, HitLayer::TransientPopup, 4, close_rect)
                .with_cursor(CursorKind::Pointer),
        );
        overlay.a11y.push((
            close_key,
            A11yNode::new(Role::Button, format!("Close {}", row.title), close_rect).clickable(),
        ));
    }

    overlay.hits.push(
        HitRegion::new(row_key, HitLayer::TransientPopup, 3, row_rect)
            .with_cursor(CursorKind::Pointer),
    );
    overlay.push_focus_node(unbound_input::FocusNode::new(unbound_input::FocusId::new(
        row_key,
    )));
    overlay.a11y.push((
        row_key,
        A11yNode::new(Role::ListItem, row.title.clone(), row_rect).clickable(),
    ));
}

fn rgba_dot(rect: Rect, radius: f32, rgba: [u8; 4], z: u16, opacity: f32) -> GpuPrimitiveInstance {
    let mut prim = instance(
        rect,
        [radius; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        z,
    );
    prim.fill_token_or_uv = pack_rgba8(rgba);
    prim.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::DIRECT_RGBA_FILL.bits(),
    );
    prim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, opacity);
    prim
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_input::TextInputEvent;
    use unbound_workspace::{ClosedTabCapturePolicy, ClosedTabPayload, ContentId, NodeId};

    fn sample_open_tabs() -> Vec<OpenTabFlyoutEntry> {
        vec![
            OpenTabFlyoutEntry {
                group_id: 1,
                slot_id: 10,
                content_id: 100,
                title: "Settings Overview".to_owned(),
                active: true,
                pinned: false,
                color_group: Some(WorkspaceTabColorGroupTag {
                    color_group_id: 7,
                    title: "Config".to_owned(),
                    rgba: [64, 156, 255, 255],
                    collapsed: false,
                }),
            },
            OpenTabFlyoutEntry {
                group_id: 1,
                slot_id: 11,
                content_id: 101,
                title: "系统设置".to_owned(), // lang-ok: pinyin test
                active: false,
                pinned: false,
                color_group: None,
            },
        ]
    }

    fn sample_closed_history() -> ClosedTabHistory {
        let mut hist = ClosedTabHistory::default();
        hist.push_single_tab(
            ClosedTabPayload {
                content_id: ContentId::new(201),
                title: "Release Notes".to_owned(),
                icon_key: None,
                pinned: false,
                opaque_state: None,
                persistable: true,
            },
            unbound_workspace::RestoreAnchor {
                window_id: unbound_workspace::WindowId::new(1),
                group_id: NodeId::new(1),
                tab_index: 0,
            },
            ClosedTabCapturePolicy::normal(),
            1_000,
        );
        hist.push_single_tab(
            ClosedTabPayload {
                content_id: ContentId::new(202),
                title: "调试控制台".to_owned(), // lang-ok: pinyin test
                icon_key: None,
                pinned: false,
                opaque_state: None,
                persistable: true,
            },
            unbound_workspace::RestoreAnchor {
                window_id: unbound_workspace::WindowId::new(1),
                group_id: NodeId::new(1),
                tab_index: 1,
            },
            ClosedTabCapturePolicy::normal(),
            2_000,
        );
        hist
    }

    fn sample_external_tabs() -> Vec<ExternalSpaceTabEntry> {
        vec![ExternalSpaceTabEntry {
            space_id: "space-alpha".to_owned(),
            space_name: "Alpha Project".to_owned(),
            tab_id: "tab-99".to_owned(),
            title: "Architecture Spec".to_owned(),
            subtitle: Some("ADR-0070".to_owned()),
            keywords: Some("design".to_owned()),
            accent_rgba: Some([120, 200, 120, 255]),
        }]
    }

    #[test]
    fn resolves_grouped_sections_and_filters_with_pinyin_and_highlight_spans() {
        let mut state = TabActionsFlyoutState::new();
        state.open_and_focus();
        let open = sample_open_tabs();
        let hist = sample_closed_history();
        let closed = collect_recently_closed_entries(&hist, 12);
        let external = sample_external_tabs();

        let all_rows = state.resolve_rows(&open, &closed, &external);
        let headers: Vec<&str> = all_rows
            .iter()
            .filter_map(|r| match &r.kind {
                TabFlyoutRowKind::SectionHeader { title, .. } => Some(title.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            headers,
            vec!["Open tabs", "Recently closed", "Other workspaces"]
        );

        state.reduce_search(
            Rect::new(0.0, 0.0, 280.0, 32.0),
            &SearchBoxEvent::Text(TextInputEvent::Insert("xtsz".to_owned())),
        );
        let py_rows = state.resolve_rows(&open, &closed, &external);
        let open_hit = py_rows
            .iter()
            .find(|r| matches!(r.kind, TabFlyoutRowKind::OpenTab(_)))
            .expect("pinyin xtsz should match 系统设置"); // lang-ok: pinyin test
        assert_eq!(open_hit.title, "系统设置"); // lang-ok: pinyin test
        assert!(!open_hit.title_char_ranges.is_empty());

        state.search.edit.set_text("spec");
        let ext_rows = state.resolve_rows(&open, &closed, &external);
        assert!(
            ext_rows
                .iter()
                .any(|r| matches!(r.kind, TabFlyoutRowKind::ExternalSpaceTab(_)))
        );
    }

    #[test]
    fn four_stage_escape_cancels_ime_clears_query_closes_dropdown_then_blurs_flyout() {
        let mut state = TabActionsFlyoutState::new();
        state.open_and_focus();
        let search_rect = Rect::new(0.0, 0.0, 280.0, 32.0);

        state.reduce_search(
            search_rect,
            &SearchBoxEvent::Text(TextInputEvent::Insert("abc".to_owned())),
        );
        state.reduce_search(
            search_rect,
            &SearchBoxEvent::Text(TextInputEvent::ImePreedit {
                text: "ni".to_owned(),
                cursor: Some(2),
            }),
        );
        assert!(state.search.is_composing());

        assert_eq!(state.handle_escape(), Some(SearchBoxEscapeStage::ImeCancel));
        assert!(!state.search.is_composing());
        assert_eq!(state.search.query(), "abc");
        assert!(state.open);

        assert_eq!(
            state.handle_escape(),
            Some(SearchBoxEscapeStage::QueryCleared)
        );
        assert!(state.search.query().is_empty());
        assert!(state.open);

        assert_eq!(
            state.handle_escape(),
            Some(SearchBoxEscapeStage::DropdownClosed)
        );
        assert!(!state.search.open);
        assert!(state.open);

        assert_eq!(state.handle_escape(), Some(SearchBoxEscapeStage::Blurred));
        assert!(!state.open);
    }

    #[test]
    fn organize_tabs_action_visibility_follows_can_organize_tabs() {
        let hidden_widget = TabActionsFlyoutWidget {
            base_key: 1,
            anchor_rect: Rect::new(0.0, 0.0, 32.0, 32.0),
            viewport: Rect::new(0.0, 0.0, 1024.0, 768.0),
            vertical_tabs: false,
            can_organize_tabs: false,
            state: TabActionsFlyoutState::new(),
            open_tabs: Vec::new(),
            recently_closed: Vec::new(),
            external_space_tabs: Vec::new(),
        };
        let geom_hidden = hidden_widget.compute_geometry(0);
        assert!(
            !geom_hidden
                .action_rects
                .iter()
                .any(|(a, _)| *a == TabActionsTopAction::OrganizeTabs)
        );

        let shown_widget = TabActionsFlyoutWidget {
            can_organize_tabs: true,
            ..hidden_widget
        };
        let geom_shown = shown_widget.compute_geometry(0);
        assert!(
            geom_shown
                .action_rects
                .iter()
                .any(|(a, _)| *a == TabActionsTopAction::OrganizeTabs)
        );
    }

    #[test]
    fn flyout_uses_surface_chrome_overlay_and_responds_to_surface_style() {
        use crate::SceneCollector;
        use crate::surface_chrome::{SurfaceContext, SurfaceRole, SurfaceStyle};
        use unbound_theme::ThemeKind;

        let mut state = TabActionsFlyoutState::new();
        state.open_and_focus();
        let widget = TabActionsFlyoutWidget {
            base_key: 0x3000,
            anchor_rect: Rect::new(8.0, 8.0, 32.0, 32.0),
            viewport: Rect::new(0.0, 0.0, 1280.0, 800.0),
            vertical_tabs: false,
            can_organize_tabs: true,
            state,
            open_tabs: Vec::new(),
            recently_closed: Vec::new(),
            external_space_tabs: Vec::new(),
        };
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut tctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = widget.emit_laid_out(
            0x3000,
            widget.viewport,
            ControlState::default(),
            &(),
            &mut tctx,
        );
        assert_eq!(out.overlays.len(), 1);
        let ov = &out.overlays[0];
        assert!(ov.backdrop.is_none(), "no standalone BackdropRequest");
        let chrome = ov
            .surface_chrome
            .expect("TabActionsFlyout must emit SurfaceChrome::overlay");
        assert_eq!(chrome.role, SurfaceRole::Overlay);

        let mut acrylic = SceneCollector::default();
        acrylic.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            supports_backdrop: true,
            ..SurfaceContext::default()
        });
        acrylic.push(0x3000, out.clone());
        assert_eq!(acrylic.backdrops.len(), 1);
        assert!(acrylic.primitives[0].opacity() < 1.0);

        let mut flat = SceneCollector::default();
        flat.set_surface_context(SurfaceContext {
            theme: ThemeKind::Dark,
            style: SurfaceStyle::Flat,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        flat.push(0x3000, out.clone());
        assert!(flat.backdrops.is_empty());
        assert_eq!(flat.primitives[0].opacity(), 1.0);
        assert_eq!(flat.primitives[0].shadow_blur, 0);

        let mut hc = SceneCollector::default();
        hc.set_surface_context(SurfaceContext {
            theme: ThemeKind::HighContrast,
            style: SurfaceStyle::Acrylic,
            system_transparency_enabled: true,
            ..SurfaceContext::default()
        });
        hc.push(0x3000, out);
        assert!(hc.backdrops.is_empty());
        assert_eq!(hc.primitives[0].opacity(), 1.0);
    }

    #[test]
    fn result_rows_emit_selection_indicator_for_active_and_highlighted_with_10px_text_inset() {
        let mut state = TabActionsFlyoutState::new();
        state.open_and_focus();
        let open_tabs = vec![
            OpenTabFlyoutEntry {
                group_id: 1,
                slot_id: 10,
                content_id: 100,
                title: "Active Tab".to_owned(),
                active: true,
                pinned: false,
                color_group: Some(WorkspaceTabColorGroupTag {
                    color_group_id: 1,
                    title: "Work".to_owned(),
                    rgba: [64, 156, 255, 255],
                    collapsed: false,
                }),
            },
            OpenTabFlyoutEntry {
                group_id: 1,
                slot_id: 11,
                content_id: 101,
                title: "Highlighted Tab".to_owned(),
                active: false,
                pinned: false,
                color_group: None,
            },
            OpenTabFlyoutEntry {
                group_id: 1,
                slot_id: 12,
                content_id: 102,
                title: "Idle Tab".to_owned(),
                active: false,
                pinned: false,
                color_group: None,
            },
        ];
        let mut widget = TabActionsFlyoutWidget {
            base_key: 0x3100,
            anchor_rect: Rect::new(8.0, 8.0, 32.0, 32.0),
            viewport: Rect::new(0.0, 0.0, 1280.0, 800.0),
            vertical_tabs: false,
            can_organize_tabs: false,
            state,
            open_tabs,
            recently_closed: Vec::new(),
            external_space_tabs: Vec::new(),
        };
        let rows = widget.state.resolve_rows(
            &widget.open_tabs,
            &widget.recently_closed,
            &widget.external_space_tabs,
        );
        widget.state.highlighted_row = Some(2);
        assert_eq!(widget.state.effective_highlighted_row(&rows), Some(2));

        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut tctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = widget.emit_laid_out(
            0x3100,
            widget.viewport,
            ControlState::default(),
            &(),
            &mut tctx,
        );
        let ov = &out.overlays[0];
        let indicators: Vec<_> = ov
            .primitives
            .iter()
            .filter(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && (p.size[0] - 3.0).abs() < 0.01
                    && (p.size[1] - 16.0).abs() < 0.01
                    && p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
            })
            .collect();
        assert_eq!(indicators.len(), 4);
        let visible_count = indicators
            .iter()
            .filter(|p| (p.opacity() - 1.0).abs() < 0.01)
            .count();
        let hidden_count = indicators.iter().filter(|p| p.opacity() == 0.0).count();
        assert_eq!(visible_count, 1);
        assert_eq!(hidden_count, 3);

        widget.state.highlighted_row = Some(1);
        let out_on_active = widget.emit_laid_out(
            0x3100,
            widget.viewport,
            ControlState::default(),
            &(),
            &mut tctx,
        );
        assert_eq!(
            out_on_active.overlays[0].primitives.len(),
            ov.primitives.len(),
            "moving highlight across active and non-active rows must keep primitive count constant"
        );

        let indicator_right_x = indicators[0].local_pos[0] + indicators[0].size[0];
        let leading_dot = ov
            .primitives
            .iter()
            .find(|p| {
                p.prim_type() == PrimType::RoundedRect
                    && (p.size[0] - 8.0).abs() < 0.01
                    && (p.size[1] - 8.0).abs() < 0.01
            })
            .expect("active tab with color group must emit 8x8 color dot at text_left");
        assert!(
            (leading_dot.local_pos[0] - (indicator_right_x + 5.0)).abs() < 0.01,
            "text_left (x={}) must sit 5px right of indicator right edge ({indicator_right_x})",
            leading_dot.local_pos[0]
        );
    }

    #[test]
    fn anchored_open_shows_full_panel_even_when_query_is_empty() {
        let mut state = TabActionsFlyoutState::new();
        let anchor = Rect::new(8.0, 10.0, 28.0, 28.0);
        state.open_tab_list_anchored(anchor, 42);
        assert!(state.open);
        assert_eq!(state.anchor_override, Some(anchor));
        assert_eq!(state.tab_list_group_id, Some(42));

        let open = sample_open_tabs();
        let hist = sample_closed_history();
        let closed = collect_recently_closed_entries(&hist, 8);
        let external = sample_external_tabs();

        let rows = state.resolve_rows_with_now(&open, &closed, &external, 10_000);
        let headers: Vec<&str> = rows
            .iter()
            .filter_map(|r| match &r.kind {
                TabFlyoutRowKind::SectionHeader { title, .. } => Some(title.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            headers,
            vec!["Open tabs", "Recently closed", "Other workspaces"]
        );

        let widget = TabActionsFlyoutWidget {
            base_key: 0x3200,
            anchor_rect: anchor,
            viewport: Rect::new(0.0, 0.0, 1280.0, 800.0),
            vertical_tabs: false,
            can_organize_tabs: true,
            state,
            open_tabs: open,
            recently_closed: closed,
            external_space_tabs: external,
        };
        let geom = widget.compute_geometry(rows.len());
        assert_eq!(geom.action_rects.len(), 4);
        assert!(geom.divider_rect.size.y > 0.0);
    }

    #[test]
    fn collapsible_sections_toggle_in_memory_and_temp_expand_on_query() {
        let mut state = TabActionsFlyoutState::new();
        state.open_and_focus();
        assert!(!state.open_tabs_collapsed);
        assert!(!state.recently_closed_collapsed);
        assert!(!state.other_workspaces_collapsed);

        let open = sample_open_tabs();
        let hist = sample_closed_history();
        let closed = collect_recently_closed_entries(&hist, 8);
        let external = sample_external_tabs();

        state.toggle_section(TabFlyoutSection::OpenTabs);
        assert!(state.is_section_collapsed(TabFlyoutSection::OpenTabs));
        let collapsed_rows = state.resolve_rows_with_now(&open, &closed, &external, 10_000);
        assert!(
            !collapsed_rows
                .iter()
                .any(|r| matches!(r.kind, TabFlyoutRowKind::OpenTab(_))),
            "collapsed OpenTabs section must hide its child rows on empty query"
        );
        assert!(collapsed_rows.iter().any(|r| matches!(
            r.kind,
            TabFlyoutRowKind::SectionHeader {
                section: TabFlyoutSection::OpenTabs,
                collapsed: true,
                ..
            }
        )));

        state.close();
        state.open_and_focus();
        assert!(state.is_section_collapsed(TabFlyoutSection::OpenTabs));

        state.search.edit.set_text("Settings");
        assert!(state.is_section_effectively_expanded(TabFlyoutSection::OpenTabs));
        let query_rows = state.resolve_rows_with_now(&open, &closed, &external, 10_000);
        assert!(
            query_rows
                .iter()
                .any(|r| matches!(r.kind, TabFlyoutRowKind::OpenTab(_)))
        );
        assert!(state.is_section_collapsed(TabFlyoutSection::OpenTabs));

        state.search.edit.set_text("");
        let widget = TabActionsFlyoutWidget {
            base_key: 0x3300,
            anchor_rect: Rect::new(8.0, 8.0, 28.0, 28.0),
            viewport: Rect::new(0.0, 0.0, 1280.0, 800.0),
            vertical_tabs: false,
            can_organize_tabs: false,
            state,
            open_tabs: open,
            recently_closed: closed,
            external_space_tabs: external,
        };
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut tctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = widget.emit_laid_out(
            0x3300,
            widget.viewport,
            ControlState::default(),
            &(),
            &mut tctx,
        );
        let ov = &out.overlays[0];
        let down_count = ov
            .icons
            .iter()
            .filter(|cmd| cmd.source == IconSource::fluent(FluentIcon::ChevronDown))
            .count();
        let up_count = ov
            .icons
            .iter()
            .filter(|cmd| cmd.source == IconSource::fluent(FluentIcon::ChevronUp))
            .count();
        assert_eq!(down_count, 1, "collapsed section must emit ChevronDown");
        assert_eq!(up_count, 2, "two expanded sections must emit ChevronUp");
        assert_eq!(
            resolve_tab_actions_flyout_section_node(
                0x3300,
                tab_actions_flyout_section_node(0x3300, TabFlyoutSection::OpenTabs)
            ),
            Some(TabFlyoutSection::OpenTabs)
        );
    }

    #[test]
    fn resolves_tab_search_shortcut_dynamically_from_registry() {
        let registry = CommandRegistry::with_builtin_defaults();
        let overrides = KeymapOverrides::new();
        let dialect = KeyDisplayDialect::host_default();
        let expected = registry
            .display_spec_for(&CommandId::new(builtin_commands::TAB_SEARCH), &overrides)
            .map(|spec| spec.plain_text(dialect));
        assert!(expected.is_some());
        assert_eq!(
            resolve_tab_search_shortcut_label(&registry, &overrides, dialect),
            expected
        );
    }

    #[test]
    fn inline_close_button_emitted_only_for_unpinned_open_tabs() {
        let mut state = TabActionsFlyoutState::new();
        state.open_and_focus();
        let open_tabs = vec![
            OpenTabFlyoutEntry {
                group_id: 1,
                slot_id: 1,
                content_id: 1,
                title: "Pinned Home".to_owned(),
                active: true,
                pinned: true,
                color_group: None,
            },
            OpenTabFlyoutEntry {
                group_id: 1,
                slot_id: 2,
                content_id: 2,
                title: "Regular Tab".to_owned(),
                active: false,
                pinned: false,
                color_group: None,
            },
        ];
        let base_key = 0x3400;
        let widget = TabActionsFlyoutWidget {
            base_key,
            anchor_rect: Rect::new(8.0, 8.0, 28.0, 28.0),
            viewport: Rect::new(0.0, 0.0, 1280.0, 800.0),
            vertical_tabs: false,
            can_organize_tabs: false,
            state,
            open_tabs,
            recently_closed: Vec::new(),
            external_space_tabs: Vec::new(),
        };
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut tctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let out = widget.emit_laid_out(
            base_key,
            widget.viewport,
            ControlState::default(),
            &(),
            &mut tctx,
        );
        let ov = &out.overlays[0];
        let pinned_close_key = tab_actions_flyout_item_close_node(base_key, 1);
        let regular_close_key = tab_actions_flyout_item_close_node(base_key, 2);
        assert!(
            !ov.hits.iter().any(|h| h.node == pinned_close_key),
            "pinned tab row must not expose inline close hit region"
        );
        assert!(
            ov.hits.iter().any(|h| h.node == regular_close_key),
            "non-pinned open tab row must expose inline close hit region"
        );
        assert_eq!(
            resolve_tab_actions_flyout_item_close_index(base_key, regular_close_key, 3),
            Some(2)
        );
    }

    #[test]
    fn formats_relative_closed_time_and_composes_subtitle_deterministically() {
        let now = 10 * 24 * 60 * 60 * 1_000_u64;
        assert_eq!(format_relative_closed_time(0, now), "");
        assert_eq!(format_relative_closed_time(now, now), "Just now");
        assert_eq!(format_relative_closed_time(now - 30_000, now), "Just now");
        assert_eq!(format_relative_closed_time(now - 5 * 60_000, now), "5m ago");
        assert_eq!(
            format_relative_closed_time(now - 3 * 60 * 60_000, now),
            "3h ago"
        );
        assert_eq!(
            format_relative_closed_time(now - 26 * 60 * 60_000, now),
            "Yesterday"
        );
        assert_eq!(
            format_relative_closed_time(now - 4 * 24 * 60 * 60_000, now),
            "4d ago"
        );
        assert_eq!(
            format_recently_closed_subtitle(Some("Pinned"), now - 12 * 60_000, now),
            "Pinned · 12m ago"
        );
        assert_eq!(
            format_recently_closed_subtitle(Some("Pinned"), 0, now),
            "Pinned"
        );
        assert_eq!(format_recently_closed_subtitle(None, 0, now), "");
        assert_eq!(
            format_recently_closed_subtitle(None, now - 2 * 60 * 60_000, now),
            "2h ago"
        );

        let mut state = TabActionsFlyoutState::new();
        state.open_and_focus();
        let closed = vec![
            RecentlyClosedFlyoutEntry {
                entry_id: 9,
                batch_index: None,
                title: "Docs".to_owned(),
                subtitle: Some("Pinned".to_owned()),
                closed_at_epoch_ms: now - 7 * 60_000,
            },
            RecentlyClosedFlyoutEntry {
                entry_id: 10,
                batch_index: None,
                title: "Missing Ts".to_owned(),
                subtitle: None,
                closed_at_epoch_ms: 0,
            },
            RecentlyClosedFlyoutEntry {
                entry_id: 11,
                batch_index: None,
                title: "Pinned Missing Ts".to_owned(),
                subtitle: Some("Pinned".to_owned()),
                closed_at_epoch_ms: 0,
            },
        ];
        let rows = state.resolve_rows_with_now(&[], &closed, &[], now);
        let closed_rows: Vec<&TabFlyoutRow> = rows
            .iter()
            .filter(|r| matches!(r.kind, TabFlyoutRowKind::RecentlyClosed(_)))
            .collect();
        assert_eq!(closed_rows.len(), 3);
        assert_eq!(closed_rows[0].subtitle.as_deref(), Some("Pinned · 7m ago"));
        assert_eq!(closed_rows[1].subtitle, None);
        assert_eq!(closed_rows[2].subtitle.as_deref(), Some("Pinned"));
    }

    #[test]
    fn keyboard_navigation_covers_section_headers_and_activates_correctly() {
        let mut state = TabActionsFlyoutState::new();
        state.open_and_focus();
        let open = sample_open_tabs();
        let rows = state.resolve_rows_with_now(&open, &[], &[], 10_000);
        assert_eq!(rows.len(), 3);
        assert_eq!(state.highlighted_row, None);
        assert_eq!(state.effective_highlighted_row(&rows), Some(1));

        assert_eq!(state.handle_row_activation_key(&rows, true), None);
        assert!(!state.is_section_collapsed(TabFlyoutSection::OpenTabs));

        assert_eq!(
            state.handle_row_activation_key(&rows, false),
            Some(TabFlyoutKeyActivation::ActivateRow(1))
        );
        assert!(!state.is_section_collapsed(TabFlyoutSection::OpenTabs));

        state.move_highlight(&rows, 1);
        assert_eq!(state.highlighted_row, Some(0));

        assert_eq!(
            state.handle_row_activation_key(&rows, true),
            Some(TabFlyoutKeyActivation::ToggledSection(
                TabFlyoutSection::OpenTabs
            ))
        );
        assert!(state.is_section_collapsed(TabFlyoutSection::OpenTabs));

        let collapsed_rows = state.resolve_rows_with_now(&open, &[], &[], 10_000);
        assert_eq!(collapsed_rows.len(), 1);
        state.highlighted_row = None;
        assert_eq!(state.effective_highlighted_row(&collapsed_rows), Some(0));
        assert_eq!(state.handle_row_activation_key(&collapsed_rows, true), None);
        assert!(state.is_section_collapsed(TabFlyoutSection::OpenTabs));

        state.highlighted_row = Some(0);
        assert_eq!(
            state.handle_row_activation_key(&rows, false),
            Some(TabFlyoutKeyActivation::ToggledSection(
                TabFlyoutSection::OpenTabs
            ))
        );
        assert!(!state.is_section_collapsed(TabFlyoutSection::OpenTabs));

        state.move_highlight(&rows, 1);
        assert_eq!(state.highlighted_row, Some(1));
        assert_eq!(state.handle_row_activation_key(&rows, true), None);
        assert_eq!(
            state.handle_row_activation_key(&rows, false),
            Some(TabFlyoutKeyActivation::ActivateRow(1))
        );
    }

    #[test]
    fn tab_actions_flyout_localizes_actions_and_sections_for_zh_and_en() {
        use crate::Locale;
        assert_eq!(
            localized_top_action_label(
                TabActionsTopAction::ToggleVerticalTabs,
                false,
                false,
                Locale::ZhCn
            ),
            "开启垂直标签页" // lang-ok: localized zh UI copy
        );
        assert_eq!(
            localized_top_action_label(
                TabActionsTopAction::ToggleVerticalTabs,
                true,
                false,
                Locale::ZhCn
            ),
            "关闭垂直标签页" // lang-ok: localized zh UI copy
        );
        assert_eq!(
            localized_top_action_label(
                TabActionsTopAction::ToggleHoverPreview,
                false,
                false,
                Locale::ZhCn
            ),
            "关闭标签页悬停预览" // lang-ok: localized zh UI copy
        );
        assert_eq!(
            localized_top_action_label(
                TabActionsTopAction::ToggleHoverPreview,
                false,
                true,
                Locale::ZhCn
            ),
            "开启标签页悬停预览" // lang-ok: localized zh UI copy
        );
        assert_eq!(
            TabFlyoutSection::OpenTabs.localized_title(Locale::ZhCn),
            "打开的标签页" // lang-ok: localized zh UI copy
        );
        assert_eq!(
            TabFlyoutSection::OpenTabs.localized_title(Locale::EnUs),
            "Open tabs"
        );
        assert_eq!(localized_search_placeholder(Locale::ZhCn), "搜索标签页"); // lang-ok: localized zh UI copy
        assert_eq!(localized_empty_tabs_label(Locale::ZhCn), "无匹配标签页"); // lang-ok: localized zh UI copy
    }

    #[test]
    fn tab_actions_flyout_localizes_all_seven_locales_without_raw_key_leak() {
        use crate::Locale;

        assert_eq!(Locale::ALL.len(), 7);
        for locale in Locale::ALL {
            let texts = [
                TabFlyoutSection::OpenTabs.localized_title(locale),
                TabFlyoutSection::RecentlyClosed.localized_title(locale),
                TabFlyoutSection::OtherWorkspaces.localized_title(locale),
                localized_top_action_label(
                    TabActionsTopAction::ToggleVerticalTabs,
                    false,
                    false,
                    locale,
                ),
                localized_top_action_label(
                    TabActionsTopAction::ToggleVerticalTabs,
                    true,
                    false,
                    locale,
                ),
                localized_top_action_label(
                    TabActionsTopAction::ToggleHoverPreview,
                    false,
                    false,
                    locale,
                ),
                localized_top_action_label(
                    TabActionsTopAction::ToggleHoverPreview,
                    false,
                    true,
                    locale,
                ),
                localized_top_action_label(TabActionsTopAction::OrganizeTabs, false, false, locale),
                localized_top_action_label(
                    TabActionsTopAction::ManageWorkspaces,
                    false,
                    false,
                    locale,
                ),
                localized_search_placeholder(locale),
                localized_empty_tabs_label(locale),
            ];
            for text in texts {
                assert!(!text.trim().is_empty(), "empty text for {locale:?}");
                assert!(
                    !text.contains("section_") && !text.contains("turn_") && !text.contains('{'),
                    "raw key/placeholder leaked for {locale:?}: {text}"
                );
            }
            if locale != Locale::EnUs {
                assert_ne!(
                    TabFlyoutSection::OpenTabs.localized_title(locale),
                    TabFlyoutSection::OpenTabs.localized_title(Locale::EnUs),
                    "expected localized open_tabs for {locale:?}"
                );
                assert_ne!(
                    localized_search_placeholder(locale),
                    localized_search_placeholder(Locale::EnUs),
                    "expected localized search_placeholder for {locale:?}"
                );
            }
        }
    }
}
