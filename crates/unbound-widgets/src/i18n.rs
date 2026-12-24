//! 为 `unbound-widgets` 内置组件提供由 `locales/` 下 7 语种 TOML 词典编译期生成的本地化文案表。
//!
//! 以 [`Locale::EnUs`] 为最终回退语种，并保持调用方显式覆写（`.with_labels(...)` 等）优先。

pub use unbound_theme::{Locale, global_locale, set_global_locale};

use crate::drag_hud::DragHudLabels;
use crate::panel_stack::PanelStackLabels;
use crate::path_picker::PathPickerLabels;
use crate::performance_monitor::PerfStatusLabels;
use crate::reorder::ReorderMenuLabels;
use crate::schema_form::SchemaInheritanceLabels;
use crate::shortcut_manager::ShortcutManagerLabels;
use crate::title_bar::WindowCaptionLabels;
use crate::update_banner::UpdateBannerLabels;

/// 由 `unbound-i18n-codegen` 在编译期生成到 `OUT_DIR` 的多语种词典模块集合。
///
/// 每个词典独立置于子模块中，避免多个 `cow_override(true)` 生成文件内的辅助函数重名。
#[allow(dead_code)]
pub(crate) mod catalogs {
    pub(crate) mod builtin_widget {
        include!(concat!(env!("OUT_DIR"), "/i18n_builtin_widget_labels.rs"));
    }
    pub(crate) mod window_caption {
        include!(concat!(env!("OUT_DIR"), "/i18n_window_caption_labels.rs"));
    }
    pub(crate) mod path_picker {
        include!(concat!(env!("OUT_DIR"), "/i18n_path_picker_labels.rs"));
    }
    pub(crate) mod drag_hud {
        include!(concat!(env!("OUT_DIR"), "/i18n_drag_hud_labels.rs"));
    }
    pub(crate) mod reorder_menu {
        include!(concat!(env!("OUT_DIR"), "/i18n_reorder_menu_labels.rs"));
    }
    pub(crate) mod shortcut_manager {
        include!(concat!(env!("OUT_DIR"), "/i18n_shortcut_manager_labels.rs"));
    }
    pub(crate) mod update_banner {
        include!(concat!(env!("OUT_DIR"), "/i18n_update_banner_labels.rs"));
    }
    pub(crate) mod schema_inheritance {
        include!(concat!(
            env!("OUT_DIR"),
            "/i18n_schema_inheritance_labels.rs"
        ));
    }
    pub(crate) mod perf_status {
        include!(concat!(env!("OUT_DIR"), "/i18n_perf_status_labels.rs"));
    }
    pub(crate) mod panel_stack {
        include!(concat!(env!("OUT_DIR"), "/i18n_panel_stack_labels.rs"));
    }
    pub(crate) mod title_bar_actions {
        include!(concat!(
            env!("OUT_DIR"),
            "/i18n_title_bar_actions_labels.rs"
        ));
    }
    pub(crate) mod progress_telemetry {
        include!(concat!(
            env!("OUT_DIR"),
            "/i18n_progress_telemetry_labels.rs"
        ));
    }
    pub(crate) mod tab_actions_flyout {
        include!(concat!(
            env!("OUT_DIR"),
            "/i18n_tab_actions_flyout_labels.rs"
        ));
    }
}

pub use catalogs::builtin_widget::BuiltinWidgetLabels;

impl Default for BuiltinWidgetLabels {
    fn default() -> Self {
        Self::for_locale(Locale::EnUs)
    }
}

impl BuiltinWidgetLabels {
    /// 读取当前全局激活 [`Locale`] 对应的内置通用文案表。
    #[must_use]
    pub fn current() -> Self {
        Self::for_locale(global_locale())
    }
}

