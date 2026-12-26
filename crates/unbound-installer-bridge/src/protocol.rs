use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use unbound_i18n::LocalizedText;
use unbound_settings::{
    InstallArtifactCategory, InstallArtifactDescriptor, InstallArtifactKind,
    InstallArtifactOperation, InstallArtifactStatus, InstallScope,
};

pub const ARTIFACTS_PROTOCOL_VERSION: u32 = 1;

pub const MAX_PROTOCOL_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

pub const MAX_PROTOCOL_ARTIFACTS: usize = 512;

pub const MAX_PROTOCOL_OPERATIONS: usize = 512;

pub const MAX_ARTIFACT_ID_LEN: usize = 256;

#[inline]
#[must_use]
pub(crate) fn is_valid_artifact_id(id: &str) -> bool {
    let trimmed = id.trim();
    !trimmed.is_empty()
        && id.len() <= MAX_ARTIFACT_ID_LEN
        && !id.chars().any(|c| c.is_control() || c == '/' || c == '\\')
}

pub const INSTALLER_RECEIPT_FILE_NAME: &str = ".unbound-installer-receipt.json";

#[cfg(windows)]
pub const MAINTENANCE_STUB_FILE_NAME: &str = "uninstall.exe";

#[cfg(not(windows))]
pub const MAINTENANCE_STUB_FILE_NAME: &str = "uninstall";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    InvalidJson(String),
    UnsupportedVersion { expected: u32, actual: u32 },
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(detail) => write!(f, "invalid artifacts protocol JSON: {detail}"),
            Self::UnsupportedVersion { expected, actual } => write!(
                f,
                "unsupported artifacts protocol version {actual} (expected {expected})"
            ),
        }
    }
}

impl std::error::Error for ProtocolError {}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolArtifactDescriptor {
    pub id: String,
    #[serde(default, deserialize_with = "deserialize_category_lossy")]
    pub category: InstallArtifactCategory,
    #[serde(default, deserialize_with = "deserialize_kind_lossy")]
    pub kind: InstallArtifactKind,
    #[serde(default, deserialize_with = "deserialize_status_lossy")]
    pub state: InstallArtifactStatus,
    #[serde(default)]
    pub mandatory: bool,
    #[serde(default)]
    pub requires_elevation: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builtin_i18n_key: Option<String>,
    #[serde(default)]
    pub label: BTreeMap<String, String>,
    #[serde(default)]
    pub description: BTreeMap<String, String>,
}

impl ProtocolArtifactDescriptor {
    #[must_use]
    pub fn to_settings_descriptor(&self) -> InstallArtifactDescriptor {
        InstallArtifactDescriptor {
            id: self.id.clone(),
            category: self.category,
            kind: self.kind,
            state: self.state,
            mandatory: self.mandatory,
            requires_elevation: self.requires_elevation,
            builtin_i18n_key: self.builtin_i18n_key.clone(),
            label: LocalizedText::from_tag_map(self.label.iter().map(|(k, v)| (k.as_str(), v))),
            description: LocalizedText::from_tag_map(
                self.description.iter().map(|(k, v)| (k.as_str(), v)),
            ),
        }
    }

