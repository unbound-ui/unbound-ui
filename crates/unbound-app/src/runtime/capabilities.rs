use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::capability::{
    CapabilityError, CapabilityHandler, CapabilityProvider, CapabilityRegistry, CapabilitySpec,
    ExecutionMode,
};
use crate::control_plane_types::{CommandRisk, ControlCommandSpec};

pub const CAPABILITY_APP_CAPABILITIES: &str = "app.capabilities";
pub const CAPABILITY_APP_VERSION: &str = "app.version";
pub const CAPABILITY_APP_HEALTH: &str = "app.health";
pub const CAPABILITY_APP_GRACEFUL_EXIT: &str = "app.graceful_exit";
pub const CAPABILITY_PROTOCOL_VERSION: &str = "1.0.0";

#[derive(Clone, Debug, PartialEq)]
pub enum GracefulExitDecision {
    Allow,
    Deny(CapabilityError),
}

impl GracefulExitDecision {
    #[must_use]
    pub const fn allow() -> Self {
        Self::Allow
    }

    #[must_use]
    pub const fn deny(error: CapabilityError) -> Self {
        Self::Deny(error)
    }

    #[must_use]
    pub fn busy(message: impl Into<String>) -> Self {
        Self::Deny(CapabilityError::busy(message, None))
    }