/// 单遍占位符渲染辅助函数（仅在调用方显式覆写了自定义模板字符串时使用，避免二次替换）。
pub(crate) fn render_custom_template(tpl: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = String::with_capacity(tpl.len());
    let mut chars = tpl.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '{' => {
                if chars.peek() == Some(&'{') {
                    let _ = chars.next();
                    out.push('{');
                } else {
                    let mut name = String::new();
                    let mut closed = false;
                    for inner in chars.by_ref() {
                        if inner == '}' {
                            closed = true;
                            break;
                        }
                        name.push(inner);
                    }
                    if closed {
                        if let Some((_, val)) = args.iter().find(|(k, _)| *k == name) {
                            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{val}"));
                        } else {
                            out.push('{');
                            out.push_str(&name);
                            out.push('}');
                        }
                    } else {
                        out.push('{');
                        out.push_str(&name);
                    }
                }
            }
            '}' => {
                if chars.peek() == Some(&'}') {
                    let _ = chars.next();
                    out.push('}');
                } else {
                    out.push('}');
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// 查找与当前模板字符串完全匹配的内置语种，并调用对应的强类型 `fmt_<field>` 方法；
/// 若为调用方自定义覆写模板，则走单遍无二次替换渲染。
macro_rules! format_via_catalog {
    ($catalog_ty:ty, $field:ident, $fmt_method:ident, $tpl:expr, $call_args:tt, $custom_args:expr) => {{
        let tpl_str: &str = $tpl;
        let mut matched = None;
        for loc in Locale::ALL {
            let cat = <$catalog_ty>::for_locale(loc);
            if cat.$field.as_ref() == tpl_str {
                matched = Some(cat);
                break;
            }
        }
        if let Some(cat) = matched {
            format_via_catalog!(@call cat, $fmt_method, $call_args)
        } else {
            render_custom_template(tpl_str, $custom_args)
        }
    }};
    (@call $cat:expr, $fmt_method:ident, ($($arg:expr),* $(,)?)) => {
        $cat.$fmt_method($($arg),*)
    };
}

impl PathPickerLabels {
    /// 返回指定 [`Locale`] 对应的内置路径选择器本地化文案表（英文为最终回退）。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        let c = catalogs::path_picker::PathPickerCatalog::for_locale(locale);
        Self {
            placeholder_directory: c.placeholder_directory.into_owned(),
            placeholder_file: c.placeholder_file.into_owned(),
            placeholder_save_file: c.placeholder_save_file.into_owned(),
            browse_label: c.browse_label.into_owned(),
            browse_tooltip: c.browse_tooltip.into_owned(),
            error_empty: c.error_empty.into_owned(),
            error_control_character: c.error_control_character.into_owned(),
            error_invalid_character: c.error_invalid_character.into_owned(),
            error_trailing_dot_or_space: c.error_trailing_dot_or_space.into_owned(),
            error_reserved_device_name: c.error_reserved_device_name.into_owned(),
            error_incomplete_drive_path: c.error_incomplete_drive_path.into_owned(),
            error_incomplete_unc_path: c.error_incomplete_unc_path.into_owned(),
            error_not_absolute: c.error_not_absolute.into_owned(),
            error_trailing_separator_for_file: c.error_trailing_separator_for_file.into_owned(),
            error_unsupported_extension: c.error_unsupported_extension.into_owned(),
            drop_standby_directory: c.drop_standby_directory.into_owned(),
            drop_standby_file: c.drop_standby_file.into_owned(),
            drop_standby_save_file: c.drop_standby_save_file.into_owned(),
            drop_release_directory: c.drop_release_directory.into_owned(),
            drop_release_file: c.drop_release_file.into_owned(),
            drop_release_save_file: c.drop_release_save_file.into_owned(),
            drop_reject_multiple_directory: c.drop_reject_multiple_directory.into_owned(),
            drop_reject_multiple_file: c.drop_reject_multiple_file.into_owned(),
            drop_reject_requires_directory: c.drop_reject_requires_directory.into_owned(),
            drop_reject_requires_file: c.drop_reject_requires_file.into_owned(),
            drop_reject_unsupported_extension: c.drop_reject_unsupported_extension.into_owned(),
            drop_reject_non_local: c.drop_reject_non_local.into_owned(),
            history_remove_item: c.history_remove_item.into_owned(),
            history_clear_all: c.history_clear_all.into_owned(),
            history_undo: c.history_undo.into_owned(),
            history_removed_notice: c.history_removed_notice.into_owned(),
            history_cleared_notice: c.history_cleared_notice.into_owned(),
        }
    }

    pub(crate) fn fmt_error_invalid_character(&self, ch: char) -> String {
        format_via_catalog!(
            catalogs::path_picker::PathPickerCatalog,
            error_invalid_character,
            fmt_error_invalid_character,
            &self.error_invalid_character,
            (ch),
            &[("ch", &ch)]
        )
    }

    pub(crate) fn fmt_error_reserved_device_name(&self, name: &str) -> String {
        format_via_catalog!(
            catalogs::path_picker::PathPickerCatalog,
            error_reserved_device_name,
            fmt_error_reserved_device_name,
            &self.error_reserved_device_name,
            (name),
            &[("name", &name)]
        )
    }

    pub(crate) fn fmt_error_unsupported_extension(&self, extensions: &str) -> String {
        format_via_catalog!(
            catalogs::path_picker::PathPickerCatalog,
            error_unsupported_extension,
            fmt_error_unsupported_extension,
            &self.error_unsupported_extension,
            (extensions),
            &[("extensions", &extensions)]
        )
    }

    pub(crate) fn fmt_drop_reject_unsupported_extension(&self, extensions: &str) -> String {
        format_via_catalog!(
            catalogs::path_picker::PathPickerCatalog,
            drop_reject_unsupported_extension,
            fmt_drop_reject_unsupported_extension,
            &self.drop_reject_unsupported_extension,
            (extensions),
            &[("extensions", &extensions)]
        )
    }
}

impl WindowCaptionLabels {
    /// 返回指定 [`Locale`] 对应的窗口控制按钮无障碍文案集合。
    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        let c = catalogs::window_caption::WindowCaptionCatalog::for_locale(locale);
        Self {
            minimize: c.minimize,
            maximize: c.maximize,
            restore: c.restore,
            close: c.close,
        }
    }
}

impl DragHudLabels {
    /// 返回指定 [`Locale`] 对应的拖拽反馈 HUD 本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        let c = catalogs::drag_hud::DragHudCatalog::for_locale(locale);
        Self {
            drop_blocked: c.drop_blocked.into_owned(),
            external_drop_blocked: c.external_drop_blocked.into_owned(),
            blocked_by_process: c.blocked_by_process.into_owned(),
            import_blocked: c.import_blocked.into_owned(),
            effect_drag: c.effect_drag.into_owned(),
            effect_copy: c.effect_copy.into_owned(),
            effect_move: c.effect_move.into_owned(),
            effect_link: c.effect_link.into_owned(),
            single_item: c.single_item.into_owned(),
            multiple_items: c.multiple_items.into_owned(),
            to_target: c.to_target.into_owned(),
            to_process: c.to_process.into_owned(),
            hold_to_confirm: c.hold_to_confirm.into_owned(),
            ready_to_drop: c.ready_to_drop.into_owned(),
            import_named: c.import_named.into_owned(),
            import_single_file: c.import_single_file.into_owned(),
            import_multiple_files: c.import_multiple_files.into_owned(),
            elevated_generic_primary: c.elevated_generic_primary.into_owned(),
            elevated_generic_secondary: c.elevated_generic_secondary.into_owned(),
            default_tab_intent: c.default_tab_intent.into_owned(),
            blocked_tab_intent: c.blocked_tab_intent.into_owned(),
            copy_badge: c.copy_badge.into_owned(),
            hint_unpinned: c.hint_unpinned.into_owned(),
            hint_singleton_copy_blocked: c.hint_singleton_copy_blocked.into_owned(),
            hint_alt_nest: c.hint_alt_nest.into_owned(),
            hint_ctrl_copy: c.hint_ctrl_copy.into_owned(),
            hint_level_step: c.hint_level_step.into_owned(),
            hint_esc_cancel: c.hint_esc_cancel.into_owned(),
            import_folder_named: c.import_folder_named.into_owned(),
            import_single_folder: c.import_single_folder.into_owned(),
            import_multiple_folders: c.import_multiple_folders.into_owned(),
            import_file_named: c.import_file_named.into_owned(),
            import_mixed_entries: c.import_mixed_entries.into_owned(),
            import_named_more: c.import_named_more.into_owned(),
            import_text_preview: c.import_text_preview.into_owned(),
            import_text_generic: c.import_text_generic.into_owned(),
            import_url_preview: c.import_url_preview.into_owned(),
            import_url_generic: c.import_url_generic.into_owned(),
            import_image_sized: c.import_image_sized.into_owned(),
            import_image_generic: c.import_image_generic.into_owned(),
            import_unknown_items: c.import_unknown_items.into_owned(),
            keep_dragging_to_activate: c.keep_dragging_to_activate.into_owned(),
            release_to_cancel: c.release_to_cancel.into_owned(),
            hold_to_confirm_destructive: c.hold_to_confirm_destructive.into_owned(),
        }
    }

    pub(crate) fn fmt_blocked_by_process(&self, process: &str) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            blocked_by_process,
            fmt_blocked_by_process,
            &self.blocked_by_process,
            (process),
            &[("process", &process)]
        )
    }

    pub(crate) fn fmt_multiple_items(&self, count: usize) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            multiple_items,
            fmt_multiple_items,
            &self.multiple_items,
            (count),
            &[("count", &count)]
        )
    }

    pub(crate) fn fmt_to_target(&self, target: &str) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            to_target,
            fmt_to_target,
            &self.to_target,
            (target),
            &[("target", &target)]
        )
    }

    pub(crate) fn fmt_to_process(&self, process: &str) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            to_process,
            fmt_to_process,
            &self.to_process,
            (process),
            &[("process", &process)]
        )
    }

    pub(crate) fn fmt_import_named(&self, name: &str) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            import_named,
            fmt_import_named,
            &self.import_named,
            (name),
            &[("name", &name)]
        )
    }

    pub(crate) fn fmt_import_multiple_files(&self, count: usize) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            import_multiple_files,
            fmt_import_multiple_files,
            &self.import_multiple_files,
            (count),
            &[("count", &count)]
        )
    }

    pub(crate) fn fmt_blocked_tab_intent(&self, intent: &str) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            blocked_tab_intent,
            fmt_blocked_tab_intent,
            &self.blocked_tab_intent,
            (intent),
            &[("intent", &intent)]
        )
    }

    pub(crate) fn fmt_import_folder_named(&self, name: &str) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            import_folder_named,
            fmt_import_folder_named,
            &self.import_folder_named,
            (name),
            &[("name", &name)]
        )
    }

    pub(crate) fn fmt_import_multiple_folders(&self, count: usize) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            import_multiple_folders,
            fmt_import_multiple_folders,
            &self.import_multiple_folders,
            (count),
            &[("count", &count)]
        )
    }

    pub(crate) fn fmt_import_file_named(&self, name: &str) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            import_file_named,
            fmt_import_file_named,
            &self.import_file_named,
            (name),
            &[("name", &name)]
        )
    }

    pub(crate) fn fmt_import_mixed_entries(&self, folders: usize, files: usize) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            import_mixed_entries,
            fmt_import_mixed_entries,
            &self.import_mixed_entries,
            (files, folders),
            &[("folders", &folders), ("files", &files)]
        )
    }

    pub(crate) fn fmt_import_named_more(&self, name: &str, rest: usize) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            import_named_more,
            fmt_import_named_more,
            &self.import_named_more,
            (name, rest),
            &[("name", &name), ("rest", &rest)]
        )
    }

    pub(crate) fn fmt_import_text_preview(&self, preview: &str) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            import_text_preview,
            fmt_import_text_preview,
            &self.import_text_preview,
            (preview),
            &[("preview", &preview)]
        )
    }

    pub(crate) fn fmt_import_url_preview(&self, url: &str) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            import_url_preview,
            fmt_import_url_preview,
            &self.import_url_preview,
            (url),
            &[("url", &url)]
        )
    }

    pub(crate) fn fmt_import_image_sized(&self, width: u32, height: u32) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            import_image_sized,
            fmt_import_image_sized,
            &self.import_image_sized,
            (height, width),
            &[("width", &width), ("height", &height)]
        )
    }

    pub(crate) fn fmt_import_unknown_items(&self, count: usize) -> String {
        format_via_catalog!(
            catalogs::drag_hud::DragHudCatalog,
            import_unknown_items,
            fmt_import_unknown_items,
            &self.import_unknown_items,
            (count),
            &[("count", &count)]
        )
    }
}

