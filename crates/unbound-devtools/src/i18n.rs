//! lang-allow: built-in DevTools i18n strings
//! DevTools 面板内置 7 语种（`en-US` / `zh-CN` / `zh-TW` / `ja-JP` / `ko-KR` / `de-DE` / `fr-FR`）本地化文案表。
//!
//! 词条单一真相源位于 `crates/unbound-devtools/locales/*.toml`，由 `build.rs` 调用
//! `unbound-i18n-codegen` 在编译期校验 7 语种完整性与占位符对齐，并生成至 `OUT_DIR`。
//! 面板语言统一使用 [`unbound_i18n::Locale`]，取消原有 `zh-TW -> zh-CN` 压平逻辑。

include!(concat!(env!("OUT_DIR"), "/i18n_generated.rs"));

impl DevToolsStrings {
    /// 将通用 [`unbound_widgets::TreeContextMenuLabel`] 映射为当前语言的菜单文案。
    #[must_use]
    pub fn tree_context_menu_label(&self, label: unbound_widgets::TreeContextMenuLabel) -> String {
        use unbound_widgets::TreeContextMenuLabel;
        match label {
            TreeContextMenuLabel::ExpandNode => self.menu_tree_expand_node.to_owned(),
            TreeContextMenuLabel::CollapseNode => self.menu_tree_collapse_node.to_owned(),
            TreeContextMenuLabel::ExpandSiblings => self.menu_tree_expand_siblings.to_owned(),
            TreeContextMenuLabel::CollapseSiblings => self.menu_tree_collapse_siblings.to_owned(),
            TreeContextMenuLabel::ExpandSubtree => self.menu_tree_expand_subtree.to_owned(),
            TreeContextMenuLabel::CollapseSubtree => self.menu_tree_collapse_subtree.to_owned(),
            TreeContextMenuLabel::ExpandAll => self.menu_tree_expand_all.to_owned(),
            TreeContextMenuLabel::CollapseAll => self.menu_tree_collapse_all.to_owned(),
            TreeContextMenuLabel::ExpandToDepthSubmenu => self.menu_tree_expand_to_depth.to_owned(),
            TreeContextMenuLabel::DepthLevel {
                depth,
                is_deepest_overflow,
            } => {
                if is_deepest_overflow {
                    self.fmt_menu_tree_depth_level_deepest(depth)
                } else {
                    self.fmt_menu_tree_depth_level(depth)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DevToolsStrings;
    use unbound_i18n::Locale;
    use unbound_widgets::TreeContextMenuLabel;

    #[test]
    fn all_seven_locales_populated_and_distinct() {
        let en = DevToolsStrings::for_locale(Locale::EnUs);
        let zh_cn = DevToolsStrings::for_locale(Locale::ZhCn);
        let zh_tw = DevToolsStrings::for_locale(Locale::ZhTw);
        let ja = DevToolsStrings::for_locale(Locale::JaJp);
        let ko = DevToolsStrings::for_locale(Locale::KoKr);
        let de = DevToolsStrings::for_locale(Locale::DeDe);
        let fr = DevToolsStrings::for_locale(Locale::FrFr);

        // 所有 7 语种关键字段均非空
        for locale in Locale::ALL {
            let s = DevToolsStrings::for_locale(locale);
            assert!(!s.pick.is_empty(), "empty pick for {locale:?}");
            assert!(!s.close.is_empty(), "empty close for {locale:?}");
            assert!(
                !s.panel_elements.is_empty(),
                "empty panel_elements for {locale:?}"
            );
            assert!(
                !s.copy_screenshot.is_empty(),
                "empty copy_screenshot for {locale:?}"
            );
        }

        // 严禁 zh-TW 压平为 zh-CN
        assert_ne!(zh_tw.panel_performance, zh_cn.panel_performance);
        assert_ne!(zh_tw.close, zh_cn.close);
        assert_ne!(ja.close, en.close);
        assert_ne!(ko.close, en.close);
        assert_ne!(de.close, en.close);
        assert_ne!(fr.close, en.close);
    }

    #[test]
    fn depth_placeholder_formatting_all_locales() {
        for locale in Locale::ALL {
            let s = DevToolsStrings::for_locale(locale);
            let regular = s.fmt_menu_tree_depth_level(3);
            let deepest = s.fmt_menu_tree_depth_level_deepest(5);
            assert!(regular.contains('3'), "missing depth in {regular}");
            assert!(deepest.contains('5'), "missing depth in {deepest}");
            assert_eq!(
                s.tree_context_menu_label(TreeContextMenuLabel::DepthLevel {
                    depth: 3,
                    is_deepest_overflow: false,
                }),
                regular
            );
            assert_eq!(
                s.tree_context_menu_label(TreeContextMenuLabel::DepthLevel {
                    depth: 5,
                    is_deepest_overflow: true,
                }),
                deepest
            );
        }
    }
}
