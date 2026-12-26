use serde::{Deserialize, Serialize};
use unbound_icons::FluentIcon;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WelcomeLayoutMode {
    #[default]
    WorkspaceTab,
    StandaloneCentered,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WelcomeBadgeTone {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WelcomeCardInteraction {
    #[default]
    Action,
    Toggle {
        enabled: bool,
    },
    CustomSlot(String),
    Informational,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeHero {
    pub title: String,
    pub subtitle: String,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub version_label: Option<String>,
    #[serde(skip)]
    pub icon: Option<FluentIcon>,
}

impl WelcomeHero {
    #[must_use]
    pub fn new(title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: subtitle.into(),
            badge: None,
            version_label: None,
            icon: None,
        }
    }

    #[must_use]
    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    #[must_use]
    pub fn with_version_label(mut self, version_label: impl Into<String>) -> Self {
        self.version_label = Some(version_label.into());
        self
    }

    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeCardItem {
    pub id: String,
    pub title: String,
    pub description: String,
    #[serde(skip)]
    pub icon: Option<FluentIcon>,
    #[serde(default)]
    pub status_badge: Option<String>,
    #[serde(default)]
    pub status_tone: WelcomeBadgeTone,
    #[serde(default)]
    pub interaction: WelcomeCardInteraction,
    #[serde(default)]
    pub disabled: bool,
}

impl WelcomeCardItem {
    #[must_use]
    pub fn action(
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            icon: None,
            status_badge: None,
            status_tone: WelcomeBadgeTone::Neutral,
            interaction: WelcomeCardInteraction::Action,
            disabled: false,
        }
    }

    #[must_use]
    pub fn toggle(
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
        enabled: bool,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            icon: None,
            status_badge: None,
            status_tone: WelcomeBadgeTone::Neutral,
            interaction: WelcomeCardInteraction::Toggle { enabled },
            disabled: false,
        }
    }

    #[must_use]
    pub fn custom_slot(
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
        slot_id: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            icon: None,
            status_badge: None,
            status_tone: WelcomeBadgeTone::Neutral,
            interaction: WelcomeCardInteraction::CustomSlot(slot_id.into()),
            disabled: false,
        }
    }

    #[must_use]
    pub fn informational(
        id: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            icon: None,
            status_badge: None,
            status_tone: WelcomeBadgeTone::Neutral,
            interaction: WelcomeCardInteraction::Informational,
            disabled: false,
        }
    }

    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn with_status_badge(mut self, badge: impl Into<String>, tone: WelcomeBadgeTone) -> Self {
        self.status_badge = Some(badge.into());
        self.status_tone = tone;
        self
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeSection {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub collapsible: bool,
    #[serde(default = "default_true")]
    pub default_expanded: bool,
    #[serde(default)]
    pub cards: Vec<WelcomeCardItem>,
    #[serde(default)]
    pub custom_slot: Option<String>,
}

const fn default_true() -> bool {
    true
}

impl WelcomeSection {
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: None,
            collapsible: false,
            default_expanded: true,
            cards: Vec::new(),
            custom_slot: None,
        }
    }

    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub const fn with_collapsible(mut self, collapsible: bool, default_expanded: bool) -> Self {
        self.collapsible = collapsible;
        self.default_expanded = default_expanded;
        self
    }

    #[must_use]
    pub fn with_card(mut self, card: WelcomeCardItem) -> Self {
        self.cards.push(card);
        self
    }

    #[must_use]
    pub fn with_cards(mut self, cards: Vec<WelcomeCardItem>) -> Self {
        self.cards = cards;
        self
    }

    #[must_use]
    pub fn with_custom_slot(mut self, slot_id: impl Into<String>) -> Self {
        self.custom_slot = Some(slot_id.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeQuickAction {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(skip)]
    pub icon: Option<FluentIcon>,
    #[serde(default)]
    pub disabled: bool,
}

impl WelcomeQuickAction {
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            icon: None,
            disabled: false,
        }
    }

    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeRecentItem {
    pub id: String,
    pub title: String,
    pub path: String,
    #[serde(default)]
    pub meta: Option<String>,
    #[serde(skip)]
    pub icon: Option<FluentIcon>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default = "default_true")]
    pub path_valid: bool,
    #[serde(default)]
    pub invalid_reason: Option<String>,
}

