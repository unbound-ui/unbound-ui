//! 开始页内置 7 语种本地化文案表（由 `locales/*.toml` 经 `unbound-i18n-codegen` 生成）。
//!
//! 生成的 [`WelcomeStrings`] 字段类型为 [`Cow<'static, str>`]，内置词条零堆分配
//! （[`Cow::Borrowed`]），同时支持宿主通过公有字段或 `with_*` builder 方法按需覆写。

use std::borrow::Cow;

use unbound_i18n::Locale;

include!(concat!(env!("OUT_DIR"), "/welcome_i18n_generated.rs"));

impl Default for WelcomeStrings {
    fn default() -> Self {
        Self::en_us()
    }
}

impl WelcomeStrings {
    /// 返回内置英文（`en-US`）默认文案集。
    #[must_use]
    pub fn en_us() -> Self {
        Self::for_locale(Locale::EnUs)
    }

    /// 返回内置简体中文（`zh-CN`）默认文案集。
    #[must_use]
    pub fn zh_cn() -> Self {
        Self::for_locale(Locale::ZhCn)
    }

    /// 覆写页面主无障碍地标标签。
    #[must_use]
    pub fn with_page_landmark_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.page_landmark_label = label.into();
        self
    }

    /// 覆写快捷操作区默认标题。
    #[must_use]
    pub fn with_quick_actions_title(mut self, title: impl Into<Cow<'static, str>>) -> Self {
        self.quick_actions_title = title.into();
        self
    }

    /// 覆写「下次启动时显示」默认勾选标签。
    #[must_use]
    pub fn with_show_on_startup_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.show_on_startup_label = label.into();
        self
    }

    /// 覆写主操作按钮默认标签。
    #[must_use]
    pub fn with_primary_action_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.primary_action_label = label.into();
        self
    }

    /// 覆写次操作按钮默认标签。
    #[must_use]
    pub fn with_secondary_action_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.secondary_action_label = label.into();
        self
    }

    /// 覆写关闭按钮默认标签。
    #[must_use]
    pub fn with_close_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.close_label = label.into();
        self
    }

    /// 覆写向导「上一步」按钮默认标签。
    #[must_use]
    pub fn with_back_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.back_label = label.into();
        self
    }

    /// 覆写向导「下一步」按钮默认标签。
    #[must_use]
    pub fn with_next_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.next_label = label.into();
        self
    }

    /// 覆写向导末步「开始使用」按钮默认标签。
    #[must_use]
    pub fn with_finish_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.finish_label = label.into();
        self
    }
}
