//! lang-allow: 内置七语种设置文案单测断言包含多语种译文样本
//! 模块化设置系统内置七语种（`en-US` / `zh-CN` / `zh-TW` / `ja-JP` / `ko-KR` / `de-DE` / `fr-FR`）
//! 静态文案表，并统一重导出唯一真相源 [`unbound_i18n::LocalizedText`]。
//!
//! 词典源数据位于 `crates/unbound-settings/locales/<bcp47>.toml`，由 `build.rs` 调用
//! `unbound-i18n-codegen` 在编译期执行 7 条 error 级硬拦截校验并生成至 `OUT_DIR`。

use unbound_app::BackdropDegradationReason;
use unbound_i18n::Locale;
use unbound_widgets::reorder::ReorderMenuLabels;

/// 统一重导出全仓唯一的零 UI 多语种文本值类型 [`unbound_i18n::LocalizedText`]。
pub use unbound_i18n::LocalizedText;

include!(concat!(env!("OUT_DIR"), "/i18n_generated.rs"));

impl SettingsStrings {
    /// 英文（`en-US`）静态文案表。
    pub const EN: Self = Self::for_locale(Locale::EnUs);
    /// 简体中文（`zh-CN`）静态文案表。
    pub const ZH: Self = Self::for_locale(Locale::ZhCn);
    /// 繁体中文（`zh-TW`）静态文案表。
    pub const ZH_TW: Self = Self::for_locale(Locale::ZhTw);
    /// 日语（`ja-JP`）静态文案表。
    pub const JA: Self = Self::for_locale(Locale::JaJp);
    /// 韩语（`ko-KR`）静态文案表。
    pub const KO: Self = Self::for_locale(Locale::KoKr);
    /// 德语（`de-DE`）静态文案表。
    pub const DE: Self = Self::for_locale(Locale::DeDe);
    /// 法语（`fr-FR`）静态文案表。
    pub const FR: Self = Self::for_locale(Locale::FrFr);

