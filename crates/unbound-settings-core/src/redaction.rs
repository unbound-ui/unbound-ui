use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::schema::SettingSchemaRegistry;

pub const REDACTION_SENTINEL: &str = "***REDACTED***";

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportRedactionMode {
    #[default]
    Strip,
    MaskPlaceholder,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportOptions {
    pub redaction_mode: ExportRedactionMode,
    pub include_unknown_fields: bool,
    pub filter_domains: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportResult {
    pub document: Value,
    pub redacted_keys: Vec<String>,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportSecretPolicy {
    #[default]
    PreserveLocalSecrets,
    OverwriteIfExplicitNonEmpty,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportStrategy {
    pub secret_policy: ImportSecretPolicy,
    pub filter_domains: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub applied_keys: Vec<String>,
    pub clamped_keys: Vec<String>,
    pub skipped_sensitive_keys: Vec<String>,
    pub rejected_keys: Vec<(String, String)>,
}

#[must_use]
pub fn redact_document_value(
    mut doc: Value,
    schema: &SettingSchemaRegistry,
    mode: ExportRedactionMode,
) -> ExportResult {
    let mut redacted_keys = Vec::new();

    if let Some(root) = doc.as_object_mut() {
        for path in schema.sensitive_keys() {
            let mut touched = apply_redaction_at_path(root, path, mode);
            if !touched && let Some(ext) = root.get_mut("extensions").and_then(Value::as_object_mut)
            {
                touched = apply_redaction_at_path(ext, path, mode);
            }
            if touched {
                redacted_keys.push(path.to_owned());
            }
        }
    }

    ExportResult {
        document: doc,
        redacted_keys,
    }
}

#[must_use]
pub fn is_redacted_or_empty_secret(val: &Value) -> bool {
    match val {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty() || s == REDACTION_SENTINEL,
        _ => false,
    }
}

fn apply_redaction_at_path(
    root: &mut Map<String, Value>,
    dotted_path: &str,
    mode: ExportRedactionMode,
) -> bool {
    let mut segments = dotted_path.split('.').peekable();
    let mut current = root;

    while let Some(seg) = segments.next() {
        if seg.is_empty() {
            return false;
        }
        if segments.peek().is_none() {
            match mode {
                ExportRedactionMode::Strip => return current.remove(seg).is_some(),
                ExportRedactionMode::MaskPlaceholder => {
                    if let Some(slot) = current.get_mut(seg) {
                        *slot = Value::String(REDACTION_SENTINEL.to_owned());
                        return true;
                    }
                    return false;
                }
            }
        }
        match current.get_mut(seg).and_then(Value::as_object_mut) {
            Some(next_obj) => current = next_obj,
            None => return false,
        }
    }
    false
}
