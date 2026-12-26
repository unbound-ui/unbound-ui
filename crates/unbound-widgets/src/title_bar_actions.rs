use accesskit::{Role, Toggled};
use unbound_a11y::A11yNode;
use unbound_icons::FluentIcon;
use unbound_math::Rect;
use unbound_theme::{Locale, ThemeKind, ThemePreference};

use crate::combobox::ComboItem;
use crate::menu::{MenuItem, MenuItemId};
use crate::shell::WidgetIcon;

pub const TITLE_BAR_ACTION_ALWAYS_ON_TOP: &str = "framework.always_on_top";
pub const TITLE_BAR_ACTION_THEME_MODE: &str = "framework.theme_mode";
pub const TITLE_BAR_ACTION_LANGUAGE: &str = "framework.language";
pub const TITLE_BAR_ACTION_UPDATE: &str = "framework.update";

pub const TITLE_BAR_ACTION_BUTTON_SIZE: f32 = 32.0;
pub const TITLE_BAR_ACTION_GAP: f32 = 2.0;
pub const TITLE_BAR_OVERFLOW_POPOVER_WIDTH: f32 = 300.0;
pub const TITLE_BAR_OVERFLOW_HEADER_HEIGHT: f32 = 40.0;
pub const TITLE_BAR_OVERFLOW_ROW_HEIGHT: f32 = 48.0;
pub const TITLE_BAR_OVERFLOW_PADDING: f32 = 6.0;
pub const TITLE_BAR_OVERFLOW_PIN_BUTTON_SIZE: f32 = 28.0;
pub const TITLE_BAR_OVERFLOW_ICON_SIZE: f32 = 16.0;
pub const TITLE_BAR_OVERFLOW_ROW_PADDING_X: f32 = 12.0;
pub const TITLE_BAR_LANGUAGE_ITEM_HEIGHT: f32 = 32.0;
pub const TITLE_BAR_LANGUAGE_PADDING_Y: f32 = 4.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TitleBarActionKind {
    AlwaysOnTop,
    ThemeThreeState,
    LanguageSelector,
    Update,
    Custom,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TitleBarUpdateState {
    #[default]
    Idle,
    Checking,
    Available {
        version: String,
    },
    Downloading {
        percent: u8,
    },
    ReadyToRestart {
        version: String,
    },
    Error {
        message: String,
    },
}

impl TitleBarUpdateState {
    #[must_use]
    pub const fn shows_badge_dot(&self) -> bool {
        matches!(
            self,
            Self::Available { .. } | Self::ReadyToRestart { .. } | Self::Error { .. }
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleBarActionItem {
    pub id: String,
    pub kind: TitleBarActionKind,
    pub icon: FluentIcon,
    pub label: String,
    pub subtitle: Option<String>,
    pub pinned_by_default: bool,
    pub active: bool,
    pub enabled: bool,
    pub badge_dot: bool,
}

impl TitleBarActionItem {
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        kind: TitleBarActionKind,
        icon: FluentIcon,
        label: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            icon,
            label: label.into(),
            subtitle: None,
            pinned_by_default: false,
            active: false,
            enabled: true,
            badge_dot: false,
        }
    }

    #[must_use]
    pub fn custom(id: impl Into<String>, icon: FluentIcon, label: impl Into<String>) -> Self {
        Self::new(id, TitleBarActionKind::Custom, icon, label)
    }

    #[must_use]
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    #[must_use]
    pub const fn with_pinned_by_default(mut self, pinned: bool) -> Self {
        self.pinned_by_default = pinned;
        self
    }

    #[must_use]
    pub const fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_badge_dot(mut self, badge_dot: bool) -> Self {
        self.badge_dot = badge_dot;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleBarActionsConfig {
    pub enabled: bool,
    pub include_always_on_top: bool,
    pub include_theme_mode: bool,
    pub include_language: bool,
    pub include_update: bool,
    pub header_title: Option<String>,
    pub extra_items: Vec<TitleBarActionItem>,
}

impl Default for TitleBarActionsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            include_always_on_top: true,
            include_theme_mode: true,
            include_language: true,
            include_update: true,
            header_title: None,
            extra_items: Vec::new(),
        }
    }
}

impl TitleBarActionsConfig {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_always_on_top(mut self, include: bool) -> Self {
        self.include_always_on_top = include;
        self
    }

    #[must_use]
    pub const fn with_theme_mode(mut self, include: bool) -> Self {
        self.include_theme_mode = include;
        self
    }

    #[must_use]
    pub const fn with_language(mut self, include: bool) -> Self {
        self.include_language = include;
        self
    }

    #[must_use]
    pub const fn with_update(mut self, include: bool) -> Self {
        self.include_update = include;
        self
    }

    #[must_use]
    pub fn with_header_title(mut self, title: impl Into<String>) -> Self {
        self.header_title = Some(title.into());
        self
    }

    #[must_use]
    pub fn with_extra_item(mut self, item: TitleBarActionItem) -> Self {
        self.extra_items.push(item);
        self
    }

    #[must_use]
    pub fn build_items(
        &self,
        locale: Locale,
        always_on_top: bool,
        theme_preference: ThemePreference,
        resolved_theme: ThemeKind,
        update_state: &TitleBarUpdateState,
    ) -> Vec<TitleBarActionItem> {
        if !self.enabled {
            return Vec::new();
        }
        let labels = TitleBarActionsLabels::for_locale(locale);
        let normalized_pref = normalize_theme_preference_three_state(theme_preference);
        let mut items = Vec::with_capacity(4 + self.extra_items.len());

        if self.include_always_on_top {
            let (subtitle, icon) = if always_on_top {
                (labels.always_on_top_on, FluentIcon::Unpin)
            } else {
                (labels.always_on_top_off, FluentIcon::Pin)
            };
            items.push(
                TitleBarActionItem::new(
                    TITLE_BAR_ACTION_ALWAYS_ON_TOP,
                    TitleBarActionKind::AlwaysOnTop,
                    icon,
                    labels.always_on_top,
                )
                .with_subtitle(subtitle)
                .with_active(always_on_top)
                .with_pinned_by_default(true),
            );
        }

        if self.include_theme_mode {
            let theme_subtitle = match normalized_pref {
                ThemePreference::Light => labels.theme_light.to_owned(),
                ThemePreference::Dark => labels.theme_dark.to_owned(),
                ThemePreference::System | ThemePreference::HighContrast => {
                    let resolved_label = match resolved_theme {
                        ThemeKind::Light => labels.theme_light,
                        ThemeKind::Dark | ThemeKind::HighContrast => labels.theme_dark,
                    };
                    format!("{} ({resolved_label})", labels.theme_system)
                }
            };
            items.push(
                TitleBarActionItem::new(
                    TITLE_BAR_ACTION_THEME_MODE,
                    TitleBarActionKind::ThemeThreeState,
                    theme_preference_icon(normalized_pref),
                    labels.theme_mode,
                )
                .with_subtitle(theme_subtitle)
                .with_pinned_by_default(false),
            );
        }

        if self.include_language {
            items.push(
                TitleBarActionItem::new(
                    TITLE_BAR_ACTION_LANGUAGE,
                    TitleBarActionKind::LanguageSelector,
                    FluentIcon::Globe,
                    labels.language,
                )
                .with_subtitle(locale.native_name())
                .with_pinned_by_default(false),
            );
        }

        if self.include_update {
            let (icon, subtitle, enabled) = match update_state {
                TitleBarUpdateState::Idle => {
                    (FluentIcon::Download, labels.update_idle.to_owned(), true)
                }
                TitleBarUpdateState::Checking => {
                    (FluentIcon::Sync, labels.update_checking.to_owned(), false)
                }
                TitleBarUpdateState::Available { version } => (
                    FluentIcon::Download,
                    format!("{}: {version}", labels.update_available),
                    true,
                ),
                TitleBarUpdateState::Downloading { percent } => (
                    FluentIcon::Download,
                    format!("{} {}%", labels.update_downloading, (*percent).min(100)),
                    false,
                ),
                TitleBarUpdateState::ReadyToRestart { version } => (
                    FluentIcon::Sync,
                    format!("{}: {version}", labels.update_ready),
                    true,
                ),
                TitleBarUpdateState::Error { message } => (
                    FluentIcon::Download,
                    if message.is_empty() {
                        labels.update_error.to_owned()
                    } else {
                        message.clone()
                    },
                    true,
                ),
            };
            items.push(
                TitleBarActionItem::new(
                    TITLE_BAR_ACTION_UPDATE,
                    TitleBarActionKind::Update,
                    icon,
                    labels.update,
                )
                .with_subtitle(subtitle)
                .with_enabled(enabled)
                .with_badge_dot(update_state.shows_badge_dot())
                .with_pinned_by_default(false),
            );
        }

        items.extend(self.extra_items.iter().cloned());
        items
    }
}

#[must_use]
pub const fn normalize_theme_preference_three_state(pref: ThemePreference) -> ThemePreference {
    match pref {
        ThemePreference::Light => ThemePreference::Light,
        ThemePreference::Dark => ThemePreference::Dark,
        ThemePreference::System | ThemePreference::HighContrast => ThemePreference::System,
    }
}

#[must_use]
pub const fn cycle_theme_preference_three_state(pref: ThemePreference) -> ThemePreference {
    match pref {
        ThemePreference::System | ThemePreference::HighContrast => ThemePreference::Light,
        ThemePreference::Light => ThemePreference::Dark,
        ThemePreference::Dark => ThemePreference::System,
    }
}

#[must_use]
pub const fn theme_preference_icon(pref: ThemePreference) -> FluentIcon {
    match pref {
        ThemePreference::Light => FluentIcon::Sun,
        ThemePreference::Dark => FluentIcon::Moon,
        ThemePreference::System | ThemePreference::HighContrast => FluentIcon::Desktop,
    }
}

#[must_use]
pub fn language_dropdown_items() -> Vec<ComboItem> {
    Locale::ALL
        .iter()
        .map(|locale| ComboItem::new(locale.tag(), locale.native_name()))
        .collect()
}

#[must_use]
pub fn language_dropdown_height(item_count: usize, max_viewport_height: f32) -> f32 {
    let raw =
        item_count as f32 * TITLE_BAR_LANGUAGE_ITEM_HEIGHT + TITLE_BAR_LANGUAGE_PADDING_Y * 2.0;
    if max_viewport_height.is_finite() && max_viewport_height > 0.0 {
        raw.min(max_viewport_height)
    } else {
        raw
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TitleBarActionsLabels {
    pub header_title: &'static str,
    pub more_tooltip: &'static str,
    pub always_on_top: &'static str,
    pub always_on_top_on: &'static str,
    pub always_on_top_off: &'static str,
    pub theme_mode: &'static str,
    pub theme_system: &'static str,
    pub theme_light: &'static str,
    pub theme_dark: &'static str,
    pub language: &'static str,
    pub update: &'static str,
    pub update_idle: &'static str,
    pub update_checking: &'static str,
    pub update_available: &'static str,
    pub update_downloading: &'static str,
    pub update_ready: &'static str,
    pub update_error: &'static str,
    pub pin_to_title_bar: &'static str,
    pub unpin_from_title_bar: &'static str,
    pub manage_toolbar_actions: &'static str,
    pub reset_pinned_to_defaults: &'static str,
}

impl Default for TitleBarActionsLabels {
    fn default() -> Self {
        Self::for_locale(Locale::EnUs)
    }
}

impl TitleBarActionsLabels {
    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        let cat =
            crate::i18n::catalogs::title_bar_actions::TitleBarActionsCatalog::for_locale(locale);
        Self {
            header_title: cat.header_title,
            more_tooltip: cat.more_tooltip,
            always_on_top: cat.always_on_top,
            always_on_top_on: cat.always_on_top_on,
            always_on_top_off: cat.always_on_top_off,
            theme_mode: cat.theme_mode,
            theme_system: cat.theme_system,
            theme_light: cat.theme_light,
            theme_dark: cat.theme_dark,
            language: cat.language,
            update: cat.update,
            update_idle: cat.update_idle,
            update_checking: cat.update_checking,
            update_available: cat.update_available,
            update_downloading: cat.update_downloading,
            update_ready: cat.update_ready,
            update_error: cat.update_error,
            pin_to_title_bar: cat.pin_to_title_bar,
            unpin_from_title_bar: cat.unpin_from_title_bar,
            manage_toolbar_actions: cat.manage_toolbar_actions,
            reset_pinned_to_defaults: cat.reset_pinned_to_defaults,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TitleBarOverflowSubmenu {
    #[default]
    None,
    Language,
    UpdateCheck,
}

pub const TITLE_BAR_SUBMENU_GAP: f32 = 6.0;

#[must_use]
pub fn compute_title_bar_submenu_rect(
    parent_rect: unbound_math::Rect,
    anchor_row_y: f32,
    submenu_width: f32,
    submenu_height: f32,
    viewport: unbound_math::Rect,
) -> unbound_math::Rect {
    let w = submenu_width
        .max(120.0)
        .min((viewport.width() - 16.0).max(120.0));
    let h = submenu_height
        .max(80.0)
        .min((viewport.height() - 16.0).max(80.0));
    let right_x = parent_rect.max().x + TITLE_BAR_SUBMENU_GAP;
    let left_x = parent_rect.origin.x - TITLE_BAR_SUBMENU_GAP - w;
    let x = if right_x + w <= viewport.max().x - 8.0 {
        right_x
    } else {
        left_x.max(viewport.origin.x + 8.0)
    };
    let min_y = viewport.origin.y + 8.0;
    let max_y = (viewport.max().y - 8.0 - h).max(min_y);
    let y = anchor_row_y.clamp(min_y, max_y);
    unbound_math::Rect::new(x, y, w, h)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleBarUpdatePopoverModel {
    pub title: String,
    pub summary: String,
    pub check_now_label: String,
    pub open_page_label: String,
    pub is_busy: bool,
}

#[must_use]
pub fn build_title_bar_update_popover_model(
    locale: Locale,
    state: &TitleBarUpdateState,
) -> TitleBarUpdatePopoverModel {
    let cat = crate::i18n::catalogs::title_bar_actions::TitleBarActionsCatalog::for_locale(locale);
    let (summary, is_busy) = match state {
        TitleBarUpdateState::Idle => (cat.update_popover_idle.to_owned(), false),
        TitleBarUpdateState::Checking => (cat.update_popover_checking.to_owned(), true),
        TitleBarUpdateState::Available { version } => {
            (cat.fmt_update_popover_available(version), false)
        }
        TitleBarUpdateState::Downloading { percent } => {
            (cat.fmt_update_popover_downloading(*percent), true)
        }
        TitleBarUpdateState::ReadyToRestart { version } => {
            (cat.fmt_update_popover_ready(version), false)
        }
        TitleBarUpdateState::Error { message } => (cat.fmt_update_popover_error(message), false),
    };
    TitleBarUpdatePopoverModel {
        title: cat.update_popover_title.to_owned(),
        summary,
        check_now_label: cat.update_popover_check_now.to_owned(),
        open_page_label: cat.update_popover_open_page.to_owned(),
        is_busy,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TitleBarActionsState {
    pinned_ids: Vec<String>,
    initialized: bool,
    pub popover_open: bool,
    pub language_dropdown_open: bool,
    pub active_submenu: TitleBarOverflowSubmenu,
    pub context_menu_target: Option<String>,
}

impl TitleBarActionsState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn init_defaults_if_needed(&mut self, items: &[TitleBarActionItem]) {
        if self.initialized {
            return;
        }
        self.reset_pinned_to_defaults(items);
    }

    pub fn reset_pinned_to_defaults(&mut self, items: &[TitleBarActionItem]) {
        self.pinned_ids.clear();
        for item in items {
            if item.pinned_by_default && !self.pinned_ids.iter().any(|id| id == &item.id) {
                self.pinned_ids.push(item.id.clone());
            }
        }
        self.initialized = true;
    }

    #[must_use]
    pub fn is_pinned(&self, id: &str) -> bool {
        self.pinned_ids.iter().any(|entry| entry == id)
    }

    pub fn set_pinned(&mut self, id: &str, pinned: bool) {
        self.initialized = true;
        if pinned {
            if !self.is_pinned(id) {
                self.pinned_ids.push(id.to_owned());
            }
        } else {
            self.pinned_ids.retain(|entry| entry != id);
        }
    }

    pub fn toggle_pin(&mut self, id: &str) -> bool {
        let next = !self.is_pinned(id);
        self.set_pinned(id, next);
        next
    }

    #[must_use]
    pub fn pinned_items<'a>(&self, items: &'a [TitleBarActionItem]) -> Vec<&'a TitleBarActionItem> {
        items
            .iter()
            .filter(|item| self.is_pinned(&item.id))
            .collect()
    }

    #[must_use]
    pub fn export_pinned_ids(&self) -> Vec<String> {
        self.pinned_ids.clone()
    }

    pub fn import_pinned_ids(&mut self, ids: impl IntoIterator<Item = String>) {
        self.pinned_ids.clear();
        for id in ids {
            if !id.is_empty() && !self.pinned_ids.iter().any(|existing| existing == &id) {
                self.pinned_ids.push(id);
            }
        }
        self.initialized = true;
    }

    pub fn toggle_popover(&mut self) {
        self.popover_open = !self.popover_open;
        if !self.popover_open {
            self.language_dropdown_open = false;
            self.active_submenu = TitleBarOverflowSubmenu::None;
        }
        self.context_menu_target = None;
    }

    pub fn close_popover(&mut self) {
        self.popover_open = false;
        self.language_dropdown_open = false;
        self.active_submenu = TitleBarOverflowSubmenu::None;
    }

    pub fn toggle_language_dropdown(&mut self) {
        if self.active_submenu == TitleBarOverflowSubmenu::Language {
            self.active_submenu = TitleBarOverflowSubmenu::None;
            self.language_dropdown_open = false;
        } else {
            self.active_submenu = TitleBarOverflowSubmenu::Language;
            self.language_dropdown_open = true;
        }
    }

    pub fn toggle_update_popover(&mut self) {
        if self.active_submenu == TitleBarOverflowSubmenu::UpdateCheck {
            self.active_submenu = TitleBarOverflowSubmenu::None;
        } else {
            self.active_submenu = TitleBarOverflowSubmenu::UpdateCheck;
            self.language_dropdown_open = false;
        }
    }

    pub fn close_submenu(&mut self) {
        self.active_submenu = TitleBarOverflowSubmenu::None;
        self.language_dropdown_open = false;
    }

    #[must_use]
    pub const fn active_submenu(&self) -> TitleBarOverflowSubmenu {
        self.active_submenu
    }

    pub fn open_context_menu(&mut self, id: impl Into<String>) {
        self.context_menu_target = Some(id.into());
        self.popover_open = false;
        self.language_dropdown_open = false;
        self.active_submenu = TitleBarOverflowSubmenu::None;
    }

    pub fn close_context_menu(&mut self) {
        self.context_menu_target = None;
    }

    #[must_use]
    pub fn context_menu_pin_label(&self, id: &str, locale: Locale) -> &'static str {
        let labels = TitleBarActionsLabels::for_locale(locale);
        if self.is_pinned(id) {
            labels.unpin_from_title_bar
        } else {
            labels.pin_to_title_bar
        }
    }

    #[must_use]
    pub fn is_pinned_default(&self, items: &[TitleBarActionItem]) -> bool {
        let mut default_ids: Vec<&str> = Vec::new();
        for item in items {
            if item.pinned_by_default && !default_ids.contains(&item.id.as_str()) {
                default_ids.push(item.id.as_str());
            }
        }
        self.pinned_ids.len() == default_ids.len()
            && default_ids
                .iter()
                .all(|default_id| self.is_pinned(default_id))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TitleBarActionsStripLayout {
    pub pinned_rects: Vec<(String, Rect)>,
    pub more_button_rect: Rect,
    pub bounds: Rect,
}

#[must_use]
pub fn compute_title_bar_actions_strip_layout(
    right_edge: f32,
    bar_top: f32,
    bar_height: f32,
    items: &[TitleBarActionItem],
    state: &TitleBarActionsState,
) -> TitleBarActionsStripLayout {
    let size = TITLE_BAR_ACTION_BUTTON_SIZE.min(bar_height.max(0.0));
    let top = bar_top + (bar_height - size).max(0.0) * 0.5;
    let more_x = right_edge - size;
    let more_button_rect = Rect::new(more_x, top, size, size);

    let pinned = state.pinned_items(items);
    let mut pinned_rects = Vec::with_capacity(pinned.len());
    let mut cursor_right = more_x - TITLE_BAR_ACTION_GAP;
    for item in pinned.iter().rev() {
        let x = cursor_right - size;
        pinned_rects.push((item.id.clone(), Rect::new(x, top, size, size)));
        cursor_right = x - TITLE_BAR_ACTION_GAP;
    }
    pinned_rects.reverse();

    let left = pinned_rects
        .first()
        .map_or(more_x, |(_, rect)| rect.origin.x);
    let bounds = Rect::new(left, top, (right_edge - left).max(0.0), size);
    TitleBarActionsStripLayout {
        pinned_rects,
        more_button_rect,
        bounds,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TitleBarOverflowRowLayout {
    pub id: String,
    pub row_rect: Rect,
    pub icon_rect: Rect,
    pub pin_button_rect: Rect,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TitleBarOverflowPopoverLayout {
    pub bounds: Rect,
    pub header_rect: Rect,
    pub rows: Vec<TitleBarOverflowRowLayout>,
}

#[must_use]
pub fn compute_title_bar_overflow_popover_layout(
    anchor: Rect,
    items: &[TitleBarActionItem],
    state: &TitleBarActionsState,
) -> TitleBarOverflowPopoverLayout {
    let width = TITLE_BAR_OVERFLOW_POPOVER_WIDTH;
    let total_height = TITLE_BAR_OVERFLOW_HEADER_HEIGHT
        + TITLE_BAR_OVERFLOW_PADDING * 2.0
        + items.len() as f32 * TITLE_BAR_OVERFLOW_ROW_HEIGHT;
    let origin_x = (anchor.origin.x + anchor.width() - width).max(0.0);
    let origin_y = anchor.origin.y + anchor.height() + 4.0;
    let bounds = Rect::new(origin_x, origin_y, width, total_height);
    let header_rect = Rect::new(origin_x, origin_y, width, TITLE_BAR_OVERFLOW_HEADER_HEIGHT);

    let mut rows = Vec::with_capacity(items.len());
    let mut y = origin_y + TITLE_BAR_OVERFLOW_HEADER_HEIGHT + TITLE_BAR_OVERFLOW_PADDING;
    for item in items {
        let row_rect = Rect::new(origin_x, y, width, TITLE_BAR_OVERFLOW_ROW_HEIGHT);
        let icon_rect = Rect::new(
            origin_x + TITLE_BAR_OVERFLOW_ROW_PADDING_X,
            y + (TITLE_BAR_OVERFLOW_ROW_HEIGHT - TITLE_BAR_OVERFLOW_ICON_SIZE) * 0.5,
            TITLE_BAR_OVERFLOW_ICON_SIZE,
            TITLE_BAR_OVERFLOW_ICON_SIZE,
        );
        let pin_button_rect = Rect::new(
            origin_x + width
                - TITLE_BAR_OVERFLOW_ROW_PADDING_X
                - TITLE_BAR_OVERFLOW_PIN_BUTTON_SIZE,
            y + (TITLE_BAR_OVERFLOW_ROW_HEIGHT - TITLE_BAR_OVERFLOW_PIN_BUTTON_SIZE) * 0.5,
            TITLE_BAR_OVERFLOW_PIN_BUTTON_SIZE,
            TITLE_BAR_OVERFLOW_PIN_BUTTON_SIZE,
        );
        rows.push(TitleBarOverflowRowLayout {
            id: item.id.clone(),
            row_rect,
            icon_rect,
            pin_button_rect,
            pinned: state.is_pinned(&item.id),
        });
        y += TITLE_BAR_OVERFLOW_ROW_HEIGHT;
    }

    TitleBarOverflowPopoverLayout {
        bounds,
        header_rect,
        rows,
    }
}

#[must_use]
pub fn a11y_node_for_more_button(rect: Rect, locale: Locale, popover_open: bool) -> A11yNode {
    let labels = TitleBarActionsLabels::for_locale(locale);
    A11yNode::new(Role::Button, labels.more_tooltip, rect).expanded(popover_open)
}

#[must_use]
pub fn a11y_node_for_action_button(item: &TitleBarActionItem, rect: Rect) -> A11yNode {
    let name = match &item.subtitle {
        Some(sub) if !sub.is_empty() => format!("{} ({sub})", item.label),
        _ => item.label.clone(),
    };
    let mut node = A11yNode::new(Role::Button, name, rect).disabled(!item.enabled);
    if matches!(item.kind, TitleBarActionKind::AlwaysOnTop) {
        node = node.with_toggled(if item.active {
            Toggled::True
        } else {
            Toggled::False
        });
    }
    node
}

#[must_use]
pub fn a11y_node_for_pin_button(
    item: &TitleBarActionItem,
    rect: Rect,
    pinned: bool,
    locale: Locale,
) -> A11yNode {
    let labels = TitleBarActionsLabels::for_locale(locale);
    let action_label = if pinned {
        labels.unpin_from_title_bar
    } else {
        labels.pin_to_title_bar
    };
    A11yNode::new(
        Role::Button,
        format!("{}: {}", action_label, item.label),
        rect,
    )
    .with_toggled(if pinned {
        Toggled::True
    } else {
        Toggled::False
    })
}

pub const TITLE_BAR_CTX_ID_TRIGGER_PREFIX: &str = "title_bar.trigger:";
pub const TITLE_BAR_CTX_ID_TOGGLE_PIN_PREFIX: &str = "title_bar.toggle_pin:";
pub const TITLE_BAR_CTX_ID_OPEN_OVERFLOW: &str = "title_bar.open_overflow";
pub const TITLE_BAR_CTX_ID_RESET_DEFAULTS: &str = "title_bar.reset_defaults";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TitleBarActionContextCommand {
    TriggerAction(String),
    TogglePin(String),
    OpenOverflowMenu,
    ResetPinnedToDefaults,
}

impl TitleBarActionContextCommand {
    #[must_use]
    pub fn menu_item_id(&self) -> MenuItemId {
        match self {
            Self::TriggerAction(id) => MenuItemId(format!("{TITLE_BAR_CTX_ID_TRIGGER_PREFIX}{id}")),
            Self::TogglePin(id) => MenuItemId(format!("{TITLE_BAR_CTX_ID_TOGGLE_PIN_PREFIX}{id}")),
            Self::OpenOverflowMenu => MenuItemId(TITLE_BAR_CTX_ID_OPEN_OVERFLOW.to_owned()),
            Self::ResetPinnedToDefaults => MenuItemId(TITLE_BAR_CTX_ID_RESET_DEFAULTS.to_owned()),
        }
    }

    #[must_use]
    pub fn from_menu_item_id(id: &MenuItemId) -> Option<Self> {
        let raw = id.0.as_str();
        if let Some(target_id) = raw.strip_prefix(TITLE_BAR_CTX_ID_TRIGGER_PREFIX) {
            return (!target_id.is_empty()).then(|| Self::TriggerAction(target_id.to_owned()));
        }
        if let Some(target_id) = raw.strip_prefix(TITLE_BAR_CTX_ID_TOGGLE_PIN_PREFIX) {
            return (!target_id.is_empty()).then(|| Self::TogglePin(target_id.to_owned()));
        }
        match raw {
            TITLE_BAR_CTX_ID_OPEN_OVERFLOW => Some(Self::OpenOverflowMenu),
            TITLE_BAR_CTX_ID_RESET_DEFAULTS => Some(Self::ResetPinnedToDefaults),
            _ => None,
        }
    }
}

#[must_use]
pub fn build_title_bar_action_context_menu(
    target: &TitleBarActionItem,
    all_items: &[TitleBarActionItem],
    state: &TitleBarActionsState,
    locale: Locale,
) -> Vec<MenuItem> {
    let labels = TitleBarActionsLabels::for_locale(locale);
    let pinned = state.is_pinned(&target.id);
    let is_default = state.is_pinned_default(all_items);

    let (pin_label, pin_icon) = if pinned {
        (labels.unpin_from_title_bar, FluentIcon::Unpin)
    } else {
        (labels.pin_to_title_bar, FluentIcon::Pin)
    };

    vec![
        MenuItem::action(target.label.clone())
            .with_id(TitleBarActionContextCommand::TriggerAction(target.id.clone()).menu_item_id())
            .with_widget_icon(WidgetIcon::fluent(target.icon))
            .with_disabled(!target.enabled),
        MenuItem::separator(),
        MenuItem::action(pin_label)
            .with_id(TitleBarActionContextCommand::TogglePin(target.id.clone()).menu_item_id())
            .with_widget_icon(WidgetIcon::fluent(pin_icon)),
        MenuItem::action(labels.manage_toolbar_actions)
            .with_id(TitleBarActionContextCommand::OpenOverflowMenu.menu_item_id())
            .with_widget_icon(WidgetIcon::fluent(FluentIcon::MoreHorizontal)),
        MenuItem::action(labels.reset_pinned_to_defaults)
            .with_id(TitleBarActionContextCommand::ResetPinnedToDefaults.menu_item_id())
            .with_widget_icon(WidgetIcon::fluent(FluentIcon::Refresh))
            .with_disabled(is_default),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_icons::IconSource;

    fn sample_items(locale: Locale) -> Vec<TitleBarActionItem> {
        TitleBarActionsConfig::default().build_items(
            locale,
            false,
            ThemePreference::System,
            ThemeKind::Dark,
            &TitleBarUpdateState::Idle,
        )
    }

    fn assert_monochrome_fluent(icon: &WidgetIcon, expected: FluentIcon) {
        match icon {
            WidgetIcon::Source(IconSource::Fluent { icon, .. }) => {
                assert_eq!(*icon, expected);
            }
            other => panic!("expected monochrome FluentIcon::{expected:?}, got {other:?}"),
        }
    }

    #[test]
    fn context_menu_labels_cover_all_seven_locales_and_are_non_empty() {
        assert_eq!(Locale::ALL.len(), 7);
        for locale in Locale::ALL {
            let labels = TitleBarActionsLabels::for_locale(locale);
            assert!(
                !labels.manage_toolbar_actions.trim().is_empty(),
                "manage_toolbar_actions empty for {locale:?}"
            );
            assert!(
                !labels.reset_pinned_to_defaults.trim().is_empty(),
                "reset_pinned_to_defaults empty for {locale:?}"
            );
            assert!(
                !labels.pin_to_title_bar.trim().is_empty(),
                "pin_to_title_bar empty for {locale:?}"
            );
            assert!(
                !labels.unpin_from_title_bar.trim().is_empty(),
                "unpin_from_title_bar empty for {locale:?}"
            );
        }
    }

    #[test]
    fn context_menu_command_roundtrips_menu_item_ids() {
        let cases = [
            TitleBarActionContextCommand::TriggerAction(TITLE_BAR_ACTION_ALWAYS_ON_TOP.to_owned()),
            TitleBarActionContextCommand::TogglePin(TITLE_BAR_ACTION_THEME_MODE.to_owned()),
            TitleBarActionContextCommand::OpenOverflowMenu,
            TitleBarActionContextCommand::ResetPinnedToDefaults,
        ];
        for cmd in cases {
            let id = cmd.menu_item_id();
            assert_eq!(
                TitleBarActionContextCommand::from_menu_item_id(&id),
                Some(cmd)
            );
        }
        assert_eq!(
            TitleBarActionContextCommand::from_menu_item_id(&MenuItemId("unknown.cmd".to_owned())),
            None
        );
        assert_eq!(
            TitleBarActionContextCommand::from_menu_item_id(&MenuItemId(
                TITLE_BAR_CTX_ID_TRIGGER_PREFIX.to_owned()
            )),
            None
        );
        assert_eq!(
            TitleBarActionContextCommand::from_menu_item_id(&MenuItemId(
                TITLE_BAR_CTX_ID_TOGGLE_PIN_PREFIX.to_owned()
            )),
            None
        );
    }

    #[test]
    fn context_menu_pinned_default_state_disables_reset_and_uses_unpin() {
        let items = sample_items(Locale::ZhCn);
        let mut state = TitleBarActionsState::new();
        state.init_defaults_if_needed(&items);
        assert!(state.is_pinned_default(&items));

        let labels = TitleBarActionsLabels::for_locale(Locale::ZhCn);
        let menu = build_title_bar_action_context_menu(&items[0], &items, &state, Locale::ZhCn);
        assert_eq!(menu.len(), 5);

        assert_eq!(menu[0].label, items[0].label);
        assert!(!menu[0].disabled);
        assert_monochrome_fluent(&menu[0].widget_icon, items[0].icon);
        assert_eq!(
            menu[0]
                .id
                .as_ref()
                .and_then(TitleBarActionContextCommand::from_menu_item_id),
            Some(TitleBarActionContextCommand::TriggerAction(
                TITLE_BAR_ACTION_ALWAYS_ON_TOP.to_owned()
            ))
        );

        assert!(menu[1].separator);

        assert_eq!(menu[2].label, labels.unpin_from_title_bar);
        assert!(!menu[2].disabled);
        assert_monochrome_fluent(&menu[2].widget_icon, FluentIcon::Unpin);
        assert_eq!(
            menu[2]
                .id
                .as_ref()
                .and_then(TitleBarActionContextCommand::from_menu_item_id),
            Some(TitleBarActionContextCommand::TogglePin(
                TITLE_BAR_ACTION_ALWAYS_ON_TOP.to_owned()
            ))
        );

        assert_eq!(menu[3].label, labels.manage_toolbar_actions);
        assert!(!menu[3].disabled);
        assert_monochrome_fluent(&menu[3].widget_icon, FluentIcon::MoreHorizontal);
        assert_eq!(
            menu[3]
                .id
                .as_ref()
                .and_then(TitleBarActionContextCommand::from_menu_item_id),
            Some(TitleBarActionContextCommand::OpenOverflowMenu)
        );

        assert_eq!(menu[4].label, labels.reset_pinned_to_defaults);
        assert!(menu[4].disabled);
        assert_monochrome_fluent(&menu[4].widget_icon, FluentIcon::Refresh);
        assert_eq!(
            menu[4]
                .id
                .as_ref()
                .and_then(TitleBarActionContextCommand::from_menu_item_id),
            Some(TitleBarActionContextCommand::ResetPinnedToDefaults)
        );
    }

    #[test]
    fn context_menu_unpinned_non_default_enables_reset_and_respects_disabled_target() {
        let mut items = sample_items(Locale::EnUs);
        items[1].enabled = false;

        let mut state = TitleBarActionsState::new();
        state.init_defaults_if_needed(&items);
        state.set_pinned(TITLE_BAR_ACTION_ALWAYS_ON_TOP, false);
        assert!(!state.is_pinned_default(&items));

        let labels = TitleBarActionsLabels::for_locale(Locale::EnUs);
        let menu = build_title_bar_action_context_menu(&items[1], &items, &state, Locale::EnUs);
        assert_eq!(menu.len(), 5);

        assert!(menu[0].disabled);
        assert_monochrome_fluent(&menu[0].widget_icon, items[1].icon);
        assert_eq!(menu[2].label, labels.pin_to_title_bar);
        assert_monochrome_fluent(&menu[2].widget_icon, FluentIcon::Pin);
        assert!(!menu[4].disabled);
        assert_monochrome_fluent(&menu[4].widget_icon, FluentIcon::Refresh);
    }

    #[test]
    fn always_on_top_uses_distinct_icons_and_submenu_flips_cleanly() {
        let cfg = TitleBarActionsConfig::default();
        let off = cfg.build_items(
            Locale::ZhCn,
            false,
            ThemePreference::System,
            ThemeKind::Dark,
            &TitleBarUpdateState::Idle,
        );
        let on = cfg.build_items(
            Locale::ZhCn,
            true,
            ThemePreference::System,
            ThemeKind::Dark,
            &TitleBarUpdateState::Idle,
        );
        let pin_off = off
            .iter()
            .find(|i| i.id == TITLE_BAR_ACTION_ALWAYS_ON_TOP)
            .unwrap();
        let pin_on = on
            .iter()
            .find(|i| i.id == TITLE_BAR_ACTION_ALWAYS_ON_TOP)
            .unwrap();
        assert_eq!(pin_off.icon, FluentIcon::Pin);
        assert_eq!(pin_on.icon, FluentIcon::Unpin);

        let parent = unbound_math::Rect::new(980.0, 44.0, 260.0, 320.0);
        let viewport = unbound_math::Rect::new(0.0, 0.0, 1280.0, 720.0);
        let sub = compute_title_bar_submenu_rect(parent, 120.0, 220.0, 200.0, viewport);
        assert!(sub.origin.x + sub.width() <= parent.origin.x);
        assert!(sub.origin.x >= 0.0);

        let update_model = build_title_bar_update_popover_model(
            Locale::ZhCn,
            &TitleBarUpdateState::Available {
                version: "2.3.0".to_owned(),
            },
        );
        assert!(update_model.summary.contains("2.3.0"));
        assert!(!update_model.open_page_label.is_empty());
        assert!(!update_model.check_now_label.is_empty());
    }

    #[test]
    fn update_popover_model_localizes_all_seven_locales_without_raw_key_leak() {
        let states = [
            TitleBarUpdateState::Idle,
            TitleBarUpdateState::Checking,
            TitleBarUpdateState::Available {
                version: "2.4.0".to_owned(),
            },
            TitleBarUpdateState::Downloading { percent: 65 },
            TitleBarUpdateState::ReadyToRestart {
                version: "2.4.0".to_owned(),
            },
            TitleBarUpdateState::Error {
                message: "timeout".to_owned(),
            },
        ];

        for locale in Locale::ALL {
            for state in &states {
                let model = build_title_bar_update_popover_model(locale, state);
                for text in [
                    model.title.as_str(),
                    model.summary.as_str(),
                    model.check_now_label.as_str(),
                    model.open_page_label.as_str(),
                ] {
                    assert!(
                        !text.trim().is_empty(),
                        "empty text for {locale:?} {state:?}"
                    );
                    for leaked in ["{version}", "{percent}", "{message}", "update_popover_"] {
                        assert!(
                            !text.contains(leaked),
                            "raw key/placeholder `{leaked}` leaked for {locale:?}: {text}"
                        );
                    }
                }
                match state {
                    TitleBarUpdateState::Available { version }
                    | TitleBarUpdateState::ReadyToRestart { version } => {
                        assert!(model.summary.contains(version));
                        assert!(!model.is_busy);
                    }
                    TitleBarUpdateState::Downloading { percent } => {
                        assert!(model.summary.contains(&percent.to_string()));
                        assert!(model.is_busy);
                    }
                    TitleBarUpdateState::Error { message } => {
                        assert!(model.summary.contains(message));
                        assert!(!model.is_busy);
                    }
                    TitleBarUpdateState::Checking => assert!(model.is_busy),
                    TitleBarUpdateState::Idle => assert!(!model.is_busy),
                }
            }
            if locale != Locale::EnUs {
                let localized =
                    build_title_bar_update_popover_model(locale, &TitleBarUpdateState::Idle);
                let english =
                    build_title_bar_update_popover_model(Locale::EnUs, &TitleBarUpdateState::Idle);
                assert_ne!(localized.title, english.title);
                assert_ne!(localized.summary, english.summary);
                assert_ne!(localized.check_now_label, english.check_now_label);
                assert_ne!(localized.open_page_label, english.open_page_label);
            }
        }
    }
}
