use std::collections::BTreeSet;

use unbound_app::const_fnv1a_hash;
use unbound_math::Rect;
use unbound_widgets::{ScrollPersistence, ScrollableArea};

use super::model::{WelcomeLayoutMode, WelcomePageModel, WelcomeRecentItem};

pub const WELCOME_SCROLL_PERSIST_KEY: &str = "welcome_system.content_scroll";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WelcomeRecentUndoBuffer {
    Single {
        index: usize,
        item: WelcomeRecentItem,
    },
    ClearedAll(Vec<WelcomeRecentItem>),
}

impl WelcomeRecentUndoBuffer {
    #[must_use]
    pub fn count(&self) -> usize {
        match self {
            Self::Single { .. } => 1,
            Self::ClearedAll(items) => items.len(),
        }
    }

    #[must_use]
    pub fn single_title(&self) -> Option<&str> {
        match self {
            Self::Single { item, .. } => Some(item.title.as_str()),
            Self::ClearedAll(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WelcomeViewState {
    pub layout_mode: WelcomeLayoutMode,
    pub current_step: usize,
    pub step_count: usize,
    pub expanded_sections: BTreeSet<String>,
    known_sections: BTreeSet<String>,
    pub focused_item_id: Option<String>,
    pub hovered_item_id: Option<String>,
    pub recent_undo: Option<WelcomeRecentUndoBuffer>,
    pub content_scroll: ScrollableArea,
}

impl Default for WelcomeViewState {
    fn default() -> Self {
        Self::with_scroll_persistence(ScrollPersistence::Ephemeral)
    }
}

impl WelcomeViewState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_scroll_persistence(persistence: ScrollPersistence) -> Self {
        let content_scroll = ScrollableArea::vertical(
            const_fnv1a_hash(WELCOME_SCROLL_PERSIST_KEY, 0, 0),
            Rect::ZERO,
            0.0,
            persistence,
        );
        Self {
            layout_mode: WelcomeLayoutMode::WorkspaceTab,
            current_step: 0,
            step_count: 0,
            expanded_sections: BTreeSet::new(),
            known_sections: BTreeSet::new(),
            focused_item_id: None,
            hovered_item_id: None,
            recent_undo: None,
            content_scroll,
        }
    }

    #[must_use]
    pub fn from_model(model: &WelcomePageModel) -> Self {
        let mut state = Self::new();
        state.sync_from_model(model);
        state
    }

    #[must_use]
    pub const fn with_layout_mode(mut self, layout_mode: WelcomeLayoutMode) -> Self {
        self.layout_mode = layout_mode;
        self
    }

    #[must_use]
    pub fn with_current_step(mut self, step: usize) -> Self {
        self.current_step = if self.step_count == 0 {
            step
        } else {
            step.min(self.step_count - 1)
        };
        self
    }

    #[must_use]
    pub const fn step_count(&self) -> usize {
        self.step_count
    }

    pub fn set_step(&mut self, step: usize) -> bool {
        let clamped = if self.step_count == 0 {
            0
        } else {
            step.min(self.step_count - 1)
        };
        if self.current_step == clamped {
            false
        } else {
            self.current_step = clamped;
            self.reset_scroll_to_top();
            true
        }
    }

    pub fn reset_scroll_to_top(&mut self) {
        let step_salt = u32::try_from(self.current_step).unwrap_or(u32::MAX);
        self.content_scroll.id = const_fnv1a_hash(WELCOME_SCROLL_PERSIST_KEY, step_salt, 0);
    }

    pub fn sync_from_model(&mut self, model: &WelcomePageModel) {
        let prev_step = self.current_step;
        self.step_count = model.steps.len();
        if self.step_count == 0 {
            self.current_step = 0;
        } else {
            self.current_step = self.current_step.min(self.step_count - 1);
        }
        if self.current_step != prev_step {
            self.reset_scroll_to_top();
        }

        let valid_ids: BTreeSet<&str> = model
            .sections
            .iter()
            .chain(model.steps.iter().flat_map(|step| step.sections.iter()))
            .map(|s| s.id.as_str())
            .collect();
        self.expanded_sections
            .retain(|id| valid_ids.contains(id.as_str()));
        self.known_sections
            .retain(|id| valid_ids.contains(id.as_str()));
        for section in model
            .sections
            .iter()
            .chain(model.steps.iter().flat_map(|step| step.sections.iter()))
        {
            if !section.collapsible {
                if !self.expanded_sections.contains(section.id.as_str()) {
                    self.expanded_sections.insert(section.id.clone());
                }
                if !self.known_sections.contains(section.id.as_str()) {
                    self.known_sections.insert(section.id.clone());
                }
            } else if !self.known_sections.contains(section.id.as_str()) {
                self.known_sections.insert(section.id.clone());
                if section.default_expanded && !self.expanded_sections.contains(section.id.as_str())
                {
                    self.expanded_sections.insert(section.id.clone());
                }
            }
        }
    }

    #[must_use]
    pub fn is_section_expanded(&self, section_id: &str) -> bool {
        self.expanded_sections.contains(section_id)
    }

    pub fn set_section_expanded(&mut self, section_id: impl Into<String>, expanded: bool) -> bool {
        let id = section_id.into();
        if expanded {
            self.expanded_sections.insert(id)
        } else {
            self.expanded_sections.remove(&id)
        }
    }

    pub fn toggle_section(&mut self, section_id: impl Into<String>) -> bool {
        let id = section_id.into();
        if self.expanded_sections.contains(&id) {
            self.expanded_sections.remove(&id);
            false
        } else {
            self.expanded_sections.insert(id);
            true
        }
    }

    pub fn set_focused_item(&mut self, item_id: Option<String>) {
        self.focused_item_id = item_id;
    }

    pub fn set_hovered_item(&mut self, item_id: Option<String>) {
        self.hovered_item_id = item_id;
    }

    #[must_use]
    pub const fn has_recent_undo(&self) -> bool {
        self.recent_undo.is_some()
    }

    pub fn clear_recent_undo(&mut self) -> bool {
        self.recent_undo.take().is_some()
    }

    #[must_use]
    pub const fn scroll_persistence(&self) -> &ScrollPersistence {
        &self.content_scroll.persistence
    }
}