impl ReorderMenuLabels {
    /// 返回指定 [`Locale`] 对应的排序右键菜单本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        let c = catalogs::reorder_menu::ReorderMenuCatalog::for_locale(locale);
        Self {
            insert_separator_above: c.insert_separator_above.to_owned(),
            insert_separator_below: c.insert_separator_below.to_owned(),
            move_into_new_group: c.move_into_new_group.to_owned(),
            remove_from_group: c.remove_from_group.to_owned(),
            new_group: c.new_group.to_owned(),
            add_separator: c.add_separator.to_owned(),
            rename_group: c.rename_group.to_owned(),
            ungroup: c.ungroup.to_owned(),
            delete_separator: c.delete_separator.to_owned(),
            reset_to_default: c.reset_to_default.to_owned(),
            default_group_title: c.default_group_title.to_owned(),
        }
    }
}

impl ShortcutManagerLabels {
    /// 返回指定 [`Locale`] 对应的快捷键管理面板本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        let c = catalogs::shortcut_manager::ShortcutManagerCatalog::for_locale(locale);
        Self {
            reset_all: c.reset_all.to_owned(),
            all_devices: c.all_devices.to_owned(),
            keyboard_device: c.keyboard_device.to_owned(),
            mouse_device: c.mouse_device.to_owned(),
            wheel_device: c.wheel_device.to_owned(),
            search_placeholder: c.search_placeholder.to_owned(),
            select_row_hint: c.select_row_hint.to_owned(),
            listening_hint: c.listening_hint.to_owned(),
            recording_next_step_hint: c.recording_next_step_hint.to_owned(),
            lookup_prefix: c.lookup_prefix.to_owned(),
            selected_prefix: c.selected_prefix.to_owned(),
            conflict_prefix: c.conflict_prefix.to_owned(),
            cancel: c.cancel.to_owned(),
            replace: c.replace.to_owned(),
            keep_both: c.keep_both.to_owned(),
            unbound: c.unbound.to_owned(),
            reset: c.reset.to_owned(),
            global_context: c.global_context.to_owned(),
            delay_compete_badge: c.delay_compete_badge.to_owned(),
        }
    }
}