    #[must_use]
    pub fn permission_denied(message: impl Into<String>) -> Self {
        Self::Deny(CapabilityError::permission_denied(
            message,
            Some(CommandRisk::Destructive),
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppVersionInfo {
    pub app_name: String,
    pub app_version: String,
    pub framework_version: String,
    pub capability_protocol_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_os: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_arch: Option<String>,
}

impl AppVersionInfo {
    #[must_use]
    pub fn new(app_name: impl Into<String>, app_version: impl Into<String>) -> Self {
        Self {
            app_name: app_name.into(),
            app_version: app_version.into(),
            framework_version: env!("CARGO_PKG_VERSION").to_owned(),
            capability_protocol_version: CAPABILITY_PROTOCOL_VERSION.to_owned(),
            build_profile: Some(
                if cfg!(debug_assertions) {
                    "debug"
                } else {
                    "release"
                }
                .to_owned(),
            ),
            target_os: Some(std::env::consts::OS.to_owned()),
            target_arch: Some(std::env::consts::ARCH.to_owned()),
        }
    }
}

impl Default for AppVersionInfo {
    fn default() -> Self {
        Self::new("unbound-app", env!("CARGO_PKG_VERSION"))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppHealthSnapshot {
    pub status: String,
    pub uptime_ms: u64,
    pub frame_count: u64,
    pub window_count: usize,
    pub control_plane_ready: bool,
    pub headless: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<Value>,
}

impl AppHealthSnapshot {
    #[must_use]
    pub fn ok(
        uptime_ms: u64,
        frame_count: u64,
        window_count: usize,
        headless: bool,
        custom: Option<Value>,
    ) -> Self {
        Self {
            status: "ok".to_owned(),
            uptime_ms,
            frame_count,
            window_count,
            control_plane_ready: true,
            headless,
            custom,
        }
    }
}

#[must_use]
pub fn is_builtin_lifecycle_capability(method: &str) -> bool {
    matches!(
        method,
        CAPABILITY_APP_CAPABILITIES
            | CAPABILITY_APP_VERSION
            | CAPABILITY_APP_HEALTH
            | CAPABILITY_APP_GRACEFUL_EXIT
    )
}

#[must_use]
pub fn builtin_lifecycle_capability_specs() -> Vec<CapabilitySpec> {
    let mut specs = Vec::with_capacity(4);
    if let Ok(spec) = CapabilitySpec::new(
        CAPABILITY_APP_CAPABILITIES,
        "Introspect all registered capabilities, MCP tool mappings, risk tiers, and schemas",
        CommandRisk::ReadOnly,
        json!({
            "type": "object",
            "properties": {
                "namespace": { "type": "string", "description": "Optional capability namespace filter" },
                "group": { "type": "string", "description": "Optional capability group filter" },
                "risk": { "type": "string", "enum": ["read_only", "mutating", "destructive"], "description": "Optional risk tier filter" }
            }
        }),
    ) {
        specs.push(
            spec.with_group("app")
                .with_execution_mode(ExecutionMode::Sync)
                .with_output_schema(json!({
                    "type": "object",
                    "properties": {
                        "protocolVersion": { "type": "string" },
                        "count": { "type": "integer" },
                        "providers": { "type": "array", "items": { "type": "string" } },
                        "capabilities": { "type": "array" }
                    }
                })),
        );
    }
    if let Ok(spec) = CapabilitySpec::new(
        CAPABILITY_APP_VERSION,
        "Query application version, framework version, build target, and capability protocol version",
        CommandRisk::ReadOnly,
        json!({
            "type": "object",
            "properties": {}
        }),
    ) {
        specs.push(
            spec.with_group("app")
                .with_execution_mode(ExecutionMode::Sync)
                .with_output_schema(json!({
                    "type": "object",
                    "properties": {
                        "appName": { "type": "string" },
                        "appVersion": { "type": "string" },
                        "frameworkVersion": { "type": "string" },
                        "capabilityProtocolVersion": { "type": "string" }
                    }
                })),
        );
    }
    if let Ok(spec) = CapabilitySpec::new(
        CAPABILITY_APP_HEALTH,
        "Query application runtime health, frame heartbeat counter, window count, and optional custom health probe",
        CommandRisk::ReadOnly,
        json!({
            "type": "object",
            "properties": {}
        }),
    ) {
        specs.push(
            spec.with_group("app")
                .with_execution_mode(ExecutionMode::Sync)
                .with_output_schema(json!({
                    "type": "object",
                    "properties": {
                        "status": { "type": "string" },
                        "uptimeMs": { "type": "integer" },
                        "frameCount": { "type": "integer" },
                        "windowCount": { "type": "integer" },
                        "controlPlaneReady": { "type": "boolean" },
                        "headless": { "type": "boolean" },
                        "custom": {}
                    }
                })),
        );
    }
    if let Ok(spec) = CapabilitySpec::new(
        CAPABILITY_APP_GRACEFUL_EXIT,
        "Request a graceful application exit through the application's exit interception hook",
        CommandRisk::Destructive,
        json!({
            "type": "object",
            "properties": {
                "reason": { "type": "string", "description": "Optional reason for requesting graceful exit" }
            }
        }),
    ) {
        specs.push(
            spec.with_group("app")
                .with_execution_mode(ExecutionMode::Sync)
                .with_output_schema(json!({
                    "type": "object",
                    "properties": {
                        "accepted": { "type": "boolean" },
                        "exiting": { "type": "boolean" },
                        "reason": { "type": "string" }
                    }
                })),
        );
    }
    specs
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BuiltinLifecycleCapabilityProvider;

impl CapabilityProvider for BuiltinLifecycleCapabilityProvider {
    fn provider_id(&self) -> &str {
        "unbound-app.lifecycle"
    }

    fn specs(&self) -> Vec<CapabilitySpec> {
        builtin_lifecycle_capability_specs()
    }
}

fn parse_risk_filter(raw: &str) -> Option<CommandRisk> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "readonly" | "read_only" | "read-only" => Some(CommandRisk::ReadOnly),
        "mutating" | "write" => Some(CommandRisk::Mutating),
        "destructive" | "admin" => Some(CommandRisk::Destructive),
        _ => None,
    }
}

#[must_use]
pub fn build_capabilities_introspection_payload(
    registry: &CapabilityRegistry,
    params: &Value,
) -> Value {
    let namespace_filter = params
        .get("namespace")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let group_filter = params
        .get("group")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let risk_filter = params
        .get("risk")
        .and_then(Value::as_str)
        .and_then(parse_risk_filter);

    let mut entries = Vec::new();
    for spec in registry.list() {
        let namespace = spec.namespace().unwrap_or("app");
        let group = spec.group.as_deref().unwrap_or(namespace);
        if let Some(ns) = namespace_filter
            && namespace != ns
        {
            continue;
        }
        if let Some(grp) = group_filter
            && group != grp
        {
            continue;
        }
        if let Some(risk) = risk_filter
            && spec.risk != risk
        {
            continue;
        }
        entries.push(json!({
            "name": spec.name,
            "mcpName": spec.mcp_tool_name(),
            "description": spec.description,
            "namespace": namespace,
            "group": group,
            "risk": spec.risk,
            "executionMode": spec.execution_mode,
            "aliases": spec.aliases,
            "inputSchema": spec.input_schema,
            "outputSchema": spec.output_schema,
            "exposure": spec.exposure,
        }));
    }

    json!({
        "protocolVersion": CAPABILITY_PROTOCOL_VERSION,
        "count": entries.len(),
        "providers": registry.provider_ids(),
        "capabilities": entries,
    })
}

#[derive(Default)]
pub struct CapabilityRegistrar {
    pub(crate) specs: Vec<CapabilitySpec>,
    pub(crate) providers: Vec<Box<dyn CapabilityProvider>>,
    pub(crate) aliases: Vec<(String, String)>,
    pub(crate) handlers: Vec<(String, Arc<dyn CapabilityHandler>)>,
    #[cfg(feature = "control-plane")]
    pub(crate) async_handlers: Vec<(String, crate::control_plane::AsyncCapabilityHandler)>,
}

impl core::fmt::Debug for CapabilityRegistrar {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut s = f.debug_struct("CapabilityRegistrar");
        s.field("specs", &self.specs.len())
            .field("providers", &self.providers.len())
            .field("aliases", &self.aliases.len())
            .field("handlers", &self.handlers.len());
        #[cfg(feature = "control-plane")]
        s.field("async_handlers", &self.async_handlers.len());
        s.finish()
    }
}

impl CapabilityRegistrar {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_spec(&mut self, spec: CapabilitySpec) -> &mut Self {
        if let Some(existing) = self.specs.iter_mut().find(|s| s.name == spec.name) {
            *existing = spec;
        } else {
            self.specs.push(spec);
        }
        self
    }

    pub fn register_control_command(&mut self, command: ControlCommandSpec) -> &mut Self {
        if let Ok(spec) = CapabilitySpec::from_control_command(command) {
            self.register_spec(spec);
        }
        self
    }

    pub fn register_provider<P: CapabilityProvider + 'static>(&mut self, provider: P) -> &mut Self {
        self.providers.push(Box::new(provider));
        self
    }

    pub fn register_boxed_provider(&mut self, provider: Box<dyn CapabilityProvider>) -> &mut Self {
        self.providers.push(provider);
        self
    }

    pub fn register_alias(
        &mut self,
        alias: impl Into<String>,
        target: impl Into<String>,
    ) -> &mut Self {
        self.aliases.push((alias.into(), target.into()));
        self
    }

    pub fn register_handler(
        &mut self,
        name: impl Into<String>,
        handler: Arc<dyn CapabilityHandler>,
    ) -> &mut Self {
        self.handlers.push((name.into(), handler));
        self
    }

    pub fn register_capability(
        &mut self,
        spec: CapabilitySpec,
        handler: Arc<dyn CapabilityHandler>,
    ) -> &mut Self {
        let name = spec.name.clone();
        self.register_spec(spec);
        self.register_handler(name, handler);
        self
    }

    #[cfg(feature = "control-plane")]
    pub fn register_async_capability(
        &mut self,
        spec: CapabilitySpec,
        handler: crate::control_plane::AsyncCapabilityHandler,
    ) -> &mut Self {
        let name = spec.name.clone();
        self.register_spec(spec);
        self.async_handlers.push((name, handler));
        self
    }

    pub fn extend(&mut self, other: Self) -> &mut Self {
        for spec in other.specs {
            self.register_spec(spec);
        }
        self.providers.extend(other.providers);
        self.aliases.extend(other.aliases);
        self.handlers.extend(other.handlers);
        #[cfg(feature = "control-plane")]
        self.async_handlers.extend(other.async_handlers);
        self
    }

    #[must_use]
    pub fn specs(&self) -> &[CapabilitySpec] {
        &self.specs
    }

    #[must_use]
    pub fn all_specs(&self) -> Vec<CapabilitySpec> {
        let mut out = Vec::new();
        for provider in &self.providers {
            for spec in provider.specs() {
                if let Some(existing) = out
                    .iter_mut()
                    .find(|s: &&mut CapabilitySpec| s.name == spec.name)
                {
                    *existing = spec;
                } else {
                    out.push(spec);
                }
            }
        }
        for spec in &self.specs {
            if let Some(existing) = out.iter_mut().find(|s| s.name == spec.name) {
                *existing = spec.clone();
            } else {
                out.push(spec.clone());
            }
        }
        out
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        let base_empty = self.specs.is_empty()
            && self.providers.is_empty()
            && self.aliases.is_empty()
            && self.handlers.is_empty();
        #[cfg(feature = "control-plane")]
        {
            base_empty && self.async_handlers.is_empty()
        }
        #[cfg(not(feature = "control-plane"))]
        {
            base_empty
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SampleProvider;

    impl CapabilityProvider for SampleProvider {
        fn provider_id(&self) -> &str {
            "sample.provider"
        }

        fn specs(&self) -> Vec<CapabilitySpec> {
            vec![
                CapabilitySpec::new(
                    "scene.inspect",
                    "Inspect current scene",
                    CommandRisk::ReadOnly,
                    json!({ "type": "object", "properties": {} }),
                )
                .expect("valid spec")
                .with_group("scene"),
            ]
        }
    }

    #[test]
    fn builtin_lifecycle_specs_have_expected_names_risks_and_sync_mode() {
        let specs = builtin_lifecycle_capability_specs();
        assert_eq!(specs.len(), 4);

        let by_name: std::collections::BTreeMap<&str, &CapabilitySpec> =
            specs.iter().map(|s| (s.name.as_str(), s)).collect();

        let caps = by_name[CAPABILITY_APP_CAPABILITIES];
        assert_eq!(caps.risk, CommandRisk::ReadOnly);
        assert_eq!(caps.execution_mode, ExecutionMode::Sync);
        assert_eq!(caps.mcp_tool_name(), "app_capabilities");

        let ver = by_name[CAPABILITY_APP_VERSION];
        assert_eq!(ver.risk, CommandRisk::ReadOnly);
        assert_eq!(ver.execution_mode, ExecutionMode::Sync);
        assert_eq!(ver.mcp_tool_name(), "app_version");

        let health = by_name[CAPABILITY_APP_HEALTH];
        assert_eq!(health.risk, CommandRisk::ReadOnly);
        assert_eq!(health.execution_mode, ExecutionMode::Sync);
        assert_eq!(health.mcp_tool_name(), "app_health");

        let exit = by_name[CAPABILITY_APP_GRACEFUL_EXIT];
        assert_eq!(exit.risk, CommandRisk::Destructive);
        assert_eq!(exit.execution_mode, ExecutionMode::Sync);
        assert_eq!(exit.mcp_tool_name(), "app_graceful_exit");
    }

    #[test]
    fn capabilities_introspection_payload_filters_by_namespace_group_and_risk() {
        let mut reg = CapabilityRegistry::new();
        reg.register_provider(&BuiltinLifecycleCapabilityProvider)
            .expect("register builtin lifecycle provider");
        reg.register_provider(&SampleProvider)
            .expect("register sample provider");

        let all = build_capabilities_introspection_payload(&reg, &json!({}));
        assert_eq!(all["protocolVersion"], json!(CAPABILITY_PROTOCOL_VERSION));
        assert_eq!(all["count"], json!(5));

        let scene_only =
            build_capabilities_introspection_payload(&reg, &json!({ "namespace": "scene" }));
        assert_eq!(scene_only["count"], json!(1));
        assert_eq!(
            scene_only["capabilities"][0]["name"],
            json!("scene.inspect")
        );
        assert_eq!(
            scene_only["capabilities"][0]["mcpName"],
            json!("scene_inspect")
        );

        let destructive_only =
            build_capabilities_introspection_payload(&reg, &json!({ "risk": "destructive" }));
        assert_eq!(destructive_only["count"], json!(1));
        assert_eq!(
            destructive_only["capabilities"][0]["name"],
            json!(CAPABILITY_APP_GRACEFUL_EXIT)
        );
    }

    #[test]
    fn capability_registrar_deduplicates_specs_and_collects_providers() {
        let mut registrar = CapabilityRegistrar::new();
        assert!(registrar.is_empty());
        registrar.register_provider(SampleProvider);
        registrar.register_spec(
            CapabilitySpec::new(
                "scene.inspect",
                "Updated inspect description",
                CommandRisk::ReadOnly,
                json!({ "type": "object" }),
            )
            .expect("valid spec"),
        );
        assert!(!registrar.is_empty());
        let specs = registrar.all_specs();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].description, "Updated inspect description");
    }

    #[test]
    fn graceful_exit_decision_helpers_preserve_structured_capability_errors() {
        assert_eq!(GracefulExitDecision::allow(), GracefulExitDecision::Allow);
        let busy = GracefulExitDecision::busy("render export in progress");
        match busy {
            GracefulExitDecision::Deny(err) => assert_eq!(err.code(), "busy"),
            GracefulExitDecision::Allow => panic!("expected deny"),
        }
        let denied = GracefulExitDecision::permission_denied("unsaved project");
        match denied {
            GracefulExitDecision::Deny(err) => assert_eq!(err.code(), "permission_denied"),
            GracefulExitDecision::Allow => panic!("expected deny"),
        }
    }
}
