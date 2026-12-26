// lang-allow: showcase 演示页私有双语内联辅助（严禁导出至任何 `crates/*` 公共 API）

use unbound_app::Locale;

#[must_use]
pub(crate) const fn demo_pick<'a>(locale: Locale, en: &'a str, zh: &'a str) -> &'a str {
    if locale.is_zh() { zh } else { en }
}

pub(crate) trait DemoLocaleExt: Copy {
    #[must_use]
    fn demo_pick<'a>(self, en: &'a str, zh: &'a str) -> &'a str;
}

impl DemoLocaleExt for Locale {
    fn demo_pick<'a>(self, en: &'a str, zh: &'a str) -> &'a str {
        demo_pick(self, en, zh)
    }
}

pub(crate) fn demo_bilingual(en: &str, zh: &str) -> unbound_ui::i18n::LocalizedText {
    unbound_ui::i18n::LocalizedText::new(en).with_translation("zh-CN", zh)
}