    #[must_use]
    pub(crate) fn into_settings_descriptor(self) -> InstallArtifactDescriptor {
        let label = LocalizedText::from_tag_map(self.label.iter().map(|(k, v)| (k.as_str(), v)));
        let description =
            LocalizedText::from_tag_map(self.description.iter().map(|(k, v)| (k.as_str(), v)));
        InstallArtifactDescriptor {
            id: self.id,
            category: self.category,
            kind: self.kind,
            state: self.state,
            mandatory: self.mandatory,
            requires_elevation: self.requires_elevation,
            builtin_i18n_key: self.builtin_i18n_key,
            label,
            description,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactsQueryResponse {
    pub protocol_version: u32,
    #[serde(default)]
    pub app_id: String,
    #[serde(default)]
    pub scope: InstallScope,
    #[serde(default)]
    pub elevation_required: bool,
    #[serde(default)]
    pub elevation_supported: bool,
    #[serde(default)]
    pub artifacts: Vec<ProtocolArtifactDescriptor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readonly_command_hint: Option<String>,
}

impl ArtifactsQueryResponse {
    #[must_use]
    pub fn to_settings_descriptors(&self) -> Vec<InstallArtifactDescriptor> {
        self.artifacts
            .iter()
            .map(ProtocolArtifactDescriptor::to_settings_descriptor)
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactsApplyPlan {
    pub protocol_version: u32,
    pub operations: Vec<InstallArtifactOperation>,
}

impl ArtifactsApplyPlan {
    #[must_use]
    pub fn v1(operations: Vec<InstallArtifactOperation>) -> Self {
        Self {
            protocol_version: ARTIFACTS_PROTOCOL_VERSION,
            operations,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactsApplyStatus {
    Ok,
    Partial,
    ElevationCancelled,
    Failed,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactOperationOutcome {
    Applied,
    Unchanged,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactOperationResult {
    pub id: String,
    pub outcome: ArtifactOperationOutcome,
    #[serde(default, deserialize_with = "deserialize_status_lossy")]
    pub new_state: InstallArtifactStatus,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactsApplyResult {
    pub protocol_version: u32,
    pub status: ArtifactsApplyStatus,
    #[serde(default)]
    pub results: Vec<ArtifactOperationResult>,
    #[serde(default)]
    pub snapshot: Option<ArtifactsQueryResponse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

fn validate_query_response(response: &ArtifactsQueryResponse) -> Result<(), ProtocolError> {
    if response.protocol_version != ARTIFACTS_PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion {
            expected: ARTIFACTS_PROTOCOL_VERSION,
            actual: response.protocol_version,
        });
    }
    if response.artifacts.len() > MAX_PROTOCOL_ARTIFACTS {
        return Err(ProtocolError::InvalidJson(format!(
            "artifacts count {} exceeds limit {MAX_PROTOCOL_ARTIFACTS}",
            response.artifacts.len()
        )));
    }
    for artifact in &response.artifacts {
        if !is_valid_artifact_id(&artifact.id) {
            return Err(ProtocolError::InvalidJson(
                "artifact descriptor contains invalid id".to_owned(),
            ));
        }
    }
    Ok(())
}

pub fn decode_query_response(raw: &str) -> Result<ArtifactsQueryResponse, ProtocolError> {
    if raw.len() > MAX_PROTOCOL_PAYLOAD_BYTES {
        return Err(ProtocolError::InvalidJson(format!(
            "query response payload ({} bytes) exceeds limit {MAX_PROTOCOL_PAYLOAD_BYTES}",
            raw.len()
        )));
    }
    let response: ArtifactsQueryResponse =
        serde_json::from_str(raw).map_err(|err| ProtocolError::InvalidJson(err.to_string()))?;
    validate_query_response(&response)?;
    Ok(response)
}

pub fn encode_apply_plan(plan: &ArtifactsApplyPlan) -> Result<String, ProtocolError> {
    if plan.protocol_version != ARTIFACTS_PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion {
            expected: ARTIFACTS_PROTOCOL_VERSION,
            actual: plan.protocol_version,
        });
    }
    if plan.operations.len() > MAX_PROTOCOL_OPERATIONS {
        return Err(ProtocolError::InvalidJson(format!(
            "apply plan operations count {} exceeds limit {MAX_PROTOCOL_OPERATIONS}",
            plan.operations.len()
        )));
    }
    for op in &plan.operations {
        if !is_valid_artifact_id(&op.id) {
            return Err(ProtocolError::InvalidJson(
                "apply plan contains invalid artifact id".to_owned(),
            ));
        }
    }
    serde_json::to_string_pretty(plan).map_err(|err| ProtocolError::InvalidJson(err.to_string()))
}

pub fn decode_apply_result(raw: &str) -> Result<ArtifactsApplyResult, ProtocolError> {
    if raw.len() > MAX_PROTOCOL_PAYLOAD_BYTES {
        return Err(ProtocolError::InvalidJson(format!(
            "apply result payload ({} bytes) exceeds limit {MAX_PROTOCOL_PAYLOAD_BYTES}",
            raw.len()
        )));
    }
    let result: ArtifactsApplyResult =
        serde_json::from_str(raw).map_err(|err| ProtocolError::InvalidJson(err.to_string()))?;
    if result.protocol_version != ARTIFACTS_PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion {
            expected: ARTIFACTS_PROTOCOL_VERSION,
            actual: result.protocol_version,
        });
    }
    if result.results.len() > MAX_PROTOCOL_OPERATIONS {
        return Err(ProtocolError::InvalidJson(format!(
            "apply results count {} exceeds limit {MAX_PROTOCOL_OPERATIONS}",
            result.results.len()
        )));
    }
    for item in &result.results {
        if !is_valid_artifact_id(&item.id) {
            return Err(ProtocolError::InvalidJson(
                "apply result item contains invalid artifact id".to_owned(),
            ));
        }
    }
    if let Some(ref snapshot) = result.snapshot {
        validate_query_response(snapshot)?;
    }
    Ok(result)
}

fn deserialize_category_lossy<'de, D>(deserializer: D) -> Result<InstallArtifactCategory, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Cow::<'de, str>::deserialize(deserializer)?;
    Ok(match raw.as_ref() {
        "shortcuts" => InstallArtifactCategory::Shortcuts,
        "system_integration" => InstallArtifactCategory::SystemIntegration,
        "maintenance" => InstallArtifactCategory::Maintenance,
        _ => InstallArtifactCategory::Maintenance,
    })
}

fn deserialize_kind_lossy<'de, D>(deserializer: D) -> Result<InstallArtifactKind, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Cow::<'de, str>::deserialize(deserializer)?;
    Ok(match raw.as_ref() {
        "toggle" => InstallArtifactKind::Toggle,
        "action" => InstallArtifactKind::Action,
        _ => InstallArtifactKind::Action,
    })
}

fn deserialize_status_lossy<'de, D>(deserializer: D) -> Result<InstallArtifactStatus, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Cow::<'de, str>::deserialize(deserializer)?;
    Ok(match raw.as_ref() {
        "present" => InstallArtifactStatus::Present,
        "missing" => InstallArtifactStatus::Missing,
        "drifted" => InstallArtifactStatus::Drifted,
        "unavailable" => InstallArtifactStatus::Unavailable,
        _ => InstallArtifactStatus::Unavailable,
    })
}
