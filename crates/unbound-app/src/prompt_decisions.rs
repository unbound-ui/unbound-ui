use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::i18n::Locale;

pub const PROMPT_ID_WINDOW_CLOSE: &str = "unbound.window.close";

pub const PROMPT_ACTION_WINDOW_CLOSE_EXIT: &str = "exit";

pub const PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY: &str = "minimize_to_tray";

pub const PROMPT_ACTION_ASK: &str = "ask";

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PromptSuppressionScope {
    #[default]
    Persistent,
    SessionOnly,
    NeverSuppress,
}

impl PromptSuppressionScope {
    #[must_use]
    pub const fn allows_suppression(self) -> bool {
        !matches!(self, Self::NeverSuppress)
    }

    #[must_use]
    pub const fn is_persistent(self) -> bool {
        matches!(self, Self::Persistent)
    }

    #[must_use]
    pub const fn is_session_only(self) -> bool {
        matches!(self, Self::SessionOnly)
    }

    #[must_use]
    pub const fn is_never_suppress(self) -> bool {
        matches!(self, Self::NeverSuppress)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PromptDisplayPlacement {
    #[default]
    GenericList,
    DedicatedControl,
}

impl PromptDisplayPlacement {
    #[must_use]
    pub const fn is_generic_list(self) -> bool {
        matches!(self, Self::GenericList)
    }

    #[must_use]
    pub const fn is_dedicated_control(self) -> bool {
        matches!(self, Self::DedicatedControl)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptDecisionError {
    EmptyPromptId,
    EmptyAction {
        prompt_id: String,
    },
    NeverSuppress {
        prompt_id: String,
    },
    InvalidAction {
        prompt_id: String,
        action_id: String,
    },
}

impl fmt::Display for PromptDecisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPromptId => write!(f, "prompt_id must not be empty"),
            Self::EmptyAction { prompt_id } => {
                write!(f, "action_id for prompt '{prompt_id}' must not be empty")
            }
            Self::NeverSuppress { prompt_id } => {
                write!(
                    f,
                    "prompt '{prompt_id}' has scope NeverSuppress and cannot be remembered"
                )
            }
            Self::InvalidAction {
                prompt_id,
                action_id,
            } => write!(
                f,
                "action '{action_id}' is not registered for prompt '{prompt_id}'"
            ),
        }
    }
}

impl std::error::Error for PromptDecisionError {}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PromptActionOption {
    pub action_id: String,
    pub label_en: String,
    pub label_zh: String,
}

impl PromptActionOption {
    #[must_use]
    pub fn new(
        action_id: impl Into<String>,
        label_en: impl Into<String>,
        label_zh: impl Into<String>,
    ) -> Self {
        Self {
            action_id: action_id.into(),
            label_en: label_en.into(),
            label_zh: label_zh.into(),
        }
    }

