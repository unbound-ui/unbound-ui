//! `unbound-ui` 门面层通用开始页子系统重导出。
//!
//! 保持零磁盘 I/O 与单向隔离：直接重导出 `unbound-welcome` 全部公开模型、状态、
//! 事件协议、双语词条、扩展钩子与声明式渲染入口，供外部桌面应用单一入口消费。

pub use unbound_welcome::{
    DEFAULT_WELCOME_MAX_WIDTH_STANDALONE, DEFAULT_WELCOME_MAX_WIDTH_TAB,
    DEFAULT_WELCOME_TWO_COLUMN_BREAKPOINT, NoopWelcomeHooks, WELCOME_CLOSE_BUTTON_KEY,
    WELCOME_PRIMARY_ACTION_KEY, WELCOME_RECENT_CLEAR_ALL_KEY, WELCOME_RECENT_DISMISS_UNDO_KEY,
    WELCOME_RECENT_UNDO_KEY, WELCOME_SCROLL_PERSIST_KEY, WELCOME_SECONDARY_ACTION_KEY,
    WELCOME_SHOW_ON_STARTUP_KEY, WelcomeActionDecoder, WelcomeBadgeTone, WelcomeCardInteraction,
    WelcomeCardItem, WelcomeEvent, WelcomeFooterConfig, WelcomeHero, WelcomeLayoutMode,
    WelcomePageModel, WelcomeQuickAction, WelcomeRecentItem, WelcomeRecentUndoBuffer,
    WelcomeRenderHooks, WelcomeSection, WelcomeStrings, WelcomeViewConfig, WelcomeViewState,
    apply_welcome_event, decode_action_key, encode_action_key, render_welcome_view,
    resolve_welcome_columns,
};
