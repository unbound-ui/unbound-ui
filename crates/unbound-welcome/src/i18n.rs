use std::borrow::Cow;

use unbound_i18n::Locale;

include!(concat!(env!("OUT_DIR"), "/welcome_i18n_generated.rs"));

impl Default for WelcomeStrings {
    fn default() -> Self {
        Self::en_us()
    }
}

impl WelcomeStrings {
    #[must_use]
    pub fn en_us() -> Self {
        Self::for_locale(Locale::EnUs)
    }

    #[must_use]
    pub fn zh_cn() -> Self {
        Self::for_locale(Locale::ZhCn)
    }

    #[must_use]
    pub fn with_page_landmark_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.page_landmark_label = label.into();
        self
    }

    #[must_use]
    pub fn with_quick_actions_title(mut self, title: impl Into<Cow<'static, str>>) -> Self {
        self.quick_actions_title = title.into();
        self
    }

    #[must_use]
    pub fn with_show_on_startup_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.show_on_startup_label = label.into();
        self
    }

    #[must_use]
    pub fn with_primary_action_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.primary_action_label = label.into();
        self
    }

    #[must_use]
    pub fn with_secondary_action_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.secondary_action_label = label.into();
        self
    }

    #[must_use]
    pub fn with_close_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.close_label = label.into();
        self
    }

    #[must_use]
    pub fn with_back_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.back_label = label.into();
        self
    }

    #[must_use]
    pub fn with_next_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.next_label = label.into();
        self
    }

    #[must_use]
    pub fn with_finish_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.finish_label = label.into();
        self
    }
}
