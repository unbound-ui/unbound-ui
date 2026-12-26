use unbound_app::prelude::{NodeId, Rect};
use unbound_app::{CommandId, CommandRegistry, FocusId, KeymapOverrides, PlatformKey, ViewBuilder};
use unbound_i18n::{Locale, global_locale};
use unbound_widgets::{
    COMMAND_INPUT, COMMAND_PALETTE_EMPTY_PRIMARY_ACTION_ID,
    COMMAND_PALETTE_EMPTY_SECONDARY_ACTION_ID, Command, CommandPaletteDesc, CommandPaletteState,
    TextInputEvent, command_palette_empty_primary_node, command_palette_empty_secondary_node,
};

use crate::i18n::SurfaceStrings;

pub const DEFAULT_COMMAND_PALETTE_OVERLAY_KEY: u64 = 0x5542_4350_484F_5354;

pub const DEFAULT_COMMAND_PALETTE_WIDTH: f32 = 560.0;

pub const DEFAULT_COMMAND_PALETTE_ROW_HEIGHT: f32 = 32.0;

pub const DEFAULT_COMMAND_PALETTE_PAGE_ROWS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CommandPaletteHostConfig {
    pub overlay_key: u64,
    pub preferred_width: f32,
    pub row_height: f32,
    pub max_rows: usize,
    pub locale: Option<Locale>,
}

