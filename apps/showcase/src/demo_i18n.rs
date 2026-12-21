//! lang-allow: showcase 演示页私有双语内联辅助（严禁导出至任何 `crates/*` 公共 API）
//!
//! 仅用于隔离 `apps/showcase` 演示页的存量双语内联调用，替代已从 `unbound_i18n::Locale`
//! 删除的公共 `Locale::pick` 方法。

use unbound_app::Locale;

/// 在英文与中文演示文案之间按语种进行选择（简体/繁体中文返回 `zh`，其余语种返回 `en`）。
#[must_use]
pub(crate) const fn demo_pick<'a>(locale: Locale, en: &'a str, zh: &'a str) -> &'a str {
    if locale.is_zh() { zh } else { en }
}

/// `apps/showcase` 私有的 [`Locale`] 双语演示选择扩展 trait。
pub(crate) trait DemoLocaleExt: Copy {
    /// 仅限演示页使用的双语内联选择辅助方法。
    #[must_use]
    fn demo_pick<'a>(self, en: &'a str, zh: &'a str) -> &'a str;
}

impl DemoLocaleExt for Locale {
    fn demo_pick<'a>(self, en: &'a str, zh: &'a str) -> &'a str {
        demo_pick(self, en, zh)
    }
}

/// 仅限 `apps/showcase` 演示页使用的双语 `LocalizedText` 辅助构造器。
pub(crate) fn demo_bilingual(en: &str, zh: &str) -> unbound_ui::i18n::LocalizedText {
    unbound_ui::i18n::LocalizedText::new(en).with_translation("zh-CN", zh)
}
