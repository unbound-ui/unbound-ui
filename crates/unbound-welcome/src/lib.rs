pub mod event;
pub mod i18n;
pub mod model;
pub mod state;
pub mod view;

#[cfg(test)]
mod tests;

pub use event::{
    WELCOME_CLOSE_BUTTON_KEY, WELCOME_PRIMARY_ACTION_KEY, WELCOME_RECENT_CLEAR_ALL_KEY,
    WELCOME_RECENT_DISMISS_UNDO_KEY, WELCOME_RECENT_UNDO_KEY, WELCOME_SECONDARY_ACTION_KEY,
    WELCOME_SHOW_ON_STARTUP_KEY, WELCOME_WIZARD_FINISH_KEY, WELCOME_WIZARD_NEXT_KEY,
    WELCOME_WIZARD_PREV_KEY, WelcomeActionDecoder, WelcomeEvent, apply_welcome_event,
    decode_action_key, encode_action_key,
};
pub use i18n::WelcomeStrings;
pub use model::{
    WelcomeBadgeTone, WelcomeCardInteraction, WelcomeCardItem, WelcomeFooterConfig, WelcomeHero,
    WelcomeLayoutMode, WelcomePageModel, WelcomeQuickAction, WelcomeRecentItem, WelcomeSection,
    WelcomeStep, WelcomeStepLink,
};
pub use state::{WELCOME_SCROLL_PERSIST_KEY, WelcomeRecentUndoBuffer, WelcomeViewState};
pub use view::{
    DEFAULT_WELCOME_MAX_WIDTH_STANDALONE, DEFAULT_WELCOME_MAX_WIDTH_TAB,
    DEFAULT_WELCOME_MAX_WIDTH_WIZARD, DEFAULT_WELCOME_TWO_COLUMN_BREAKPOINT, NoopWelcomeHooks,
    WelcomeRenderHooks, WelcomeViewConfig, render_welcome_view, resolve_welcome_columns,
};