impl Default for CommandPaletteHostConfig {
    fn default() -> Self {
        Self {
            overlay_key: DEFAULT_COMMAND_PALETTE_OVERLAY_KEY,
            preferred_width: DEFAULT_COMMAND_PALETTE_WIDTH,
            row_height: DEFAULT_COMMAND_PALETTE_ROW_HEIGHT,
            max_rows: usize::MAX,
            locale: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandPaletteHostEvent {
    Opened,
    Closed {
        restore_focus: Option<FocusId>,
    },
    Executed {
        command_id: Option<CommandId>,
        id: u64,
        restore_focus: Option<FocusId>,
    },
    SelectionChanged {
        selected: usize,
        command_id: Option<CommandId>,
        id: u64,
    },
    QueryChanged {
        query: String,
    },
    OpenShortcutsRequested,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommandPaletteHost {
    state: CommandPaletteState,
    previous_focus: Option<FocusId>,
    config: CommandPaletteHostConfig,
    scroll_viewport: Option<Rect>,
}

impl CommandPaletteHost {
    #[must_use]
    pub fn new(commands: Vec<Command>) -> Self {
        Self {
            state: CommandPaletteState::new(commands),
            previous_focus: None,
            config: CommandPaletteHostConfig::default(),
            scroll_viewport: None,
        }
    }

    #[must_use]
    pub fn from_registry(registry: &CommandRegistry, overrides: &KeymapOverrides) -> Self {
        Self {
            state: CommandPaletteState::from_registry(registry, overrides),
            previous_focus: None,
            config: CommandPaletteHostConfig::default(),
            scroll_viewport: None,
        }
    }

    #[must_use]
    pub fn with_config(mut self, config: CommandPaletteHostConfig) -> Self {
        self.config = config;
        self
    }

    pub fn set_scroll_viewport(&mut self, viewport: Rect) {
        self.scroll_viewport = sanitize_viewport_rect(viewport);
    }

    #[must_use]
    pub const fn config(&self) -> &CommandPaletteHostConfig {
        &self.config
    }

    #[must_use]
    pub const fn state(&self) -> &CommandPaletteState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut CommandPaletteState {
        &mut self.state
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.state.open
    }

    #[must_use]
    pub const fn previous_focus(&self) -> Option<FocusId> {
        self.previous_focus
    }

    #[must_use]
    pub fn query(&self) -> &str {
        self.state.query()
    }

    #[must_use]
    pub const fn selected_index(&self) -> usize {
        self.state.selected
    }

    #[must_use]
    pub fn selected_command(&self) -> Option<&Command> {
        self.state.selected_command()
    }

    #[must_use]
    pub fn results(&self) -> Vec<usize> {
        self.state.results()
    }

    pub fn open(&mut self, previous_focus: Option<FocusId>) -> CommandPaletteHostEvent {
        if !self.state.open || self.previous_focus.is_none() {
            self.previous_focus = previous_focus;
        }
        self.state.open();
        CommandPaletteHostEvent::Opened
    }

    pub fn open_preserving_query(
        &mut self,
        previous_focus: Option<FocusId>,
    ) -> CommandPaletteHostEvent {
        if !self.state.open || self.previous_focus.is_none() {
            self.previous_focus = previous_focus;
        }
        self.state.open_preserving_query();
        self.sync_scroll_to_selected();
        CommandPaletteHostEvent::Opened
    }

    pub fn close(&mut self) -> Option<CommandPaletteHostEvent> {
        if !self.state.open {
            return None;
        }
        self.state.close();
        let restore_focus = self.previous_focus.take();
        Some(CommandPaletteHostEvent::Closed { restore_focus })
    }

    pub fn sync_shortcuts(&mut self, registry: &CommandRegistry, overrides: &KeymapOverrides) {
        self.state.sync_shortcuts(registry, overrides);
    }

    pub fn sync_from_registry(&mut self, registry: &CommandRegistry, overrides: &KeymapOverrides) {
        let refreshed = CommandPaletteState::from_registry(registry, overrides);
        self.state.commands = refreshed.commands;
        self.clamp_selection();
    }

    pub fn record_use(&mut self, id: u64) {
        self.state.record_use(id);
    }

    pub fn record_command_use(&mut self, command_id: &CommandId) -> bool {
        let matched_id = self
            .state
            .commands
            .iter()
            .find(|cmd| cmd.command_id.as_ref() == Some(command_id))
            .map(|cmd| cmd.id);
        if let Some(id) = matched_id {
            self.state.record_use(id);
            true
        } else {
            false
        }
    }

    #[must_use]
    pub fn recency(&self, id: u64) -> u32 {
        self.state.recency(id)
    }

    pub fn set_query(&mut self, query: impl Into<String>) -> CommandPaletteHostEvent {
        self.state.set_query(query);
        CommandPaletteHostEvent::QueryChanged {
            query: self.state.query().to_owned(),
        }
    }

    pub fn reduce_text(&mut self, event: TextInputEvent) -> Option<CommandPaletteHostEvent> {
        let outcome = self.state.reduce_text(event);
        outcome
            .changed
            .then(|| CommandPaletteHostEvent::QueryChanged {
                query: self.state.query().to_owned(),
            })
    }

    pub fn move_selection(&mut self, delta: isize) -> Option<CommandPaletteHostEvent> {
        if !self.state.open {
            return None;
        }
        if !self.state.move_selection(delta) {
            return None;
        }
        self.sync_scroll_to_selected();
        self.selected_event()
    }

    pub fn confirm_selected(&mut self) -> Option<CommandPaletteHostEvent> {
        if !self.state.open {
            return None;
        }
        let (id, command_id) = {
            let selected = self.state.selected_command()?;
            if !selected.enabled {
                return None;
            }
            (selected.id, selected.command_id.clone())
        };
        self.state.record_use(id);
        self.state.close();
        let restore_focus = self.previous_focus.take();
        Some(CommandPaletteHostEvent::Executed {
            command_id,
            id,
            restore_focus,
        })
    }

    pub fn handle_key(&mut self, key: &PlatformKey) -> Option<CommandPaletteHostEvent> {
        if !self.state.open {
            return None;
        }
        let PlatformKey::Named(name) = key else {
            return None;
        };
        if self.state.is_composing() && (name == "Enter" || name == "Escape") {
            return None;
        }
        match name.as_str() {
            "ArrowDown" => self.move_selection(1),
            "ArrowUp" => self.move_selection(-1),
            "PageDown" => {
                let len = self.state.results().len();
                if len == 0 {
                    None
                } else {
                    let step = self.page_rows_for_total(len);
                    self.select_absolute_with_len(self.state.selected.saturating_add(step), len)
                }
            }
            "PageUp" => {
                let len = self.state.results().len();
                if len == 0 {
                    None
                } else {
                    let step = self.page_rows_for_total(len);
                    self.select_absolute_with_len(self.state.selected.saturating_sub(step), len)
                }
            }
            "Home" => self.select_absolute(0),
            "End" => {
                let len = self.state.results().len();
                if len == 0 {
                    None
                } else {
                    self.select_absolute_with_len(len.saturating_sub(1), len)
                }
            }
            "Enter" => self.confirm_selected(),
            "Escape" => {
                if !self.state.query().is_empty() {
                    Some(self.set_query(""))
                } else {
                    self.close()
                }
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn localized_strings(&self) -> SurfaceStrings {
        let locale = self.config.locale.unwrap_or_else(global_locale);
        SurfaceStrings::for_locale(locale)
    }

    #[must_use]
    pub fn empty_state_label(&self) -> &'static str {
        self.localized_strings().command_palette_empty
    }

    #[must_use]
    pub fn section_recent_label(&self) -> &'static str {
        self.localized_strings().command_palette_section_recent
    }

    #[must_use]
    pub fn section_all_label(&self) -> &'static str {
        self.localized_strings().command_palette_section_all
    }

    #[must_use]
    pub fn open_shortcuts_label(&self) -> &'static str {
        self.localized_strings().command_palette_open_shortcuts
    }

    #[must_use]
    pub fn clear_filter_label(&self) -> &'static str {
        self.localized_strings().command_palette_clear_filter
    }

    #[must_use]
    pub fn disabled_hint_label(&self) -> &'static str {
        self.localized_strings().command_palette_disabled_hint
    }

    pub fn handle_empty_action(
        &mut self,
        node_or_action_id: u64,
    ) -> Option<CommandPaletteHostEvent> {
        if !self.state.open {
            return None;
        }
        let primary_node = command_palette_empty_primary_node(self.config.overlay_key);
        let secondary_node = command_palette_empty_secondary_node(self.config.overlay_key);
        if node_or_action_id == COMMAND_PALETTE_EMPTY_PRIMARY_ACTION_ID
            || node_or_action_id == primary_node
        {
            if !self.state.query().is_empty() {
                return Some(self.set_query(""));
            }
            return None;
        }
        if node_or_action_id == COMMAND_PALETTE_EMPTY_SECONDARY_ACTION_ID
            || node_or_action_id == secondary_node
        {
            return Some(CommandPaletteHostEvent::OpenShortcutsRequested);
        }
        None
    }

    #[must_use]
    pub fn count_label(&self) -> String {
        self.localized_strings()
            .fmt_command_palette_count(self.state.results().len())
    }

    #[must_use]
    pub fn partition_results(&self) -> (Vec<usize>, Vec<usize>) {
        let results = self.state.results();
        if !self.state.query().trim().is_empty() {
            return (Vec::new(), results);
        }
        let mut recent = Vec::new();
        let mut all = Vec::new();
        for idx in results {
            let is_recent = self
                .state
                .commands
                .get(idx)
                .is_some_and(|cmd| self.state.recency(cmd.id) > 0);
            if is_recent {
                recent.push(idx);
            } else {
                all.push(idx);
            }
        }
        (recent, all)
    }

    #[must_use]
    pub fn build_desc(&self) -> CommandPaletteDesc {
        let strings = self.localized_strings();
        let width = sanitize_preferred_width(self.config.preferred_width);
        let mut desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, width, 0.0));
        desc.placeholder = strings.command_palette_placeholder.to_owned();
        desc.empty_label = strings.command_palette_empty.to_owned();
        desc.row_height = sanitize_row_height(self.config.row_height);
        desc.max_rows = self.config.max_rows;
        desc = desc
            .with_group_headers(true)
            .with_group_labels(
                strings.command_palette_section_recent,
                strings.command_palette_section_all,
            )
            .with_empty_actions(
                strings.command_palette_clear_filter,
                strings.command_palette_open_shortcuts,
            )
            .with_disabled_fallback_reason(strings.command_palette_disabled_hint);
        desc
    }

    fn scroll_desc_for_total(&self, total: usize) -> CommandPaletteDesc {
        let width = sanitize_preferred_width(self.config.preferred_width);
        let row_h = sanitize_row_height(self.config.row_height);
        let mut desc = CommandPaletteDesc::new(Rect::new(0.0, 0.0, width, 0.0));
        desc.row_height = row_h;
        desc.max_rows = self.config.max_rows;
        if let Some(vp) = self.scroll_viewport {
            desc = desc.adaptive_in_viewport(total, vp);
        } else {
            let max_h = COMMAND_INPUT + DEFAULT_COMMAND_PALETTE_PAGE_ROWS as f32 * row_h;
            desc.rect = Rect::new(0.0, 0.0, width, max_h);
        }
        desc
    }

    fn page_rows_for_total(&self, total: usize) -> usize {
        let desc = self.scroll_desc_for_total(total);
        let row_h = sanitize_row_height(desc.row_height);
        let list_h = desc.list_rect().size.y;
        if !list_h.is_finite() || list_h <= 0.0 {
            DEFAULT_COMMAND_PALETTE_PAGE_ROWS
        } else {
            let rows = (list_h / row_h).floor();
            if rows.is_finite() && rows >= 1.0 {
                rows as usize
            } else {
                DEFAULT_COMMAND_PALETTE_PAGE_ROWS
            }
        }
    }

    fn sync_scroll_to_selected_with_total(&mut self, total: usize) {
        let desc = self.scroll_desc_for_total(total);
        let _ = self.state.ensure_selected_visible(&desc);
    }

    fn sync_scroll_to_selected(&mut self) {
        let total = self.state.results().len();
        self.sync_scroll_to_selected_with_total(total);
    }

    fn select_absolute(&mut self, target: usize) -> Option<CommandPaletteHostEvent> {
        let len = self.state.results().len();
        self.select_absolute_with_len(target, len)
    }

    fn select_absolute_with_len(
        &mut self,
        target: usize,
        len: usize,
    ) -> Option<CommandPaletteHostEvent> {
        if len == 0 {
            return None;
        }
        let clamped = target.min(len.saturating_sub(1));
        if clamped == self.state.selected {
            return None;
        }
        self.state.selected = clamped;
        self.sync_scroll_to_selected_with_total(len);
        self.selected_event()
    }

    fn selected_event(&self) -> Option<CommandPaletteHostEvent> {
        let cmd = self.state.selected_command()?;
        Some(CommandPaletteHostEvent::SelectionChanged {
            selected: self.state.selected,
            command_id: cmd.command_id.clone(),
            id: cmd.id,
        })
    }

    fn clamp_selection(&mut self) {
        let len = self.state.results().len();
        if len == 0 {
            self.state.selected = 0;
        } else if self.state.selected >= len {
            self.state.selected = len.saturating_sub(1);
        }
        self.sync_scroll_to_selected_with_total(len);
    }
}

