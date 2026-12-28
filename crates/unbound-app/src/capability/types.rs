use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::capability::naming::{
    capability_namespace, normalize_legacy_command_name, to_mcp_tool_name, validate_capability_name,
};
use crate::control_plane_types::{CommandRisk, ControlCommandSpec};

pub type CapabilityRisk = CommandRisk;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    #[default]
    Sync,
    AsyncJob,
}

impl ExecutionMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sync => "sync",
            Self::AsyncJob => "async_job",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InvocationActor {
    Human,
    Agent,
    Cli,
    ParentApp,
}

impl InvocationActor {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Agent => "agent",
            Self::Cli => "cli",
            Self::ParentApp => "parent_app",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvocationContext {
    pub actor: InvocationActor,
    #[serde(alias = "request_id")]
    pub request_id: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "expected_revision"
    )]
    pub expected_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, Value>,
}

impl InvocationContext {
    #[must_use]
    pub fn new(actor: InvocationActor, request_id: impl Into<String>) -> Self {
        Self {
            actor,
            request_id: request_id.into(),
            expected_revision: None,
            metadata: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn with_expected_revision(mut self, revision: u64) -> Self {
        self.expected_revision = Some(revision);
        self
    }

    #[must_use]
    pub fn with_metadata(mut self, key: impl Into<String>, value: Value) -> Self {
        self.metadata.insert(key.into(), value);
        self
    }

    #[must_use]
    pub fn expected_revision(&self) -> Option<u64> {
        self.expected_revision.or_else(|| {
            self.metadata
                .get("expected_revision")
                .or_else(|| self.metadata.get("expectedRevision"))
                .and_then(Value::as_u64)
        })
    }

    #[must_use]
    pub fn metadata_value(&self, key: &str) -> Option<&Value> {
        self.metadata.get(key)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum CapabilityError {
    RevisionConflict {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        actual: Option<u64>,
    },
    Busy {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retry_after_ms: Option<u64>,
    },
    NotFound {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        capability: Option<String>,
    },
    InvalidInput {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        details: Option<Value>,
    },
    PermissionDenied {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        required_risk: Option<CapabilityRisk>,
    },
    Internal {
        message: String,
    },
}

impl CapabilityError {
    #[must_use]
    pub fn revision_conflict(
        message: impl Into<String>,
        expected: Option<u64>,
        actual: Option<u64>,
    ) -> Self {
        Self::RevisionConflict {
            message: message.into(),
            expected,
            actual,
        }
    }

    #[must_use]
    pub fn busy(message: impl Into<String>, retry_after_ms: Option<u64>) -> Self {
        Self::Busy {
            message: message.into(),
            retry_after_ms,
        }
    }

    #[must_use]
    pub fn not_found(message: impl Into<String>, capability: Option<String>) -> Self {
        Self::NotFound {
            message: message.into(),
            capability,
        }
    }

    #[must_use]
    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::InvalidInput {
            message: message.into(),
            details: None,
        }
    }

    #[must_use]
    pub fn invalid_input_with_details(message: impl Into<String>, details: Value) -> Self {
        Self::InvalidInput {
            message: message.into(),
            details: Some(details),
        }
    }

    #[must_use]
    pub fn permission_denied(
        message: impl Into<String>,
        required_risk: Option<CapabilityRisk>,
    ) -> Self {
        Self::PermissionDenied {
            message: message.into(),
            required_risk,
        }
    }

    #[must_use]
    pub fn internal(message: impl Into<String>) -> Self {
        Self::Internal {
            message: message.into(),
        }
    }

    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::RevisionConflict { .. } => "revision_conflict",
            Self::Busy { .. } => "busy",
            Self::NotFound { .. } => "not_found",
            Self::InvalidInput { .. } => "invalid_input",
            Self::PermissionDenied { .. } => "permission_denied",
            Self::Internal { .. } => "internal",
        }
    }

    #[must_use]
    pub const fn json_rpc_code(&self) -> i32 {
        match self {
            Self::NotFound { .. } => -32601,
            Self::InvalidInput { .. } => -32602,
            Self::Internal { .. } => -32603,
            Self::PermissionDenied { .. } => -32001,
            Self::RevisionConflict { .. } => -32009,
            Self::Busy { .. } => -32029,
        }
    }

    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        matches!(self, Self::RevisionConflict { .. } | Self::Busy { .. })
    }

    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::RevisionConflict { message, .. }
            | Self::Busy { message, .. }
            | Self::NotFound { message, .. }
            | Self::InvalidInput { message, .. }
            | Self::PermissionDenied { message, .. }
            | Self::Internal { message } => message,
        }
    }
}