    /// 按当前语种返回结构化窗口后景退化原因的内联说明文案（6 态穷举）。
    #[must_use]
    pub const fn backdrop_degradation_reason_text(
        &self,
        reason: BackdropDegradationReason,
    ) -> &'static str {
        match reason {
            BackdropDegradationReason::HighContrast => self.backdrop_degraded_high_contrast,
            BackdropDegradationReason::SystemTransparencyDisabled => {
                self.backdrop_degraded_system_transparency_disabled
            }
            BackdropDegradationReason::OccludedByOpaqueContent => {
                self.backdrop_degraded_occluded_by_opaque_content
            }
            BackdropDegradationReason::PremultipliedAlphaUnavailable => {
                self.backdrop_degraded_premultiplied_alpha_unavailable
            }
            BackdropDegradationReason::NativeUnavailable => {
                self.backdrop_degraded_native_unavailable
            }
            BackdropDegradationReason::NoSelfDrawnVariant => {
                self.backdrop_degraded_no_self_drawn_variant
            }
        }
    }

    /// 将当前语种的侧栏排序菜单与默认分组标题转换为 [`ReorderMenuLabels`]。
    #[must_use]
    pub fn reorder_menu_labels(&self) -> ReorderMenuLabels {
        ReorderMenuLabels {
            insert_separator_above: self.sidebar_reorder_insert_sep_above.to_owned(),
            insert_separator_below: self.sidebar_reorder_insert_sep_below.to_owned(),
            move_into_new_group: self.sidebar_reorder_move_into_new_group.to_owned(),
            remove_from_group: self.sidebar_reorder_remove_from_group.to_owned(),
            new_group: self.sidebar_reorder_new_group.to_owned(),
            add_separator: self.sidebar_reorder_add_sep.to_owned(),
            rename_group: self.sidebar_reorder_rename_group.to_owned(),
            ungroup: self.sidebar_reorder_ungroup.to_owned(),
            delete_separator: self.sidebar_reorder_delete_sep.to_owned(),
            reset_to_default: self.sidebar_reorder_reset_default.to_owned(),
            default_group_title: self.sidebar_reorder_default_group_title.to_owned(),
        }
    }

    /// 格式化声明式折叠分节子项数量说明。
    #[must_use]
    pub fn format_declarative_settings_count(&self, count: usize) -> String {
        self.fmt_declarative_settings_count_template(count)
    }

    /// 格式化待重启态单条设置变更摘要。
    #[must_use]
    pub fn format_soft_restart_single_required(&self, title: &str, change: &str) -> String {
        self.fmt_soft_restart_summary_single_required(change, title)
    }

    /// 格式化待重启态多条设置计数摘要。
    #[must_use]
    pub fn format_soft_restart_multi_required(&self, count: usize) -> String {
        self.fmt_soft_restart_summary_multi_required(count)
    }

    /// 格式化已延后态单条设置变更摘要。
    #[must_use]
    pub fn format_soft_restart_single_deferred(&self, title: &str, change: &str) -> String {
        self.fmt_soft_restart_summary_single_deferred(change, title)
    }

    /// 格式化已延后态多条设置计数摘要。
    #[must_use]
    pub fn format_soft_restart_multi_deferred(&self, count: usize) -> String {
        self.fmt_soft_restart_summary_multi_deferred(count)
    }

    /// 格式化重启提示条展开明细单行文案。
    #[must_use]
    pub fn format_soft_restart_detail_row(&self, title: &str, change: &str) -> String {
        self.fmt_soft_restart_detail_row_template(change, title)
    }

    /// 格式化未知字段首次告警弹窗正文。
    #[must_use]
    pub fn format_dialog_unknown_fields_message(&self, count: usize, preview: &str) -> String {
        self.fmt_dialog_unknown_fields_message(count, preview)
    }

    /// 格式化按页/按域重置确认弹窗标题。
    #[must_use]
    pub fn format_dialog_reset_domain_title(&self, domain: &str) -> String {
        self.fmt_dialog_reset_domain_title(domain)
    }

    /// 格式化快捷键冲突覆盖确认弹窗正文。
    #[must_use]
    pub fn format_dialog_shortcuts_conflict_message(
        &self,
        chord: &str,
        conflicting: &str,
        command: &str,
    ) -> String {
        self.fmt_dialog_shortcuts_conflict_message(chord, command, conflicting)
    }

    /// 格式化存储数据根切换（目标已有条目）确认弹窗正文。
    #[must_use]
    pub fn format_dialog_storage_migration_existing(&self, target: &str, count: u32) -> String {
        self.fmt_dialog_storage_migration_existing_message(count as usize, target)
    }

    /// 格式化存储数据根切换（目标为空）确认弹窗正文。
    #[must_use]
    pub fn format_dialog_storage_migration_empty(&self, target: &str) -> String {
        self.fmt_dialog_storage_migration_empty_message(target)
    }

    /// 返回重置/清理风险分层的本地化展示名称。
    #[must_use]
    pub const fn reset_risk_tier_label(
        &self,
        tier: unbound_settings_core::maintenance::ResetRiskTier,
    ) -> &'static str {
        use unbound_settings_core::maintenance::ResetRiskTier;
        match tier {
            ResetRiskTier::SafeCache => self.storage_reset_tier_safe,
            ResetRiskTier::PreferenceState => self.storage_reset_tier_preference,
            ResetRiskTier::DestructiveData => self.storage_reset_tier_destructive,
        }
    }

    /// 从 [`unbound_settings_core::maintenance::ResetExecutionReport`] 结构化字段生成本地化单行摘要。
    #[must_use]
    pub fn format_reset_report(
        &self,
        report: &unbound_settings_core::maintenance::ResetExecutionReport,
    ) -> String {
        let succeeded = report.succeeded_count();
        let skipped = report.skipped_count();
        let deferred = report.deferred_count();
        let failed = report.failed_count();
        if failed > 0 {
            self.fmt_reset_report_errors(deferred, failed, skipped, succeeded)
        } else if deferred > 0 {
            self.fmt_reset_report_partial(deferred, skipped, succeeded)
        } else {
            self.fmt_reset_report_completed(skipped, succeeded)
        }
    }

    /// 格式化 MCP 服务运行态摘要。
    #[must_use]
    pub fn format_mcp_status_running(&self, endpoint: &str, sessions: u32) -> String {
        self.fmt_mcp_status_running_template(sessions as usize, endpoint)
    }

    /// 格式化 MCP 令牌预览摘要。
    #[must_use]
    pub fn format_mcp_token_preview(&self, preview: &str) -> String {
        self.fmt_mcp_token_preview_template(preview)
    }

    /// 格式化 MCP 允许的主机与来源计数摘要。
    #[must_use]
    pub fn format_mcp_allowlist_summary(&self, hosts: usize, origins: usize) -> String {
        self.fmt_mcp_allowlist_summary_template(hosts, origins)
    }

    /// 格式化性能门禁健康摘要。
    #[must_use]
    pub fn format_diag_perf_summary(&self, status: &str, p95_ms: f32, mem_mb: u32) -> String {
        self.fmt_diag_perf_summary_template(mem_mb, format!("{p95_ms:.1}"), status)
    }

    /// 格式化日志目录路径副标题。
    #[must_use]
    pub fn format_diag_log_dir(&self, dir: &str) -> String {
        self.fmt_diag_log_dir_template(dir)
    }

    /// 格式化最近关闭标签页保留上限副标题。
    #[must_use]
    pub fn format_workspace_recent_tabs_desc(&self, count: u32) -> String {
        self.fmt_workspace_recent_tabs_desc_template(count)
    }

    /// 格式化最近关闭标签页上限下拉选项。
    #[must_use]
    pub fn format_workspace_recent_tabs_option(&self, count: u32) -> String {
        self.fmt_workspace_recent_tabs_option_template(count)
    }

    /// 格式化快捷键当前预设方案副标题。
    #[must_use]
    pub fn format_shortcuts_active_preset_desc(&self, preset: &str) -> String {
        self.fmt_shortcuts_active_preset_desc_template(preset)
    }

    /// 格式化快捷键命令与冲突计数摘要。
    #[must_use]
    pub fn format_shortcuts_filter_desc(&self, commands: usize, conflicts: usize) -> String {
        self.fmt_shortcuts_filter_desc_template(commands, conflicts)
    }

    /// 格式化快捷键冲突列表后缀。
    #[must_use]
    pub fn format_shortcuts_conflict_suffix(&self, conflicts: &str) -> String {
        self.fmt_shortcuts_conflict_suffix_template(conflicts)
    }

    /// 格式化系统能力权限更新时间副标题。
    #[must_use]
    pub fn format_sys_permission_updated(&self, desc: &str, ts: &str) -> String {
        self.fmt_sys_permission_updated_template(desc, ts)
    }

    /// 格式化权限审计记录摘要。
    #[must_use]
    pub fn format_sys_audit_trail_desc(
        &self,
        count: usize,
        id: &str,
        action: &str,
        ts: &str,
    ) -> String {
        self.fmt_sys_audit_trail_desc_template(count, action, id, ts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localized_text_reexport_resolves_all_locales() {
        let text = LocalizedText::new("Appearance")
            .with_translation("zh-CN", "外观")
            .with_translation("zh-TW", "外觀")
            .with_translation("ja-JP", "外観")
            .with_translation("ko-KR", "모양")
            .with_translation("de-DE", "Erscheinungsbild")
            .with_translation("fr-FR", "Apparence");

        assert_eq!(text.en(), "Appearance");
        assert_eq!(text.resolve(Locale::EnUs), "Appearance");
        assert_eq!(text.resolve(Locale::ZhCn), "外观");
        assert_eq!(text.resolve(Locale::ZhTw), "外觀");
        assert_eq!(text.resolve(Locale::JaJp), "外観");
        assert_eq!(text.resolve(Locale::KoKr), "모양");
        assert_eq!(text.resolve(Locale::DeDe), "Erscheinungsbild");
        assert_eq!(text.resolve(Locale::FrFr), "Apparence");
        assert!(LocalizedText::default().is_empty());
    }

    #[test]
    fn settings_strings_supports_all_seven_native_locales_and_plurals() {
        assert_eq!(
            SettingsStrings::for_locale(Locale::EnUs).settings_title,
            "Settings"
        );
        assert_eq!(
            SettingsStrings::for_locale(Locale::ZhCn).settings_title,
            "设置"
        );
        assert_eq!(
            SettingsStrings::for_locale(Locale::ZhTw).settings_title,
            "設定"
        );
        assert_eq!(
            SettingsStrings::for_locale(Locale::JaJp).settings_title,
            "設定"
        );
        assert_eq!(
            SettingsStrings::for_locale(Locale::KoKr).settings_title,
            "설정"
        );
        assert_eq!(
            SettingsStrings::for_locale(Locale::DeDe).settings_title,
            "Einstellungen"
        );
        assert_eq!(
            SettingsStrings::for_locale(Locale::FrFr).settings_title,
            "Paramètres"
        );

        // 镜像模板提示字面量花括号反转义后保留单花括号，不生成参数。
        assert_eq!(
            SettingsStrings::EN.network_mirror_template_placeholder,
            "https://mirror.example.com/{url}"
        );
        assert!(
            SettingsStrings::DE
                .network_mirror_template_hint
                .contains("{url_no_scheme}")
        );

        // 复数表单与强类型格式化方法校验。
        assert_eq!(
            SettingsStrings::EN.format_declarative_settings_count(1),
            "1 setting"
        );
        assert_eq!(
            SettingsStrings::EN.format_declarative_settings_count(3),
            "3 settings"
        );
        assert_eq!(
            SettingsStrings::DE.format_declarative_settings_count(1),
            "1 Einstellung"
        );
        assert_eq!(
            SettingsStrings::DE.format_declarative_settings_count(3),
            "3 Einstellungen"
        );
        assert_eq!(
            SettingsStrings::FR.format_declarative_settings_count(1),
            "1 paramètre"
        );
        assert_eq!(
            SettingsStrings::FR.format_declarative_settings_count(3),
            "3 paramètres"
        );

        assert_eq!(
            SettingsStrings::EN.fmt_storage_reset_selected_count_suffix(1),
            "1 target selected for cleanup."
        );
        assert_eq!(
            SettingsStrings::EN.fmt_storage_reset_selected_count_suffix(4),
            "4 targets selected for cleanup."
        );
        assert_eq!(
            SettingsStrings::EN.format_mcp_status_running("http://127.0.0.1:8080", 1),
            "Running · http://127.0.0.1:8080 (1 active session)"
        );
        assert_eq!(
            SettingsStrings::EN.format_mcp_status_running("http://127.0.0.1:8080", 2),
            "Running · http://127.0.0.1:8080 (2 active sessions)"
        );
    }
}
