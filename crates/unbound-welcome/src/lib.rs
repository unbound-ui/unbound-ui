//! 通用零磁盘 I/O 的 Win11 Fluent 2 开始页子系统。
//!
//! 严格遵循单向隔离与零副作用红线：
//! - 严禁硬编码任何具体下游应用名称、业务逻辑或平台注册表集成；
//! - 全部数据模型（[`model`]）、纯内存视图状态（[`state`]）、强类型事件与动作编解码器
//!   （[`event`]）及内置中英双语词条表（[`i18n`]）均在内存中确定性运行，零磁盘 I/O。

pub mod event;
pub mod i18n;
pub mod model;
pub mod state;

#[cfg(test)]
mod tests;

pub use event::{
    WELCOME_CLOSE_BUTTON_KEY, WELCOME_PRIMARY_ACTION_KEY, WELCOME_SECONDARY_ACTION_KEY,
    WELCOME_SHOW_ON_STARTUP_KEY, WelcomeActionDecoder, WelcomeEvent, apply_welcome_event,
    decode_action_key, encode_action_key,
};
pub use i18n::WelcomeStrings;
pub use model::{
    WelcomeBadgeTone, WelcomeCardInteraction, WelcomeCardItem, WelcomeFooterConfig, WelcomeHero,
    WelcomeLayoutMode, WelcomePageModel, WelcomeQuickAction, WelcomeSection,
};
pub use state::{WELCOME_SCROLL_PERSIST_KEY, WelcomeViewState};
