use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use unbound_app::i18n::Locale;

use super::i18n::LocalizedText;

pub const INSTALL_ARTIFACTS_REFRESH_DEBOUNCE_MS: u64 = 1500;

pub const DEFAULT_LINUX_READONLY_COMMAND_HINT: &str =
    "sudo ./uninstall artifacts apply --plan-file <plan.json> --result-file <result.json>";

pub const BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT: &str = "artifact.shortcut.desktop";

pub const BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT: &str = "artifact.shortcut.start_menu";

pub const BUILTIN_ARTIFACT_KEY_PATH_ENTRY: &str = "artifact.integration.path";

pub const BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS: &str = "artifact.integration.file_associations";

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallScope {
    #[default]
    PerUser,
    PerMachine,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallArtifactCategory {
    #[default]
    Shortcuts,
    SystemIntegration,
    Maintenance,
}

impl InstallArtifactCategory {
    pub const ALL: [Self; 3] = [Self::Shortcuts, Self::SystemIntegration, Self::Maintenance];
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallArtifactKind {
    #[default]
    Toggle,
    Action,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallArtifactStatus {
    Present,
    #[default]
    Missing,
    Drifted,
    Unavailable,
}

impl InstallArtifactStatus {
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        matches!(self, Self::Present)
    }

    #[must_use]
    pub const fn needs_repair(self) -> bool {
        matches!(self, Self::Missing | Self::Drifted)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallArtifactAction {
    Enable,
    Disable,
    Repair,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallArtifactOperation {
    pub id: String,
    pub action: InstallArtifactAction,
}

impl InstallArtifactOperation {
    #[must_use]
    pub fn new(id: impl Into<String>, action: InstallArtifactAction) -> Self {
        Self {
            id: id.into(),
            action,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstallArtifactDescriptor {
    pub id: String,
    pub category: InstallArtifactCategory,
    pub kind: InstallArtifactKind,
    pub state: InstallArtifactStatus,
    pub mandatory: bool,
    pub requires_elevation: bool,
    pub builtin_i18n_key: Option<String>,
    pub label: LocalizedText,
    pub description: LocalizedText,
}

impl InstallArtifactDescriptor {
    #[must_use]
    pub fn resolved_label(&self, locale: Locale) -> &str {
        if let Some(key) = self.builtin_i18n_key.as_deref()
            && let Some((label, _)) = resolve_builtin_artifact_i18n(key, locale)
        {
            return label;
        }
        let fallback = self.label.resolve(locale);
        if fallback.is_empty() {
            self.id.as_str()
        } else {
            fallback
        }
    }

    #[must_use]
    pub fn resolved_description(&self, locale: Locale) -> &str {
        if let Some(key) = self.builtin_i18n_key.as_deref()
            && let Some((_, desc)) = resolve_builtin_artifact_i18n(key, locale)
        {
            return desc;
        }
        self.description.resolve(locale)
    }

    #[must_use]
    pub fn effective_localized_label(&self) -> LocalizedText {
        if let Some(key) = self.builtin_i18n_key.as_deref()
            && let Some(native) = builtin_artifact_localized_label(key)
        {
            return native;
        }
        if self.label.is_empty() {
            LocalizedText::new(self.id.clone())
        } else {
            self.label.clone()
        }
    }

    #[must_use]
    pub fn effective_localized_description(&self) -> LocalizedText {
        if let Some(key) = self.builtin_i18n_key.as_deref()
            && let Some(native) = builtin_artifact_localized_description(key)
        {
            return native;
        }
        self.description.clone()
    }

    #[must_use]
    pub const fn is_toggleable(&self) -> bool {
        matches!(self.kind, InstallArtifactKind::Toggle)
            && !self.mandatory
            && !matches!(self.state, InstallArtifactStatus::Unavailable)
    }

    #[must_use]
    pub const fn can_repair(&self) -> bool {
        if matches!(self.state, InstallArtifactStatus::Unavailable) {
            return false;
        }
        match self.kind {
            InstallArtifactKind::Action => true,
            InstallArtifactKind::Toggle => {
                if self.mandatory {
                    self.state.needs_repair()
                } else {
                    matches!(self.state, InstallArtifactStatus::Drifted)
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum InstallArtifactsPhase {
    #[default]
    Unavailable,
    Ready,
    Refreshing,
    Applying,
    ElevationCancelled,
    Failed(String),
}

impl InstallArtifactsPhase {
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        matches!(self, Self::Refreshing | Self::Applying)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstallArtifactsState {
    pub available: bool,
    pub app_id: String,
    pub scope: InstallScope,
    pub elevation_required: bool,
    pub elevation_supported: bool,
    pub artifacts: Vec<InstallArtifactDescriptor>,
    pub phase: InstallArtifactsPhase,
    pub pending_operations: BTreeMap<String, InstallArtifactAction>,
    pub busy_artifact_ids: BTreeSet<String>,
    pub artifact_errors: BTreeMap<String, String>,
    pub last_message: Option<String>,
    pub readonly_command_hint: Option<String>,
}

impl InstallArtifactsState {
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.available && !self.artifacts.is_empty()
    }

    #[must_use]
    pub const fn uses_staged_batch_mode(&self) -> bool {
        matches!(self.scope, InstallScope::PerMachine) && self.elevation_supported
    }

    #[must_use]
    pub const fn is_read_only(&self) -> bool {
        matches!(self.scope, InstallScope::PerMachine)
            && self.elevation_required
            && !self.elevation_supported
    }

    #[must_use]
    pub fn has_pending_changes(&self) -> bool {
        !self.pending_operations.is_empty()
    }

    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending_operations.len()
    }

    #[must_use]
    pub fn is_artifact_busy(&self, id: &str) -> bool {
        self.busy_artifact_ids.contains(id)
    }

    #[must_use]
    pub fn find_artifact(&self, id: &str) -> Option<&InstallArtifactDescriptor> {
        self.artifacts.iter().find(|a| a.id == id)
    }

    #[must_use]
    pub fn effective_toggle_checked(&self, artifact: &InstallArtifactDescriptor) -> bool {
        match self.pending_operations.get(&artifact.id) {
            Some(InstallArtifactAction::Enable | InstallArtifactAction::Repair) => true,
            Some(InstallArtifactAction::Disable) => false,
            None => artifact.state.is_enabled(),
        }
    }

    pub fn stage_toggle(&mut self, id: &str, enabled: bool) {
        if self.is_read_only() {
            return;
        }
        let Some(artifact) = self.find_artifact(id) else {
            return;
        };
        if !artifact.is_toggleable() {
            return;
        }
        let current_enabled = artifact.state.is_enabled();
        if enabled == current_enabled {
            self.pending_operations.remove(id);
        } else {
            let action = if enabled {
                InstallArtifactAction::Enable
            } else {
                InstallArtifactAction::Disable
            };
            self.pending_operations.insert(id.to_owned(), action);
        }
        self.artifact_errors.remove(id);
    }

    pub fn stage_repair(&mut self, id: &str) {
        if self.is_read_only() {
            return;
        }
        let Some(artifact) = self.find_artifact(id) else {
            return;
        };
        if !artifact.can_repair() {
            return;
        }
        self.pending_operations
            .insert(id.to_owned(), InstallArtifactAction::Repair);
        self.artifact_errors.remove(id);
    }

    pub fn discard_pending(&mut self) {
        self.pending_operations.clear();
        if matches!(self.phase, InstallArtifactsPhase::ElevationCancelled) {
            self.phase = if self.is_available() {
                InstallArtifactsPhase::Ready
            } else {
                InstallArtifactsPhase::Unavailable
            };
            self.last_message = None;
        }
    }

    #[must_use]
    pub fn pending_operations_vec(&self) -> Vec<InstallArtifactOperation> {
        let mut out = Vec::with_capacity(self.pending_operations.len());
        for artifact in &self.artifacts {
            if let Some(&action) = self.pending_operations.get(&artifact.id) {
                out.push(InstallArtifactOperation {
                    id: artifact.id.clone(),
                    action,
                });
            }
        }
        out
    }

    pub fn mark_elevation_cancelled(&mut self, detail: Option<String>) {
        self.busy_artifact_ids.clear();
        self.phase = InstallArtifactsPhase::ElevationCancelled;
        self.last_message = detail;
    }

    pub fn apply_snapshot(
        &mut self,
        app_id: impl Into<String>,
        scope: InstallScope,
        elevation_required: bool,
        elevation_supported: bool,
        artifacts: Vec<InstallArtifactDescriptor>,
    ) {
        self.app_id = app_id.into();
        self.scope = scope;
        self.elevation_required = elevation_required;
        self.elevation_supported = elevation_supported;
        self.artifacts = artifacts;
        self.available = !self.artifacts.is_empty();
        self.busy_artifact_ids.clear();
        self.phase = if self.available {
            InstallArtifactsPhase::Ready
        } else {
            InstallArtifactsPhase::Unavailable
        };
        let valid_ids: BTreeSet<&str> = self.artifacts.iter().map(|a| a.id.as_str()).collect();
        self.pending_operations
            .retain(|id, _| valid_ids.contains(id.as_str()));
        self.artifact_errors
            .retain(|id, _| valid_ids.contains(id.as_str()));
    }

    pub fn clear_unavailable(&mut self) {
        *self = Self::default();
    }

    #[must_use]
    pub fn effective_readonly_command_hint(&self) -> &str {
        self.readonly_command_hint
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(DEFAULT_LINUX_READONLY_COMMAND_HINT)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct InstallArtifactsStrings {
    pub module_title: &'static str,
    pub module_description: &'static str,
    pub search_overview_title: &'static str,
    pub search_overview_description: &'static str,
    pub category_shortcuts: &'static str,
    pub category_system_integration: &'static str,
    pub category_maintenance: &'static str,
    pub scope_per_user: &'static str,
    pub scope_per_machine: &'static str,
    pub scope_per_user_subtitle: &'static str,
    pub scope_per_machine_subtitle: &'static str,
    pub scope_per_machine_readonly_subtitle: &'static str,
    pub btn_recheck: &'static str,
    pub btn_repair: &'static str,
    pub btn_apply_changes: &'static str,
    pub btn_discard_changes: &'static str,
    pub per_machine_elevation_banner: &'static str,
    pub pending_changes_summary_prefix: &'static str,
    pub elevation_cancelled_banner: &'static str,
    pub linux_readonly_banner: &'static str,
    pub linux_readonly_command_label: &'static str,
    pub status_present: &'static str,
    pub status_missing: &'static str,
    pub status_drifted: &'static str,
    pub status_unavailable: &'static str,
    pub badge_required: &'static str,
    pub badge_pending: &'static str,
    pub badge_applying: &'static str,
    pub phase_refreshing: &'static str,
    pub phase_applying: &'static str,
}

impl InstallArtifactsStrings {
    pub const EN: Self = Self::for_locale(Locale::EnUs);
    pub const ZH_CN: Self = Self::for_locale(Locale::ZhCn);
    pub const ZH_TW: Self = Self::for_locale(Locale::ZhTw);
    pub const JA_JP: Self = Self::for_locale(Locale::JaJp);
    pub const KO_KR: Self = Self::for_locale(Locale::KoKr);
    pub const DE_DE: Self = Self::for_locale(Locale::DeDe);
    pub const FR_FR: Self = Self::for_locale(Locale::FrFr);

    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        let s = crate::i18n::SettingsStrings::for_locale(locale);
        Self {
            module_title: s.install_artifacts_module_title,
            module_description: s.install_artifacts_module_description,
            search_overview_title: s.install_artifacts_search_overview_title,
            search_overview_description: s.install_artifacts_search_overview_description,
            category_shortcuts: s.install_artifacts_category_shortcuts,
            category_system_integration: s.install_artifacts_category_system_integration,
            category_maintenance: s.install_artifacts_category_maintenance,
            scope_per_user: s.install_artifacts_scope_per_user,
            scope_per_machine: s.install_artifacts_scope_per_machine,
            scope_per_user_subtitle: s.install_artifacts_scope_per_user_subtitle,
            scope_per_machine_subtitle: s.install_artifacts_scope_per_machine_subtitle,
            scope_per_machine_readonly_subtitle: s
                .install_artifacts_scope_per_machine_readonly_subtitle,
            btn_recheck: s.install_artifacts_btn_recheck,
            btn_repair: s.install_artifacts_btn_repair,
            btn_apply_changes: s.install_artifacts_btn_apply_changes,
            btn_discard_changes: s.install_artifacts_btn_discard_changes,
            per_machine_elevation_banner: s.install_artifacts_per_machine_elevation_banner,
            pending_changes_summary_prefix: s.install_artifacts_pending_changes_summary_prefix,
            elevation_cancelled_banner: s.install_artifacts_elevation_cancelled_banner,
            linux_readonly_banner: s.install_artifacts_linux_readonly_banner,
            linux_readonly_command_label: s.install_artifacts_linux_readonly_command_label,
            status_present: s.install_artifacts_status_present,
            status_missing: s.install_artifacts_status_missing,
            status_drifted: s.install_artifacts_status_drifted,
            status_unavailable: s.install_artifacts_status_unavailable,
            badge_required: s.install_artifacts_badge_required,
            badge_pending: s.install_artifacts_badge_pending,
            badge_applying: s.install_artifacts_badge_applying,
            phase_refreshing: s.install_artifacts_phase_refreshing,
            phase_applying: s.install_artifacts_phase_applying,
        }
    }

    #[must_use]
    pub const fn category_title(&self, category: InstallArtifactCategory) -> &'static str {
        match category {
            InstallArtifactCategory::Shortcuts => self.category_shortcuts,
            InstallArtifactCategory::SystemIntegration => self.category_system_integration,
            InstallArtifactCategory::Maintenance => self.category_maintenance,
        }
    }
}

#[must_use]
pub fn resolve_builtin_artifact_i18n(
    key: &str,
    locale: Locale,
) -> Option<(&'static str, &'static str)> {
    let s = crate::i18n::SettingsStrings::for_locale(locale);
    match key {
        BUILTIN_ARTIFACT_KEY_DESKTOP_SHORTCUT => Some((
            s.install_artifacts_desktop_shortcut_label,
            s.install_artifacts_desktop_shortcut_description,
        )),
        BUILTIN_ARTIFACT_KEY_START_MENU_SHORTCUT => Some((
            s.install_artifacts_start_menu_shortcut_label,
            s.install_artifacts_start_menu_shortcut_description,
        )),
        BUILTIN_ARTIFACT_KEY_PATH_ENTRY | "artifact.path_entry" | "artifact.path" => Some((
            s.install_artifacts_path_entry_label,
            s.install_artifacts_path_entry_description,
        )),
        BUILTIN_ARTIFACT_KEY_FILE_ASSOCIATIONS
        | "artifact.file_associations"
        | "artifact.file_association" => Some((
            s.install_artifacts_file_associations_label,
            s.install_artifacts_file_associations_description,
        )),
        _ => None,
    }
}

#[must_use]
pub fn builtin_artifact_localized_label(key: &str) -> Option<LocalizedText> {
    let (en, _) = resolve_builtin_artifact_i18n(key, Locale::EnUs)?;
    let mut text = LocalizedText::new(en);
    for locale in Locale::ALL {
        if locale != Locale::EnUs
            && let Some((label, _)) = resolve_builtin_artifact_i18n(key, locale)
        {
            text = text.with_translation(locale.tag(), label);
        }
    }
    Some(text)
}

#[must_use]
pub fn builtin_artifact_localized_description(key: &str) -> Option<LocalizedText> {
    let (_, en) = resolve_builtin_artifact_i18n(key, Locale::EnUs)?;
    let mut text = LocalizedText::new(en);
    for locale in Locale::ALL {
        if locale != Locale::EnUs
            && let Some((_, desc)) = resolve_builtin_artifact_i18n(key, locale)
        {
            text = text.with_translation(locale.tag(), desc);
        }
    }
    Some(text)
}

#[must_use]
pub fn installation_module_title() -> LocalizedText {
    let mut text = LocalizedText::new(InstallArtifactsStrings::EN.module_title);
    for locale in Locale::ALL {
        if locale != Locale::EnUs {
            text = text.with_translation(
                locale.tag(),
                InstallArtifactsStrings::for_locale(locale).module_title,
            );
        }
    }
    text
}

#[must_use]
pub fn installation_module_description() -> LocalizedText {
    let mut text = LocalizedText::new(InstallArtifactsStrings::EN.module_description);
    for locale in Locale::ALL {
        if locale != Locale::EnUs {
            text = text.with_translation(
                locale.tag(),
                InstallArtifactsStrings::for_locale(locale).module_description,
            );
        }
    }
    text
}

#[must_use]
pub fn installation_overview_title() -> LocalizedText {
    let mut text = LocalizedText::new(InstallArtifactsStrings::EN.search_overview_title);
    for locale in Locale::ALL {
        if locale != Locale::EnUs {
            text = text.with_translation(
                locale.tag(),
                InstallArtifactsStrings::for_locale(locale).search_overview_title,
            );
        }
    }
    text
}

#[must_use]
pub fn installation_overview_description() -> LocalizedText {
    let mut text = LocalizedText::new(InstallArtifactsStrings::EN.search_overview_description);
    for locale in Locale::ALL {
        if locale != Locale::EnUs {
            text = text.with_translation(
                locale.tag(),
                InstallArtifactsStrings::for_locale(locale).search_overview_description,
            );
        }
    }
    text
}