    #[must_use]
    pub fn label_for(&self, locale: Locale) -> &str {
        if locale.is_zh() {
            &self.label_zh
        } else {
            &self.label_en
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptDescriptor {
    pub prompt_id: String,
    pub title_en: String,
    pub title_zh: String,
    pub description_en: String,
    pub description_zh: String,
    pub actions: Vec<PromptActionOption>,
    pub scope: PromptSuppressionScope,
    pub placement: PromptDisplayPlacement,
    #[serde(default)]
    pub keywords: Vec<String>,
}

impl PromptDescriptor {
    #[must_use]
    pub fn new(
        prompt_id: impl Into<String>,
        title_en: impl Into<String>,
        title_zh: impl Into<String>,
    ) -> Self {
        Self {
            prompt_id: prompt_id.into(),
            title_en: title_en.into(),
            title_zh: title_zh.into(),
            description_en: String::new(),
            description_zh: String::new(),
            actions: Vec::new(),
            scope: PromptSuppressionScope::Persistent,
            placement: PromptDisplayPlacement::GenericList,
            keywords: Vec::new(),
        }
    }

    #[must_use]
    pub fn description(mut self, en: impl Into<String>, zh: impl Into<String>) -> Self {
        self.description_en = en.into();
        self.description_zh = zh.into();
        self
    }

    #[must_use]
    pub fn action(
        mut self,
        action_id: impl Into<String>,
        label_en: impl Into<String>,
        label_zh: impl Into<String>,
    ) -> Self {
        self.actions
            .push(PromptActionOption::new(action_id, label_en, label_zh));
        self
    }

    #[must_use]
    pub fn actions(mut self, actions: impl IntoIterator<Item = PromptActionOption>) -> Self {
        self.actions = actions.into_iter().collect();
        self
    }

    #[must_use]
    pub const fn scope(mut self, scope: PromptSuppressionScope) -> Self {
        self.scope = scope;
        self
    }

    #[must_use]
    pub const fn placement(mut self, placement: PromptDisplayPlacement) -> Self {
        self.placement = placement;
        self
    }

    #[must_use]
    pub fn keywords(mut self, keywords: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    #[must_use]
    pub fn title_for(&self, locale: Locale) -> &str {
        if locale.is_zh() {
            &self.title_zh
        } else {
            &self.title_en
        }
    }

    #[must_use]
    pub fn description_for(&self, locale: Locale) -> &str {
        if locale.is_zh() {
            &self.description_zh
        } else {
            &self.description_en
        }
    }

    #[must_use]
    pub fn find_action(&self, action_id: &str) -> Option<&PromptActionOption> {
        self.actions.iter().find(|opt| opt.action_id == action_id)
    }

    #[must_use]
    pub fn supports_action(&self, action_id: &str) -> bool {
        self.find_action(action_id).is_some()
    }

    #[must_use]
    pub const fn allows_suppression(&self) -> bool {
        self.scope.allows_suppression()
    }
}

#[must_use]
pub fn window_close_prompt_descriptor() -> PromptDescriptor {
    let en = app_dialog_strings::AppDialogStrings::for_locale(Locale::EnUs);
    let zh = app_dialog_strings::AppDialogStrings::for_locale(Locale::ZhCn);
    PromptDescriptor::new(
        PROMPT_ID_WINDOW_CLOSE,
        en.window_close_descriptor_title,
        zh.window_close_descriptor_title,
    )
    .description(
        en.window_close_descriptor_description,
        zh.window_close_descriptor_description,
    )
    .action(
        PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
        en.window_close_minimize_to_tray,
        zh.window_close_minimize_to_tray,
    )
    .action(
        PROMPT_ACTION_WINDOW_CLOSE_EXIT,
        en.window_close_descriptor_action_exit,
        zh.window_close_descriptor_action_exit,
    )
    .scope(PromptSuppressionScope::Persistent)
    .placement(PromptDisplayPlacement::DedicatedControl)
    .keywords([
        en.window_close_kw_close,
        en.window_close_kw_window,
        en.window_close_kw_tray,
        en.window_close_kw_minimize,
        en.window_close_kw_exit,
        zh.window_close_kw_close,
        zh.window_close_kw_window,
        zh.window_close_kw_tray,
        zh.window_close_kw_minimize,
        zh.window_close_kw_exit,
    ])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptDecisionRegistry {
    descriptors: Vec<PromptDescriptor>,
}

impl Default for PromptDecisionRegistry {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl PromptDecisionRegistry {
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            descriptors: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_builtins() -> Self {
        let mut reg = Self::empty();
        reg.register(window_close_prompt_descriptor());
        reg
    }

    pub fn register(&mut self, descriptor: PromptDescriptor) -> &mut Self {
        if let Some(existing) = self
            .descriptors
            .iter_mut()
            .find(|item| item.prompt_id == descriptor.prompt_id)
        {
            *existing = descriptor;
        } else {
            self.descriptors.push(descriptor);
        }
        self
    }

    pub fn unregister(&mut self, prompt_id: &str) -> Option<PromptDescriptor> {
        let idx = self
            .descriptors
            .iter()
            .position(|item| item.prompt_id == prompt_id)?;
        Some(self.descriptors.remove(idx))
    }

    #[must_use]
    pub fn get(&self, prompt_id: &str) -> Option<&PromptDescriptor> {
        self.descriptors
            .iter()
            .find(|item| item.prompt_id == prompt_id)
    }

    #[must_use]
    pub fn contains(&self, prompt_id: &str) -> bool {
        self.get(prompt_id).is_some()
    }

    #[must_use]
    pub fn descriptors(&self) -> &[PromptDescriptor] {
        &self.descriptors
    }

    pub fn iter(&self) -> std::slice::Iter<'_, PromptDescriptor> {
        self.descriptors.iter()
    }

    #[must_use]
    pub fn placement_of(&self, prompt_id: &str) -> PromptDisplayPlacement {
        self.get(prompt_id)
            .map_or(PromptDisplayPlacement::GenericList, |desc| desc.placement)
    }

    #[must_use]
    pub fn scope_of(&self, prompt_id: &str) -> Option<PromptSuppressionScope> {
        self.get(prompt_id).map(|desc| desc.scope)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.descriptors.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.descriptors.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptDecisionRecord {
    pub prompt_id: String,
    pub action_id: String,
    pub scope: PromptSuppressionScope,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptDecisionStore {
    #[serde(default)]
    persistent: BTreeMap<String, String>,
    #[serde(skip)]
    session_only: BTreeMap<String, String>,
}

impl PromptDecisionStore {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            persistent: BTreeMap::new(),
            session_only: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn get(&self, prompt_id: &str) -> Option<&str> {
        self.session_only
            .get(prompt_id)
            .or_else(|| self.persistent.get(prompt_id))
            .map(String::as_str)
    }

    #[must_use]
    pub fn scope_of(&self, prompt_id: &str) -> Option<PromptSuppressionScope> {
        if self.session_only.contains_key(prompt_id) {
            Some(PromptSuppressionScope::SessionOnly)
        } else if self.persistent.contains_key(prompt_id) {
            Some(PromptSuppressionScope::Persistent)
        } else {
            None
        }
    }

    #[must_use]
    pub fn contains(&self, prompt_id: &str) -> bool {
        self.get(prompt_id).is_some()
    }

    #[must_use]
    pub const fn persistent_entries(&self) -> &BTreeMap<String, String> {
        &self.persistent
    }

    #[must_use]
    pub const fn session_only_entries(&self) -> &BTreeMap<String, String> {
        &self.session_only
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.persistent.is_empty() && self.session_only.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.persistent.len() + self.session_only.len()
    }

    pub fn remember_with_scope(
        &mut self,
        prompt_id: impl Into<String>,
        action_id: impl Into<String>,
        scope: PromptSuppressionScope,
    ) -> Result<(), PromptDecisionError> {
        let prompt_id = prompt_id.into();
        if prompt_id.trim().is_empty() {
            return Err(PromptDecisionError::EmptyPromptId);
        }
        let action_id = action_id.into();
        if action_id.trim().is_empty() {
            return Err(PromptDecisionError::EmptyAction { prompt_id });
        }
        match scope {
            PromptSuppressionScope::NeverSuppress => {
                Err(PromptDecisionError::NeverSuppress { prompt_id })
            }
            PromptSuppressionScope::Persistent => {
                self.session_only.remove(&prompt_id);
                self.persistent.insert(prompt_id, action_id);
                Ok(())
            }
            PromptSuppressionScope::SessionOnly => {
                self.persistent.remove(&prompt_id);
                self.session_only.insert(prompt_id, action_id);
                Ok(())
            }
        }
    }

    pub fn remember(
        &mut self,
        registry: &PromptDecisionRegistry,
        prompt_id: &str,
        action_id: impl Into<String>,
    ) -> Result<(), PromptDecisionError> {
        if prompt_id.trim().is_empty() {
            return Err(PromptDecisionError::EmptyPromptId);
        }
        let action_id = action_id.into();
        if action_id.trim().is_empty() {
            return Err(PromptDecisionError::EmptyAction {
                prompt_id: prompt_id.to_owned(),
            });
        }
        if let Some(desc) = registry.get(prompt_id) {
            if desc.scope.is_never_suppress() {
                return Err(PromptDecisionError::NeverSuppress {
                    prompt_id: prompt_id.to_owned(),
                });
            }
            if !desc.actions.is_empty() && !desc.supports_action(&action_id) {
                return Err(PromptDecisionError::InvalidAction {
                    prompt_id: prompt_id.to_owned(),
                    action_id,
                });
            }
            self.remember_with_scope(prompt_id, action_id, desc.scope)
        } else {
            self.remember_with_scope(prompt_id, action_id, PromptSuppressionScope::Persistent)
        }
    }

    pub fn forget(&mut self, prompt_id: &str) -> Option<String> {
        let removed_session = self.session_only.remove(prompt_id);
        let removed_persistent = self.persistent.remove(prompt_id);
        removed_session.or(removed_persistent)
    }

    #[must_use]
    pub fn all_entries(&self) -> Vec<PromptDecisionRecord> {
        let mut records = Vec::with_capacity(self.len());
        for (prompt_id, action_id) in &self.persistent {
            records.push(PromptDecisionRecord {
                prompt_id: prompt_id.clone(),
                action_id: action_id.clone(),
                scope: PromptSuppressionScope::Persistent,
            });
        }
        for (prompt_id, action_id) in &self.session_only {
            records.push(PromptDecisionRecord {
                prompt_id: prompt_id.clone(),
                action_id: action_id.clone(),
                scope: PromptSuppressionScope::SessionOnly,
            });
        }
        records.sort_by(|a, b| a.prompt_id.cmp(&b.prompt_id));
        records
    }

    #[must_use]
    pub fn generic_list_entries(
        &self,
        registry: &PromptDecisionRegistry,
    ) -> Vec<PromptDecisionRecord> {
        self.all_entries()
            .into_iter()
            .filter(|rec| registry.placement_of(&rec.prompt_id).is_generic_list())
            .collect()
    }

    #[must_use]
    pub fn generic_list_count(&self, registry: &PromptDecisionRegistry) -> usize {
        self.persistent
            .keys()
            .filter(|id| registry.placement_of(id).is_generic_list())
            .count()
            + self
                .session_only
                .keys()
                .filter(|id| registry.placement_of(id).is_generic_list())
                .count()
    }

    pub fn clear_generic_list(&mut self, registry: &PromptDecisionRegistry) -> usize {
        let before = self.len();
        self.persistent
            .retain(|id, _| registry.placement_of(id).is_dedicated_control());
        self.session_only
            .retain(|id, _| registry.placement_of(id).is_dedicated_control());
        before.saturating_sub(self.len())
    }

    #[must_use]
    pub fn unregistered_entries(
        &self,
        registry: &PromptDecisionRegistry,
    ) -> Vec<PromptDecisionRecord> {
        self.all_entries()
            .into_iter()
            .filter(|rec| !registry.contains(&rec.prompt_id))
            .collect()
    }

    pub fn clear_session_only(&mut self) {
        self.session_only.clear();
    }

    pub fn clear_all(&mut self) {
        self.persistent.clear();
        self.session_only.clear();
    }

    #[must_use]
    pub fn window_close_action(&self) -> Option<&str> {
        self.get(PROMPT_ID_WINDOW_CLOSE)
    }

    pub fn set_window_close_action(
        &mut self,
        action_id: Option<&str>,
    ) -> Result<(), PromptDecisionError> {
        match action_id {
            None | Some(PROMPT_ACTION_ASK) => {
                self.forget(PROMPT_ID_WINDOW_CLOSE);
                Ok(())
            }
            Some(
                action @ (PROMPT_ACTION_WINDOW_CLOSE_EXIT
                | PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY),
            ) => self.remember_with_scope(
                PROMPT_ID_WINDOW_CLOSE,
                action,
                PromptSuppressionScope::Persistent,
            ),
            Some(other) => Err(PromptDecisionError::InvalidAction {
                prompt_id: PROMPT_ID_WINDOW_CLOSE.to_owned(),
                action_id: other.to_owned(),
            }),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct WindowCloseDialogCopy {
    pub title: &'static str,
    pub message: &'static str,
    pub cancel: &'static str,
    pub minimize_to_tray: &'static str,
    pub exit: &'static str,
    pub remember_choice: &'static str,
}

#[allow(dead_code)]
mod app_dialog_strings {
    include!(concat!(env!("OUT_DIR"), "/i18n_generated.rs"));
}

#[must_use]
pub(crate) const fn window_close_dialog_copy(locale: Locale) -> WindowCloseDialogCopy {
    let strings = app_dialog_strings::AppDialogStrings::for_locale(locale);
    WindowCloseDialogCopy {
        title: strings.window_close_title,
        message: strings.window_close_message,
        cancel: strings.window_close_cancel,
        minimize_to_tray: strings.window_close_minimize_to_tray,
        exit: strings.window_close_exit,
        remember_choice: strings.window_close_remember_choice,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_registry() -> PromptDecisionRegistry {
        let mut reg = PromptDecisionRegistry::with_builtins();
        reg.register(
            PromptDescriptor::new(
                "app.confirm.export",
                "Confirm export",
                "Confirm export (zh)",
            )
            .description(
                "Ask before overwriting export files",
                "Ask before overwriting export files (zh)",
            )
            .action("overwrite", "Overwrite", "Overwrite (zh)")
            .action("skip", "Skip", "Skip (zh)")
            .scope(PromptSuppressionScope::Persistent)
            .placement(PromptDisplayPlacement::GenericList),
        );
        reg.register(
            PromptDescriptor::new(
                "app.session.large_paste",
                "Large paste confirmation",
                "Large paste confirmation (zh)",
            )
            .action("paste", "Paste", "Paste (zh)")
            .scope(PromptSuppressionScope::SessionOnly)
            .placement(PromptDisplayPlacement::GenericList),
        );
        reg.register(
            PromptDescriptor::new(
                "app.danger.delete_workspace",
                "Delete workspace",
                "Delete workspace (zh)",
            )
            .action("delete", "Delete forever", "Delete forever (zh)")
            .scope(PromptSuppressionScope::NeverSuppress)
            .placement(PromptDisplayPlacement::GenericList),
        );
        reg
    }

    #[test]
    fn serde_roundtrip_persists_only_persistent_and_rejects_never_suppress() {
        let reg = sample_registry();
        let mut store = PromptDecisionStore::new();

        store
            .remember(&reg, "app.confirm.export", "overwrite")
            .expect("persistent prompt should be remembered");
        store
            .remember(&reg, "app.session.large_paste", "paste")
            .expect("session-only prompt should be remembered");
        let err = store
            .remember(&reg, "app.danger.delete_workspace", "delete")
            .expect_err("never-suppress prompt must be rejected");
        assert_eq!(
            err,
            PromptDecisionError::NeverSuppress {
                prompt_id: "app.danger.delete_workspace".to_owned(),
            }
        );
        assert!(!store.contains("app.danger.delete_workspace"));
        assert_eq!(store.len(), 2);

        let direct_err = store
            .remember_with_scope(
                "custom.irreversible",
                "confirm",
                PromptSuppressionScope::NeverSuppress,
            )
            .expect_err("direct NeverSuppress write must be rejected");
        assert_eq!(
            direct_err,
            PromptDecisionError::NeverSuppress {
                prompt_id: "custom.irreversible".to_owned(),
            }
        );
        assert_eq!(store.len(), 2);

        let json = serde_json::to_string(&store).expect("store must serialize");
        assert!(json.contains("app.confirm.export"));
        assert!(!json.contains("app.session.large_paste"));

        let restored: PromptDecisionStore =
            serde_json::from_str(&json).expect("store must deserialize");
        assert_eq!(restored.get("app.confirm.export"), Some("overwrite"));
        assert_eq!(
            restored.scope_of("app.confirm.export"),
            Some(PromptSuppressionScope::Persistent)
        );
        assert_eq!(restored.get("app.session.large_paste"), None);
        assert!(restored.session_only_entries().is_empty());
        assert_eq!(restored.len(), 1);
    }

    #[test]
    fn builtin_window_close_is_dedicated_control_and_protected_from_generic_clear() {
        let reg = sample_registry();
        let desc = reg
            .get(PROMPT_ID_WINDOW_CLOSE)
            .expect("builtin window close prompt must exist");
        assert_eq!(desc.placement, PromptDisplayPlacement::DedicatedControl);
        assert_eq!(desc.scope, PromptSuppressionScope::Persistent);
        assert!(desc.supports_action(PROMPT_ACTION_WINDOW_CLOSE_EXIT));
        assert!(desc.supports_action(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY));

        let mut store = PromptDecisionStore::new();
        store
            .set_window_close_action(Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY))
            .expect("window close action should save");
        store
            .remember(&reg, "app.confirm.export", "skip")
            .expect("generic persistent prompt should save");
        store
            .remember(&reg, "app.session.large_paste", "paste")
            .expect("generic session prompt should save");
        store
            .remember_with_scope(
                "legacy.removed.prompt",
                "allow",
                PromptSuppressionScope::Persistent,
            )
            .expect("legacy orphan prompt should save");

        assert_eq!(store.generic_list_count(&reg), 3);
        let generic_entries = store.generic_list_entries(&reg);
        let generic_ids: Vec<&str> = generic_entries
            .iter()
            .map(|r| r.prompt_id.as_str())
            .collect();
        assert_eq!(
            generic_ids,
            vec![
                "app.confirm.export",
                "app.session.large_paste",
                "legacy.removed.prompt"
            ]
        );

        let cleared = store.clear_generic_list(&reg);
        assert_eq!(cleared, 3);
        assert_eq!(store.generic_list_count(&reg), 0);
        assert_eq!(
            store.window_close_action(),
            Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY)
        );
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn unregistered_legacy_keys_are_preserved_enumerated_and_individually_removable() {
        let reg = PromptDecisionRegistry::with_builtins();
        let json = r#"{"persistent":{"legacy.plugin.confirm":"ok","unbound.window.close":"exit"}}"#;
        let mut store: PromptDecisionStore =
            serde_json::from_str(json).expect("legacy json should deserialize");

        assert_eq!(store.get("legacy.plugin.confirm"), Some("ok"));
        assert_eq!(
            store.window_close_action(),
            Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT)
        );

        let orphans = store.unregistered_entries(&reg);
        assert_eq!(orphans.len(), 1);
        assert_eq!(orphans[0].prompt_id, "legacy.plugin.confirm");
        assert_eq!(orphans[0].action_id, "ok");

        assert_eq!(store.forget("legacy.plugin.confirm").as_deref(), Some("ok"));
        assert!(store.unregistered_entries(&reg).is_empty());
        assert_eq!(
            store.window_close_action(),
            Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT)
        );
    }

    #[test]
    fn registry_rejects_invalid_action_for_registered_prompt() {
        let reg = sample_registry();
        let mut store = PromptDecisionStore::new();
        let err = store
            .remember(&reg, PROMPT_ID_WINDOW_CLOSE, "reboot")
            .expect_err("unregistered action must be rejected");
        assert_eq!(
            err,
            PromptDecisionError::InvalidAction {
                prompt_id: PROMPT_ID_WINDOW_CLOSE.to_owned(),
                action_id: "reboot".to_owned(),
            }
        );
        assert!(store.is_empty());
    }
}
