//! 布局阅读方向（LTR / RTL）与标签判定。

use crate::tag::primary_subtag_raw;

/// 当前激活区域的布局阅读方向。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayoutDirection {
    /// 从左到右（例如 `en-US`、`zh-CN`）。
    #[default]
    Ltr,
    /// 从右到左（例如 `ar-SA`、`he-IL`）。
    Rtl,
}

/// 根据 BCP-47 语言标签判定是否使用从右到左（RTL）书写方向（零堆分配）。
#[must_use]
pub fn is_rtl_tag(tag: &str) -> bool {
    let Some(primary) = primary_subtag_raw(tag) else {
        return false;
    };
    const RTL_PRIMARIES: [&str; 9] = ["ar", "he", "fa", "ur", "iw", "ps", "sd", "ug", "yi"];
    RTL_PRIMARIES
        .iter()
        .any(|rtl| primary.eq_ignore_ascii_case(rtl))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_rtl_and_ltr_tags() {
        for rtl in [
            "ar",
            "ar-SA",
            "AR_eg.UTF-8",
            "he-IL",
            "fa-IR",
            "ur-PK",
            "iw",
            "ps-AF",
            "ug_CN",
        ] {
            assert!(is_rtl_tag(rtl), "{rtl} should be RTL");
        }
        for ltr in [
            "en-US", "zh-CN", "zh-TW", "ja-JP", "ko-KR", "de-DE", "fr-FR", "C", "POSIX", "", "---",
            "ar\0SA",
        ] {
            assert!(!is_rtl_tag(ltr), "{ltr} should be LTR");
        }
    }
}
