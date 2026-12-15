//! lang-allow: 内置中英双语开始页默认文案
//! 开始页内置中英双语（`en-US` / `zh-CN`）本地化文案表，支持宿主按需覆写任意词条。

use std::borrow::Cow;

use unbound_app::i18n::Locale;

/// 开始页本地化默认词条集合。
///
/// 内置词条使用零堆分配的 [`Cow::Borrowed`]，同时允许宿主通过 builder 方法
/// 按需覆写任意单个词条。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WelcomeStrings {
    /// 开始页主无障碍地标区域标签。
    pub page_landmark_label: Cow<'static, str>,
    /// 顶部品牌 Hero 区块无障碍标签。
    pub hero_landmark_label: Cow<'static, str>,
    /// 引导分组内容区无障碍标签。
    pub sections_landmark_label: Cow<'static, str>,
    /// 快捷操作区默认标题。
    pub quick_actions_title: Cow<'static, str>,
    /// 「下次启动时显示」默认勾选标签。
    pub show_on_startup_label: Cow<'static, str>,
    /// 底部主操作按钮默认标签。
    pub primary_action_label: Cow<'static, str>,
    /// 底部次操作按钮默认标签。
    pub secondary_action_label: Cow<'static, str>,
    /// 跳过引导按钮默认标签。
    pub skip_label: Cow<'static, str>,
    /// 向导「上一步」按钮默认标签。
    pub back_label: Cow<'static, str>,
    /// 向导「下一步」按钮默认标签。
    pub next_label: Cow<'static, str>,
    /// 向导末步「开始使用」完成按钮默认标签。
    pub finish_label: Cow<'static, str>,
    /// 完成引导按钮默认标签。
    pub done_label: Cow<'static, str>,
    /// 关闭按钮默认标签。
    pub close_label: Cow<'static, str>,
    /// 折叠分组展开提示文案。
    pub expand_section_label: Cow<'static, str>,
    /// 折叠分组收起提示文案。
    pub collapse_section_label: Cow<'static, str>,
    /// 卡片开关开启状态文案。
    pub toggle_on: Cow<'static, str>,
    /// 卡片开关关闭状态文案。
    pub toggle_off: Cow<'static, str>,
}

impl Default for WelcomeStrings {
    fn default() -> Self {
        Self::en_us()
    }
}

impl WelcomeStrings {
    /// 返回内置英文（`en-US`）默认文案集。
    #[must_use]
    pub const fn en_us() -> Self {
        Self {
            page_landmark_label: Cow::Borrowed("Onboarding"),
            hero_landmark_label: Cow::Borrowed("Introduction"),
            sections_landmark_label: Cow::Borrowed("Getting started"),
            quick_actions_title: Cow::Borrowed("Quick actions"),
            show_on_startup_label: Cow::Borrowed("Show onboarding on startup"),
            primary_action_label: Cow::Borrowed("Get started"),
            secondary_action_label: Cow::Borrowed("Skip"),
            skip_label: Cow::Borrowed("Skip"),
            back_label: Cow::Borrowed("Back"),
            next_label: Cow::Borrowed("Next"),
            finish_label: Cow::Borrowed("Get started"),
            done_label: Cow::Borrowed("Done"),
            close_label: Cow::Borrowed("Close"),
            expand_section_label: Cow::Borrowed("Expand section"),
            collapse_section_label: Cow::Borrowed("Collapse section"),
            toggle_on: Cow::Borrowed("On"),
            toggle_off: Cow::Borrowed("Off"),
        }
    }

    /// 返回内置简体中文（`zh-CN`）默认文案集。
    #[must_use]
    pub const fn zh_cn() -> Self {
        Self {
            page_landmark_label: Cow::Borrowed("引导页"),
            hero_landmark_label: Cow::Borrowed("欢迎介绍"),
            sections_landmark_label: Cow::Borrowed("快速上手"),
            quick_actions_title: Cow::Borrowed("快捷操作"),
            show_on_startup_label: Cow::Borrowed("下次启动时显示引导页"),
            primary_action_label: Cow::Borrowed("开始使用"),
            secondary_action_label: Cow::Borrowed("跳过引导"),
            skip_label: Cow::Borrowed("跳过引导"),
            back_label: Cow::Borrowed("上一步"),
            next_label: Cow::Borrowed("下一步"),
            finish_label: Cow::Borrowed("开始使用"),
            done_label: Cow::Borrowed("完成"),
            close_label: Cow::Borrowed("关闭"),
            expand_section_label: Cow::Borrowed("展开分组"),
            collapse_section_label: Cow::Borrowed("收起分组"),
            toggle_on: Cow::Borrowed("开"),
            toggle_off: Cow::Borrowed("关"),
        }
    }

    /// 按 [`Locale`] 选择内置双语默认文案集。
    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::ZhCn | Locale::ZhTw => Self::zh_cn(),
            Locale::EnUs | Locale::JaJp | Locale::KoKr | Locale::DeDe | Locale::FrFr => {
                Self::en_us()
            }
        }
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