impl fmt::Display for CapabilityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for CapabilityError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityExposure {
    pub mcp: bool,
    pub cli: bool,
    pub palette: bool,
    pub host_ipc: bool,
}

impl Default for CapabilityExposure {
    fn default() -> Self {
        Self {
            mcp: true,
            cli: true,
            palette: true,
            host_ipc: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitySpec {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub risk: CapabilityRisk,
    #[serde(default, alias = "execution_mode")]
    pub execution_mode: ExecutionMode,
    #[serde(alias = "input_schema", alias = "params_schema")]
    pub input_schema: Value,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "output_schema"
    )]
    pub output_schema: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub exposure: CapabilityExposure,
}

impl CapabilitySpec {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        risk: CapabilityRisk,
        input_schema: Value,
    ) -> Result<Self, CapabilityError> {
        let name = name.into();
        validate_capability_name(&name)?;
        Ok(Self {
            name,
            description: description.into(),
            group: None,
            risk,
            execution_mode: ExecutionMode::Sync,
            input_schema,
            output_schema: None,
            aliases: Vec::new(),
            exposure: CapabilityExposure::default(),
        })
    }

    #[must_use]
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    #[must_use]
    pub const fn with_execution_mode(mut self, execution_mode: ExecutionMode) -> Self {
        self.execution_mode = execution_mode;
        self
    }

    #[must_use]
    pub fn with_output_schema(mut self, output_schema: Value) -> Self {
        self.output_schema = Some(output_schema);
        self
    }

    pub fn with_alias(mut self, alias: impl Into<String>) -> Result<Self, CapabilityError> {
        let alias = alias.into();
        validate_capability_name(&alias)?;
        if alias == self.name {
            return Err(CapabilityError::invalid_input(format!(
                "capability alias '{alias}' must differ from primary name"
            )));
        }
        if !self.aliases.contains(&alias) {
            self.aliases.push(alias);
        }
        Ok(self)
    }

    #[must_use]
    pub const fn with_exposure(mut self, exposure: CapabilityExposure) -> Self {
        self.exposure = exposure;
        self
    }

    pub fn validate(&self) -> Result<(), CapabilityError> {
        validate_capability_name(&self.name)?;
        for alias in &self.aliases {
            validate_capability_name(alias)?;
            if alias == &self.name {
                return Err(CapabilityError::invalid_input(format!(
                    "capability alias '{alias}' must differ from primary name"
                )));
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn namespace(&self) -> Option<&str> {
        capability_namespace(&self.name)
    }

    #[must_use]
    pub fn mcp_tool_name(&self) -> String {
        to_mcp_tool_name(&self.name)
    }

    pub fn from_control_command(cmd: ControlCommandSpec) -> Result<Self, CapabilityError> {
        let normalized_name = normalize_legacy_command_name(&cmd.name);
        Self::new(
            normalized_name,
            cmd.description,
            cmd.risk,
            cmd.params_schema,
        )
    }

    #[must_use]
    pub fn to_control_command_spec(&self) -> ControlCommandSpec {
        ControlCommandSpec {
            name: self.name.clone(),
            description: self.description.clone(),
            risk: self.risk,
            params_schema: self.input_schema.clone(),
        }
    }
}

impl TryFrom<ControlCommandSpec> for CapabilitySpec {
    type Error = CapabilityError;

    fn try_from(value: ControlCommandSpec) -> Result<Self, Self::Error> {
        Self::from_control_command(value)
    }
}

pub type CapabilityResult = Result<Value, CapabilityError>;

pub trait CapabilityHandler: Send + Sync {
    fn invoke(&self, ctx: &InvocationContext, params: Value) -> CapabilityResult;
}

impl<F> CapabilityHandler for F
where
    F: Fn(&InvocationContext, Value) -> CapabilityResult + Send + Sync,
{
    fn invoke(&self, ctx: &InvocationContext, params: Value) -> CapabilityResult {
        self(ctx, params)
    }
}

pub trait CapabilityProvider: Send + Sync {
    fn provider_id(&self) -> &str;

    fn specs(&self) -> Vec<CapabilitySpec>;
}