#[must_use]
fn sanitize_preferred_width(width: f32) -> f32 {
    if width.is_finite() {
        width.max(200.0)
    } else {
        DEFAULT_COMMAND_PALETTE_WIDTH
    }
}

#[must_use]
fn sanitize_row_height(height: f32) -> f32 {
    if height.is_finite() && height > 0.0 {
        height.max(1.0)
    } else {
        DEFAULT_COMMAND_PALETTE_ROW_HEIGHT
    }
}

#[must_use]
fn sanitize_viewport_rect(rect: Rect) -> Option<Rect> {
    if rect.origin.x.is_finite()
        && rect.origin.y.is_finite()
        && rect.size.x.is_finite()
        && rect.size.y.is_finite()
        && rect.size.x > 0.0
        && rect.size.y > 0.0
    {
        Some(rect)
    } else {
        None
    }
}

pub fn render_command_palette_overlay(
    ui: &mut ViewBuilder<'_>,
    host: &CommandPaletteHost,
) -> Option<NodeId> {
    if !host.is_open() {
        return None;
    }
    Some(ui.command_palette(host.config().overlay_key, host.build_desc(), host.state()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_i18n::Locale;

    fn sample_commands() -> Vec<Command> {
        let mut first = Command::new(10, "Open File", "File");
        first.command_id = Some(CommandId::from("surface.open_file"));
        vec![
            first,
            Command::new(20, "Open Folder", "File"),
            Command::new(30, "Close Window", "Window"),
        ]
    }

    #[test]
    fn open_and_close_restore_previous_focus() {
        let mut host = CommandPaletteHost::new(sample_commands());
        let caller_focus = FocusId::new(42);
        assert!(!host.is_open());
        assert_eq!(host.close(), None);

        assert_eq!(
            host.open(Some(caller_focus)),
            CommandPaletteHostEvent::Opened
        );
        assert!(host.is_open());
        assert_eq!(host.previous_focus(), Some(caller_focus));

        assert_eq!(
            host.open(Some(FocusId::new(99))),
            CommandPaletteHostEvent::Opened
        );
        assert_eq!(host.previous_focus(), Some(caller_focus));

        let ev = host.handle_key(&PlatformKey::Named("Escape".to_owned()));
        assert_eq!(
            ev,
            Some(CommandPaletteHostEvent::Closed {
                restore_focus: Some(caller_focus),
            })
        );
        assert!(!host.is_open());
        assert_eq!(host.previous_focus(), None);
    }

    #[test]
    fn query_filtering_and_keyboard_navigation_wrap_around() {
        let mut host = CommandPaletteHost::new(sample_commands());
        host.open(Some(FocusId::new(7)));

        let q_ev = host.set_query("open");
        assert_eq!(
            q_ev,
            CommandPaletteHostEvent::QueryChanged {
                query: "open".to_owned(),
            }
        );
        assert_eq!(host.results().len(), 2);
        assert_eq!(host.selected_index(), 0);

        let down = host.handle_key(&PlatformKey::Named("ArrowDown".to_owned()));
        assert_eq!(
            down,
            Some(CommandPaletteHostEvent::SelectionChanged {
                selected: 1,
                command_id: None,
                id: 20,
            })
        );

        let wrap = host.handle_key(&PlatformKey::Named("ArrowDown".to_owned()));
        assert_eq!(
            wrap,
            Some(CommandPaletteHostEvent::SelectionChanged {
                selected: 0,
                command_id: Some(CommandId::from("surface.open_file")),
                id: 10,
            })
        );

        let up_wrap = host.handle_key(&PlatformKey::Named("ArrowUp".to_owned()));
        assert_eq!(
            up_wrap,
            Some(CommandPaletteHostEvent::SelectionChanged {
                selected: 1,
                command_id: None,
                id: 20,
            })
        );
    }

    #[test]
    fn confirm_records_recency_and_closes_with_focus_restore() {
        let mut host = CommandPaletteHost::new(sample_commands());
        let caller_focus = FocusId::new(123);
        host.open(Some(caller_focus));
        let _ = host.handle_key(&PlatformKey::Named("ArrowDown".to_owned()));

        let exec = host.handle_key(&PlatformKey::Named("Enter".to_owned()));
        assert_eq!(
            exec,
            Some(CommandPaletteHostEvent::Executed {
                command_id: None,
                id: 20,
                restore_focus: Some(caller_focus),
            })
        );
        assert!(!host.is_open());
        assert!(host.recency(20) > 0);
        assert_eq!(host.recency(10), 0);

        host.open(Some(caller_focus));
        assert_eq!(host.selected_command().map(|c| c.id), Some(20));

        host.set_query("close");
        let results = host.results();
        assert_eq!(results.len(), 1);
        assert_eq!(host.selected_command().map(|c| c.id), Some(30));
    }

    #[test]
    fn sync_from_registry_preserves_recency_and_query() {
        let registry = CommandRegistry::new();
        let overrides = KeymapOverrides::new();
        let mut host = CommandPaletteHost::from_registry(&registry, &overrides);
        host.open(None);
        host.set_query("alpha");
        host.record_use(999);

        let next_registry = CommandRegistry::new();
        host.sync_from_registry(&next_registry, &overrides);
        assert!(host.is_open());
        assert_eq!(host.query(), "alpha");
        assert_eq!(host.recency(999), 1);
        assert_eq!(host.selected_index(), 0);
    }

    #[test]
    fn localized_desc_covers_all_seven_locales() {
        for locale in Locale::ALL {
            let host =
                CommandPaletteHost::new(sample_commands()).with_config(CommandPaletteHostConfig {
                    locale: Some(locale),
                    ..Default::default()
                });
            let desc = host.build_desc();
            assert!(!desc.placeholder.trim().is_empty());
            assert!(desc.rect.width() >= 200.0);
            assert_eq!(desc.rect.height(), 0.0);

            let strings = crate::i18n::SurfaceStrings::for_locale(locale);
            for key_text in [
                strings.command_palette_empty,
                strings.command_palette_open_shortcuts,
                strings.command_palette_clear_filter,
                strings.command_palette_disabled_hint,
                strings.command_palette_section_all,
                strings.command_palette_section_recent,
                strings.command_palette_title,
                strings.history_panel_mode_embedded,
            ] {
                assert!(
                    !key_text.trim().is_empty(),
                    "empty scalar key for {locale:?}"
                );
            }
            assert!(desc.show_group_headers);
            assert_eq!(
                desc.empty_primary_action.as_deref(),
                Some(strings.command_palette_clear_filter)
            );
            assert_eq!(
                desc.empty_secondary_action.as_deref(),
                Some(strings.command_palette_open_shortcuts)
            );
            assert_eq!(
                desc.disabled_fallback_reason.as_deref(),
                Some(strings.command_palette_disabled_hint)
            );
            for count in [0, 1, 5] {
                assert!(
                    !strings.fmt_command_palette_count(count).trim().is_empty(),
                    "empty command_palette_count for {locale:?}/{count}"
                );
                assert!(
                    !strings.fmt_history_panel_count(count).trim().is_empty(),
                    "empty history_panel_count for {locale:?}/{count}"
                );
            }
        }
    }

    #[test]
    fn ime_composing_blocks_enter_and_escape() {
        let mut host = CommandPaletteHost::new(sample_commands());
        host.open(Some(FocusId::new(1)));
        host.state_mut().reduce_text(TextInputEvent::ImePreedit {
            text: "kai".to_owned(),
            cursor: Some(3),
        });
        assert!(host.state().is_composing());
        assert_eq!(
            host.handle_key(&PlatformKey::Named("Enter".to_owned())),
            None
        );
        assert_eq!(
            host.handle_key(&PlatformKey::Named("Escape".to_owned())),
            None
        );
        assert!(host.is_open());
    }

    #[test]
    fn escape_clears_query_before_closing() {
        let mut host = CommandPaletteHost::new(sample_commands());
        let caller_focus = FocusId::new(11);
        host.open(Some(caller_focus));
        host.set_query("open");

        let first_esc = host.handle_key(&PlatformKey::Named("Escape".to_owned()));
        assert_eq!(
            first_esc,
            Some(CommandPaletteHostEvent::QueryChanged {
                query: String::new(),
            })
        );
        assert!(host.is_open());
        assert!(host.query().is_empty());

        let second_esc = host.handle_key(&PlatformKey::Named("Escape".to_owned()));
        assert_eq!(
            second_esc,
            Some(CommandPaletteHostEvent::Closed {
                restore_focus: Some(caller_focus),
            })
        );
        assert!(!host.is_open());
    }

    #[test]
    fn page_navigation_syncs_scroll_and_clamps_bounds() {
        let cmds: Vec<Command> = (0..20)
            .map(|i| Command::new(i + 1, format!("Command {i}"), "General"))
            .collect();
        let mut host = CommandPaletteHost::new(cmds);
        host.open(Some(FocusId::new(5)));
        host.set_scroll_viewport(Rect::new(0.0, 0.0, 1280.0, 260.0));

        let pgdn = host.handle_key(&PlatformKey::Named("PageDown".to_owned()));
        assert!(matches!(
            pgdn,
            Some(CommandPaletteHostEvent::SelectionChanged { .. })
        ));
        assert!(host.selected_index() > 0);
        assert!(host.state().scroll_y > 0.0);

        let end = host.handle_key(&PlatformKey::Named("End".to_owned()));
        assert!(matches!(
            end,
            Some(CommandPaletteHostEvent::SelectionChanged { selected: 19, .. })
        ));
        assert!(host.state().scroll_y > 0.0);

        let pgup = host.handle_key(&PlatformKey::Named("PageUp".to_owned()));
        assert!(matches!(
            pgup,
            Some(CommandPaletteHostEvent::SelectionChanged { .. })
        ));
        assert!(host.selected_index() < 19);

        let home = host.handle_key(&PlatformKey::Named("Home".to_owned()));
        assert!(matches!(
            home,
            Some(CommandPaletteHostEvent::SelectionChanged { selected: 0, .. })
        ));
        assert_eq!(host.state().scroll_y, 0.0);
    }

    #[test]
    fn disabled_command_cannot_be_confirmed() {
        let caller_focus = FocusId::new(88);
        let mut host = CommandPaletteHost::new(vec![
            Command::new(100, "Disabled Action", "System").with_disabled_reason("Not available"),
        ]);
        host.open(Some(caller_focus));
        assert_eq!(
            host.handle_key(&PlatformKey::Named("Enter".to_owned())),
            None
        );
        assert!(host.is_open());
        assert_eq!(host.recency(100), 0);
        assert_eq!(host.previous_focus(), Some(caller_focus));
    }

    #[test]
    fn partition_results_and_empty_label_follow_locale() {
        let mut host =
            CommandPaletteHost::new(sample_commands()).with_config(CommandPaletteHostConfig {
                locale: Some(Locale::ZhCn),
                ..Default::default()
            });
        host.open(None);
        host.record_use(30);
        let (recent, all) = host.partition_results();
        assert_eq!(recent, vec![2]);
        assert_eq!(all.len(), 2);

        let desc = host.build_desc();
        assert_eq!(desc.empty_label, host.empty_state_label());
        assert!(!host.section_recent_label().trim().is_empty());
        assert!(!host.section_all_label().trim().is_empty());
        assert!(!host.open_shortcuts_label().trim().is_empty());
        assert!(!host.clear_filter_label().trim().is_empty());
        assert!(!host.disabled_hint_label().trim().is_empty());
        assert!(!host.count_label().trim().is_empty());
    }

    #[test]
    fn handle_empty_action_clears_query_and_requests_shortcuts() {
        let mut host = CommandPaletteHost::new(sample_commands());
        host.open(Some(FocusId::new(1)));
        host.set_query("nonexistent");

        let primary_node = command_palette_empty_primary_node(host.config().overlay_key);
        let secondary_node = command_palette_empty_secondary_node(host.config().overlay_key);

        assert_eq!(
            host.handle_empty_action(primary_node),
            Some(CommandPaletteHostEvent::QueryChanged {
                query: String::new(),
            })
        );
        assert!(host.query().is_empty());
        assert_eq!(host.handle_empty_action(primary_node), None);

        assert_eq!(
            host.handle_empty_action(secondary_node),
            Some(CommandPaletteHostEvent::OpenShortcutsRequested)
        );
        assert_eq!(
            host.handle_empty_action(COMMAND_PALETTE_EMPTY_SECONDARY_ACTION_ID),
            Some(CommandPaletteHostEvent::OpenShortcutsRequested)
        );
    }

    #[test]
    fn non_finite_and_negative_geometry_bounds_are_sanitized() {
        let mut host =
            CommandPaletteHost::new(sample_commands()).with_config(CommandPaletteHostConfig {
                preferred_width: f32::INFINITY,
                row_height: f32::NAN,
                ..CommandPaletteHostConfig::default()
            });
        host.set_scroll_viewport(Rect::new(f32::NAN, 0.0, -100.0, f32::INFINITY));
        assert!(host.scroll_viewport.is_none());

        let desc = host.build_desc();
        assert!(desc.rect.size.x.is_finite());
        assert_eq!(desc.rect.size.x, DEFAULT_COMMAND_PALETTE_WIDTH);
        assert!(desc.row_height.is_finite());
        assert_eq!(desc.row_height, DEFAULT_COMMAND_PALETTE_ROW_HEIGHT);

        host.open(None);
        let ev = host.handle_key(&PlatformKey::Named("PageDown".to_owned()));
        assert!(matches!(
            ev,
            Some(CommandPaletteHostEvent::SelectionChanged { selected: 2, .. })
        ));
        assert!(host.state().scroll_y.is_finite());
    }
}