impl WelcomeRecentItem {
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            path: path.into(),
            meta: None,
            icon: None,
            pinned: false,
            path_valid: true,
            invalid_reason: None,
        }
    }

    #[must_use]
    pub fn with_meta(mut self, meta: impl Into<String>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub const fn with_pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    #[must_use]
    pub const fn with_path_valid(mut self, path_valid: bool) -> Self {
        self.path_valid = path_valid;
        self
    }

    #[must_use]
    pub fn with_invalid_reason(mut self, reason: impl Into<String>) -> Self {
        self.path_valid = false;
        self.invalid_reason = Some(reason.into());
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeFooterConfig {
    #[serde(default = "default_true")]
    pub show_on_startup_visible: bool,
    #[serde(default)]
    pub show_on_startup: bool,
    #[serde(default)]
    pub show_on_startup_label: Option<String>,
    #[serde(default)]
    pub primary_action_id: Option<String>,
    #[serde(default)]
    pub primary_action_label: Option<String>,
    #[serde(default)]
    pub secondary_action_id: Option<String>,
    #[serde(default)]
    pub secondary_action_label: Option<String>,
    #[serde(default)]
    pub show_close_button: bool,
}

impl Default for WelcomeFooterConfig {
    fn default() -> Self {
        Self {
            show_on_startup_visible: true,
            show_on_startup: false,
            show_on_startup_label: None,
            primary_action_id: Some("get_started".to_owned()),
            primary_action_label: None,
            secondary_action_id: Some("skip".to_owned()),
            secondary_action_label: None,
            show_close_button: false,
        }
    }
}

impl WelcomeFooterConfig {
    #[must_use]
    pub const fn with_show_on_startup(mut self, visible: bool, checked: bool) -> Self {
        self.show_on_startup_visible = visible;
        self.show_on_startup = checked;
        self
    }

    #[must_use]
    pub fn with_primary_action(
        mut self,
        action_id: impl Into<String>,
        label: Option<String>,
    ) -> Self {
        self.primary_action_id = Some(action_id.into());
        self.primary_action_label = label;
        self
    }

    #[must_use]
    pub fn with_secondary_action(
        mut self,
        action_id: impl Into<String>,
        label: Option<String>,
    ) -> Self {
        self.secondary_action_id = Some(action_id.into());
        self.secondary_action_label = label;
        self
    }

    #[must_use]
    pub const fn with_close_button(mut self, show_close_button: bool) -> Self {
        self.show_close_button = show_close_button;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeStepLink {
    pub label: String,
    pub target: String,
}

impl WelcomeStepLink {
    #[must_use]
    pub fn new(label: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            target: target.into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeStep {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub sections: Vec<WelcomeSection>,
    #[serde(default)]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub quick_actions_title: Option<String>,
    #[serde(default)]
    pub quick_actions: Vec<WelcomeQuickAction>,
    #[serde(default)]
    pub footer_note: Option<String>,
    #[serde(default)]
    pub extra_link: Option<WelcomeStepLink>,
}

impl WelcomeStep {
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            sections: Vec::new(),
            highlights: Vec::new(),
            quick_actions_title: None,
            quick_actions: Vec::new(),
            footer_note: None,
            extra_link: None,
        }
    }

    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    #[must_use]
    pub fn with_section(mut self, section: WelcomeSection) -> Self {
        self.sections.push(section);
        self
    }

    #[must_use]
    pub fn with_sections(mut self, sections: Vec<WelcomeSection>) -> Self {
        self.sections = sections;
        self
    }

    #[must_use]
    pub fn with_highlight(mut self, highlight: impl Into<String>) -> Self {
        self.highlights.push(highlight.into());
        self
    }

    #[must_use]
    pub fn with_highlights(mut self, highlights: Vec<String>) -> Self {
        self.highlights = highlights;
        self
    }

    #[must_use]
    pub fn with_quick_actions_title(mut self, title: impl Into<String>) -> Self {
        self.quick_actions_title = Some(title.into());
        self
    }

    #[must_use]
    pub fn with_quick_action(mut self, action: WelcomeQuickAction) -> Self {
        self.quick_actions.push(action);
        self
    }

    #[must_use]
    pub fn with_quick_actions(mut self, actions: Vec<WelcomeQuickAction>) -> Self {
        self.quick_actions = actions;
        self
    }

    #[must_use]
    pub fn with_footer_note(mut self, note: impl Into<String>) -> Self {
        self.footer_note = Some(note.into());
        self
    }

    #[must_use]
    pub fn with_extra_link(mut self, label: impl Into<String>, target: impl Into<String>) -> Self {
        self.extra_link = Some(WelcomeStepLink::new(label, target));
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomePageModel {
    pub hero: WelcomeHero,
    #[serde(default)]
    pub recent_items_title: Option<String>,
    #[serde(default)]
    pub recent_items: Vec<WelcomeRecentItem>,
    #[serde(default)]
    pub show_recent_empty_state: bool,
    #[serde(default)]
    pub sections: Vec<WelcomeSection>,
    #[serde(default)]
    pub quick_actions_title: Option<String>,
    #[serde(default)]
    pub quick_actions: Vec<WelcomeQuickAction>,
    #[serde(default)]
    pub steps: Vec<WelcomeStep>,
    #[serde(default)]
    pub footer: WelcomeFooterConfig,
}

impl WelcomePageModel {
    #[must_use]
    pub fn new(hero: WelcomeHero) -> Self {
        Self {
            hero,
            recent_items_title: None,
            recent_items: Vec::new(),
            show_recent_empty_state: false,
            sections: Vec::new(),
            quick_actions_title: None,
            quick_actions: Vec::new(),
            steps: Vec::new(),
            footer: WelcomeFooterConfig::default(),
        }
    }

    #[must_use]
    pub fn with_recent_items_title(mut self, title: impl Into<String>) -> Self {
        self.recent_items_title = Some(title.into());
        self
    }

    #[must_use]
    pub fn with_recent_item(mut self, item: WelcomeRecentItem) -> Self {
        self.recent_items.push(item);
        self
    }

    #[must_use]
    pub fn with_recent_items(mut self, items: Vec<WelcomeRecentItem>) -> Self {
        self.recent_items = items;
        self
    }

    #[must_use]
    pub const fn with_recent_empty_state(mut self, show: bool) -> Self {
        self.show_recent_empty_state = show;
        self
    }

    #[must_use]
    pub fn find_recent_item(&self, item_id: &str) -> Option<&WelcomeRecentItem> {
        self.recent_items.iter().find(|item| item.id == item_id)
    }

    pub fn find_recent_item_mut(&mut self, item_id: &str) -> Option<&mut WelcomeRecentItem> {
        self.recent_items.iter_mut().find(|item| item.id == item_id)
    }

    #[must_use]
    pub fn with_step(mut self, step: WelcomeStep) -> Self {
        self.steps.push(step);
        self
    }

    #[must_use]
    pub fn with_steps(mut self, steps: Vec<WelcomeStep>) -> Self {
        self.steps = steps;
        self
    }

    #[must_use]
    pub fn is_wizard(&self) -> bool {
        !self.steps.is_empty()
    }

    #[must_use]
    pub fn step_count(&self) -> usize {
        self.steps.len()
    }

    #[must_use]
    pub fn step(&self, index: usize) -> Option<&WelcomeStep> {
        self.steps.get(index)
    }

    #[must_use]
    pub fn with_section(mut self, section: WelcomeSection) -> Self {
        self.sections.push(section);
        self
    }

    #[must_use]
    pub fn with_quick_action(mut self, action: WelcomeQuickAction) -> Self {
        self.quick_actions.push(action);
        self
    }

    #[must_use]
    pub fn with_quick_actions_title(mut self, title: impl Into<String>) -> Self {
        self.quick_actions_title = Some(title.into());
        self
    }

    #[must_use]
    pub fn with_footer(mut self, footer: WelcomeFooterConfig) -> Self {
        self.footer = footer;
        self
    }

    #[must_use]
    pub fn find_section(&self, section_id: &str) -> Option<&WelcomeSection> {
        self.sections
            .iter()
            .chain(self.steps.iter().flat_map(|step| step.sections.iter()))
            .find(|s| s.id == section_id)
    }

    #[must_use]
    pub fn find_card(&self, card_id: &str) -> Option<&WelcomeCardItem> {
        self.sections
            .iter()
            .chain(self.steps.iter().flat_map(|step| step.sections.iter()))
            .flat_map(|s| s.cards.iter())
            .find(|c| c.id == card_id)
    }

    pub fn find_card_mut(&mut self, card_id: &str) -> Option<&mut WelcomeCardItem> {
        self.sections
            .iter_mut()
            .chain(
                self.steps
                    .iter_mut()
                    .flat_map(|step| step.sections.iter_mut()),
            )
            .flat_map(|s| s.cards.iter_mut())
            .find(|c| c.id == card_id)
    }

    #[must_use]
    pub fn find_quick_action(&self, action_id: &str) -> Option<&WelcomeQuickAction> {
        self.quick_actions
            .iter()
            .chain(self.steps.iter().flat_map(|step| step.quick_actions.iter()))
            .find(|a| a.id == action_id)
    }
}
