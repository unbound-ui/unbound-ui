//! 通用零磁盘 I/O 的 Win11 Fluent 2 开始页子系统。
//!
//! 严格遵循单向隔离与零副作用红线：
//! - 严禁硬编码任何具体下游应用名称、业务逻辑或平台注册表集成；
//! - 全部数据模型（[`model`]）、纯内存视图状态（[`state`]）、强类型事件与动作编解码器
//!   （[`event`]）、内置 7 语种本地化词条表（[`i18n`]）及双布局响应式声明式视图（[`view`]）
//!   均在内存中确定性运行，零磁盘 I/O。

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