impl UpdateBannerLabels {
    /// 返回指定 [`Locale`] 对应的更新横幅本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        let c = catalogs::update_banner::UpdateBannerCatalog::for_locale(locale);
        Self {
            available_prefix: c.available_prefix.to_owned(),
            downloading_prefix: c.downloading_prefix.to_owned(),
            ready_prefix: c.ready_prefix.to_owned(),
            failed_prefix: c.failed_prefix.to_owned(),
            action_update: c.action_update.to_owned(),
            action_cancel: c.action_cancel.to_owned(),
            action_restart: c.action_restart.to_owned(),
            action_retry: c.action_retry.to_owned(),
            action_later: c.action_later.to_owned(),
            action_dismiss: c.action_dismiss.to_owned(),
        }
    }
}

impl SchemaInheritanceLabels {
    /// 返回指定 [`Locale`] 对应的 Schema 继承状态后缀本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        let c = catalogs::schema_inheritance::SchemaInheritanceCatalog::for_locale(locale);
        Self {
            overridden: c.overridden.to_owned(),
            inherited_prefix: c.inherited_prefix.to_owned(),
        }
    }
}

impl PerfStatusLabels {
    /// 返回指定 [`Locale`] 对应的状态栏性能监视器本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        let c = catalogs::perf_status::PerfStatusCatalog::for_locale(locale);
        Self {
            title: c.title.to_owned(),
            footer_hint: c.footer_hint.to_owned(),
            idle_label: c.idle_label.to_owned(),
            good_label: c.good_label.to_owned(),
            info_label: c.info_label.to_owned(),
            caution_label: c.caution_label.to_owned(),
            critical_label: c.critical_label.to_owned(),
            fps_label: c.fps_label.to_owned(),
            frame_time_label: c.frame_time_label.to_owned(),
            budget_label: c.budget_label.to_owned(),
            cpu_label: c.cpu_label.to_owned(),
            gpu_label: c.gpu_label.to_owned(),
            no_samples_label: c.no_samples_label.to_owned(),
        }
    }
}

impl PanelStackLabels {
    /// 返回指定 [`Locale`] 对应的面板栈右键菜单与无障碍本地化文案表（7 语种全覆盖）。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        let c = catalogs::panel_stack::PanelStackCatalog::for_locale(locale);
        Self {
            expand_all: c.expand_all.into_owned(),
            collapse_all: c.collapse_all.into_owned(),
            single_expand_mode: c.single_expand_mode.into_owned(),
            reset_order: c.reset_order.into_owned(),
            a11y_expanded: c.a11y_expanded.into_owned(),
            a11y_collapsed: c.a11y_collapsed.into_owned(),
            a11y_moved_template: c.a11y_moved_template.into_owned(),
            shortcut_popover_title: c.shortcut_popover_title.into_owned(),
            shortcut_popover_description: c.shortcut_popover_description.into_owned(),
            shortcut_solo_invert: c.shortcut_solo_invert.into_owned(),
            shortcut_toggle_expand: c.shortcut_toggle_expand.into_owned(),
            shortcut_drag_reorder: c.shortcut_drag_reorder.into_owned(),
            shortcut_reorder: c.shortcut_reorder.into_owned(),
            shortcut_trigger_accessible_name: c.shortcut_trigger_accessible_name.into_owned(),
        }
    }

    pub(crate) fn fmt_a11y_moved_template(
        &self,
        title: &str,
        position: usize,
        total: usize,
    ) -> String {
        format_via_catalog!(
            catalogs::panel_stack::PanelStackCatalog,
            a11y_moved_template,
            fmt_a11y_moved_template,
            &self.a11y_moved_template,
            (position, title, total),
            &[
                ("title", &title),
                ("position", &position),
                ("total", &total)
            ]
        )
    }

    /// 读取当前全局激活 [`Locale`] 对应的面板栈本地化文案表。
    #[must_use]
    pub fn current() -> Self {
        Self::for_locale(global_locale())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_widget_label_tables_cover_all_locales_non_empty() {
        for locale in Locale::ALL {
            let builtin = BuiltinWidgetLabels::for_locale(locale);
            assert!(!builtin.ok.is_empty());
            assert!(!builtin.cancel.is_empty());
            assert!(!builtin.confirm.is_empty());
            assert!(!builtin.copy.is_empty());
            assert!(!builtin.copied.is_empty());
            assert!(!builtin.close.is_empty());
            assert!(!builtin.dismiss.is_empty());
            assert!(!builtin.clear.is_empty());
            assert!(!builtin.reset.is_empty());
            assert!(!builtin.retry.is_empty());
            assert!(!builtin.browse.is_empty());

            let pp = PathPickerLabels::for_locale(locale);
            assert!(!pp.browse_label.is_empty());
            assert!(!pp.error_empty.is_empty());
            assert!(pp.error_invalid_character.contains("{ch}"));
            assert!(pp.error_reserved_device_name.contains("{name}"));
            assert!(!pp.error_incomplete_drive_path.is_empty());
            assert!(!pp.error_incomplete_unc_path.is_empty());
            assert!(!pp.error_not_absolute.is_empty());
            assert!(!pp.error_trailing_separator_for_file.is_empty());
            assert!(pp.error_unsupported_extension.contains("{extensions}"));
            assert!(!pp.history_remove_item.is_empty());
            assert!(!pp.history_clear_all.is_empty());
            assert!(!pp.history_undo.is_empty());
            assert!(!pp.history_removed_notice.is_empty());
            assert!(!pp.history_cleared_notice.is_empty());

            let cap = WindowCaptionLabels::for_locale(locale);
            assert!(!cap.minimize.is_empty());
            assert!(!cap.maximize.is_empty());
            assert!(!cap.restore.is_empty());
            assert!(!cap.close.is_empty());

            let hud = DragHudLabels::for_locale(locale);
            assert!(!hud.drop_blocked.is_empty());
            assert!(hud.blocked_by_process.contains("{process}"));
            assert!(hud.multiple_items.contains("{count}"));

            let reorder = ReorderMenuLabels::for_locale(locale);
            assert!(!reorder.new_group.is_empty());
            assert!(!reorder.reset_to_default.is_empty());

            let sc = ShortcutManagerLabels::for_locale(locale);
            assert!(!sc.reset_all.is_empty());
            assert!(!sc.cancel.is_empty());

            let ub = UpdateBannerLabels::for_locale(locale);
            assert!(!ub.available_prefix.is_empty());
            assert!(!ub.action_update.is_empty());

            let si = SchemaInheritanceLabels::for_locale(locale);
            assert!(!si.overridden.is_empty());
            assert!(!si.inherited_prefix.is_empty());

            let perf = PerfStatusLabels::for_locale(locale);
            assert!(!perf.title.is_empty());
            assert!(!perf.footer_hint.is_empty());

            let ps = PanelStackLabels::for_locale(locale);
            assert!(!ps.expand_all.is_empty());
            assert!(!ps.collapse_all.is_empty());
            assert!(!ps.single_expand_mode.is_empty());
            assert!(!ps.reset_order.is_empty());
            assert!(ps.a11y_moved_template.contains("{title}"));
            assert!(ps.a11y_moved_template.contains("{position}"));
            assert!(ps.a11y_moved_template.contains("{total}"));
            assert!(!ps.shortcut_popover_title.is_empty());
            assert!(!ps.shortcut_popover_description.is_empty());
            assert!(!ps.shortcut_solo_invert.is_empty());
            assert!(!ps.shortcut_toggle_expand.is_empty());
            assert!(!ps.shortcut_drag_reorder.is_empty());
            assert!(!ps.shortcut_reorder.is_empty());
            assert!(!ps.shortcut_trigger_accessible_name.is_empty());

            let pt = catalogs::progress_telemetry::ProgressTelemetryCatalog::for_locale(locale);
            assert!(!pt.items_per_sec_suffix.is_empty());
            let pt_line = pt.fmt_summary_line("12/100", "00:03", "00:21", "4.2/s");
            assert!(pt_line.contains("12/100"));
            assert!(pt_line.contains("00:03"));
            assert!(pt_line.contains("00:21"));
            assert!(pt_line.contains("4.2/s"));

            let tf = catalogs::tab_actions_flyout::TabActionsFlyoutCatalog::for_locale(locale);
            assert!(!tf.section_open_tabs.is_empty());
            assert!(!tf.section_recently_closed.is_empty());
            assert!(!tf.section_other_workspaces.is_empty());
            assert!(!tf.turn_off_vertical_tabs.is_empty());
            assert!(!tf.turn_on_vertical_tabs.is_empty());
            assert!(!tf.turn_on_hover_preview.is_empty());
            assert!(!tf.turn_off_hover_preview.is_empty());
            assert!(!tf.organize_tabs.is_empty());
            assert!(!tf.manage_workspaces.is_empty());
            assert!(!tf.search_placeholder.is_empty());
            assert!(!tf.empty_tabs.is_empty());

            let tba = catalogs::title_bar_actions::TitleBarActionsCatalog::for_locale(locale);
            assert!(!tba.update_popover_title.is_empty());
            assert!(!tba.update_popover_check_now.is_empty());
            assert!(!tba.update_popover_open_page.is_empty());
            assert!(!tba.update_popover_idle.is_empty());
            assert!(!tba.update_popover_checking.is_empty());
            assert!(tba.fmt_update_popover_available("2.4.0").contains("2.4.0"));
            assert!(tba.fmt_update_popover_downloading(42).contains("42"));
            assert!(tba.fmt_update_popover_ready("2.4.0").contains("2.4.0"));
            assert!(tba.fmt_update_popover_error("err").contains("err"));
        }

        // 默认英语表与 Default 严格一致
        assert_eq!(
            PathPickerLabels::for_locale(Locale::EnUs),
            PathPickerLabels::default()
        );
        assert_eq!(
            WindowCaptionLabels::for_locale(Locale::EnUs),
            WindowCaptionLabels::default()
        );
        assert_eq!(
            DragHudLabels::for_locale(Locale::EnUs),
            DragHudLabels::default()
        );
        assert_eq!(
            ReorderMenuLabels::for_locale(Locale::EnUs),
            ReorderMenuLabels::default()
        );
        assert_eq!(
            ShortcutManagerLabels::for_locale(Locale::EnUs),
            ShortcutManagerLabels::default()
        );
        assert_eq!(
            UpdateBannerLabels::for_locale(Locale::EnUs),
            UpdateBannerLabels::default()
        );
        assert_eq!(
            SchemaInheritanceLabels::for_locale(Locale::EnUs),
            SchemaInheritanceLabels::default()
        );
        assert_eq!(
            PerfStatusLabels::for_locale(Locale::EnUs),
            PerfStatusLabels::default()
        );
        assert_eq!(
            PanelStackLabels::for_locale(Locale::EnUs),
            PanelStackLabels::default()
        );
    }
}
