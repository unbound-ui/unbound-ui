use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;

use crate::capability::naming::{to_mcp_tool_name, validate_capability_name};
use crate::capability::types::{
    CapabilityError, CapabilityProvider, CapabilityRisk, CapabilitySpec, ExecutionMode,
};
use crate::control_plane_types::ControlCommandSpec;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CapabilityFilter<'a> {
    pub namespace: Option<&'a str>,
    pub group: Option<&'a str>,
    pub risk: Option<CapabilityRisk>,
    pub execution_mode: Option<ExecutionMode>,
    pub mcp_only: bool,
    pub cli_only: bool,
    pub palette_only: bool,
    pub host_ipc_only: bool,
}

impl<'a> CapabilityFilter<'a> {
    #[must_use]
    pub fn matches(&self, spec: &CapabilitySpec) -> bool {
        if let Some(ns) = self.namespace
            && spec.namespace() != Some(ns)
        {
            return false;
        }
        if let Some(group) = self.group
            && spec.group.as_deref() != Some(group)
        {
            return false;
        }
        if let Some(risk) = self.risk
            && spec.risk != risk
        {
            return false;
        }
        if let Some(mode) = self.execution_mode
            && spec.execution_mode != mode
        {
            return false;
        }
        if self.mcp_only && !spec.exposure.mcp {
            return false;
        }
        if self.cli_only && !spec.exposure.cli {
            return false;
        }
        if self.palette_only && !spec.exposure.palette {
            return false;
        }
        if self.host_ipc_only && !spec.exposure.host_ipc {
            return false;
        }
        true
    }
}

#[derive(Debug, Clone, Default)]
pub struct CapabilityRegistry {
    specs: BTreeMap<String, CapabilitySpec>,
    aliases: BTreeMap<String, String>,
    mcp_index: BTreeMap<String, String>,
    providers: BTreeSet<String>,
}

impl CapabilityRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.specs.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.specs.is_empty()
    }

    pub fn register(&mut self, spec: CapabilitySpec) -> Result<(), CapabilityError> {
        spec.validate()?;

        if self.specs.contains_key(&spec.name) || self.aliases.contains_key(&spec.name) {
            return Err(CapabilityError::invalid_input_with_details(
                format!("capability '{}' is already registered", spec.name),
                json!({
                    "kind": "name_collision",
                    "name": spec.name,
                }),
            ));
        }

        let primary_mcp = to_mcp_tool_name(&spec.name);
        if let Some(existing) = self.mcp_index.get(&primary_mcp) {
            return Err(CapabilityError::invalid_input_with_details(
                format!(
                    "MCP tool name collision: '{}' maps to '{}' which is already claimed by '{}'",
                    spec.name, primary_mcp, existing
                ),
                json!({
                    "kind": "mcp_name_collision",
                    "name": spec.name,
                    "mcp_name": primary_mcp,
                    "existing": existing,
                }),
            ));
        }

        let mut seen_aliases = BTreeSet::new();
        let mut alias_mcp_entries = Vec::with_capacity(spec.aliases.len());
        for alias in &spec.aliases {
            if !seen_aliases.insert(alias.as_str()) {
                return Err(CapabilityError::invalid_input_with_details(
                    format!("duplicate alias '{}' in capability '{}'", alias, spec.name),
                    json!({
                        "kind": "duplicate_alias",
                        "name": spec.name,
                        "alias": alias,
                    }),
                ));
            }
            if self.specs.contains_key(alias) || self.aliases.contains_key(alias) {
                return Err(CapabilityError::invalid_input_with_details(
                    format!("capability alias '{alias}' is already registered"),
                    json!({
                        "kind": "alias_collision",
                        "name": spec.name,
                        "alias": alias,
                    }),
                ));
            }
            let alias_mcp = to_mcp_tool_name(alias);
            if alias_mcp == primary_mcp {
                return Err(CapabilityError::invalid_input_with_details(
                    format!(
                        "MCP tool name collision: alias '{}' and primary '{}' both map to '{}'",
                        alias, spec.name, alias_mcp
                    ),
                    json!({
                        "kind": "mcp_name_collision",
                        "name": spec.name,
                        "alias": alias,
                        "mcp_name": alias_mcp,
                    }),
                ));
            }
            if let Some(existing) = self.mcp_index.get(&alias_mcp) {
                return Err(CapabilityError::invalid_input_with_details(
                    format!(
                        "MCP tool name collision: alias '{alias}' maps to '{alias_mcp}' which is already claimed by '{existing}'"
                    ),
                    json!({
                        "kind": "mcp_name_collision",
                        "name": spec.name,
                        "alias": alias,
                        "mcp_name": alias_mcp,
                        "existing": existing,
                    }),
                ));
            }
            if alias_mcp_entries
                .iter()
                .any(|(_, mapped)| mapped == &alias_mcp)
            {
                return Err(CapabilityError::invalid_input_with_details(
                    format!(
                        "MCP tool name collision among aliases of '{}': '{}' maps to '{}'",
                        spec.name, alias, alias_mcp
                    ),
                    json!({
                        "kind": "mcp_name_collision",
                        "name": spec.name,
                        "alias": alias,
                        "mcp_name": alias_mcp,
                    }),
                ));
            }
            alias_mcp_entries.push((alias.clone(), alias_mcp));
        }

        let primary_name = spec.name.clone();
        self.mcp_index.insert(primary_mcp, primary_name.clone());
        for (alias, alias_mcp) in alias_mcp_entries {
            self.aliases.insert(alias, primary_name.clone());
            self.mcp_index.insert(alias_mcp, primary_name.clone());
        }
        self.specs.insert(primary_name, spec);
        Ok(())
    }

    pub fn register_alias(
        &mut self,
        alias: impl Into<String>,
        target_name: &str,
    ) -> Result<(), CapabilityError> {
        let alias = alias.into();
        validate_capability_name(&alias)?;
        let canonical = self
            .resolve_name(target_name)
            .map(str::to_owned)
            .ok_or_else(|| {
                CapabilityError::not_found(
                    format!("target capability '{target_name}' not found"),
                    Some(target_name.to_owned()),
                )
            })?;

        if self.specs.contains_key(&alias) || self.aliases.contains_key(&alias) {
            return Err(CapabilityError::invalid_input_with_details(
                format!("capability alias '{alias}' is already registered"),
                json!({
                    "kind": "alias_collision",
                    "alias": alias,
                    "target": canonical,
                }),
            ));
        }

        let alias_mcp = to_mcp_tool_name(&alias);
        if let Some(existing) = self.mcp_index.get(&alias_mcp) {
            return Err(CapabilityError::invalid_input_with_details(
                format!(
                    "MCP tool name collision: alias '{alias}' maps to '{alias_mcp}' which is already claimed by '{existing}'"
                ),
                json!({
                    "kind": "mcp_name_collision",
                    "alias": alias,
                    "mcp_name": alias_mcp,
                    "existing": existing,
                }),
            ));
        }

        self.aliases.insert(alias.clone(), canonical.clone());
        self.mcp_index.insert(alias_mcp, canonical.clone());
        if let Some(spec) = self.specs.get_mut(&canonical) {
            spec.aliases.push(alias);
        }
        Ok(())
    }

    pub fn register_control_command(
        &mut self,
        cmd: ControlCommandSpec,
    ) -> Result<(), CapabilityError> {
        let spec = CapabilitySpec::from_control_command(cmd)?;
        self.register(spec)
    }

    pub fn register_provider(
        &mut self,
        provider: &dyn CapabilityProvider,
    ) -> Result<(), CapabilityError> {
        let provider_id = provider.provider_id().trim();
        if provider_id.is_empty() {
            return Err(CapabilityError::invalid_input(
                "capability provider id must not be empty",
            ));
        }
        if self.providers.contains(provider_id) {
            return Err(CapabilityError::invalid_input_with_details(
                format!("capability provider '{provider_id}' is already registered"),
                json!({
                    "kind": "provider_collision",
                    "provider_id": provider_id,
                }),
            ));
        }

        let mut staged = self.clone();
        staged.providers.insert(provider_id.to_owned());
        for spec in provider.specs() {
            staged.register(spec)?;
        }
        *self = staged;
        Ok(())
    }

    #[must_use]
    pub fn resolve_name<'a>(&'a self, name_or_alias: &'a str) -> Option<&'a str> {
        if let Some((canonical, _)) = self.specs.get_key_value(name_or_alias) {
            return Some(canonical.as_str());
        }
        self.aliases.get(name_or_alias).map(String::as_str)
    }

    #[must_use]
    pub fn get(&self, name_or_alias: &str) -> Option<&CapabilitySpec> {
        let canonical = self.resolve_name(name_or_alias)?;
        self.specs.get(canonical)
    }

    pub fn require(&self, name_or_alias: &str) -> Result<&CapabilitySpec, CapabilityError> {
        self.get(name_or_alias).ok_or_else(|| {
            CapabilityError::not_found(
                format!("capability '{name_or_alias}' not found"),
                Some(name_or_alias.to_owned()),
            )
        })
    }

    #[must_use]
    pub fn resolve_mcp_tool_name(&self, mcp_name: &str) -> Option<&str> {
        self.mcp_index.get(mcp_name).map(String::as_str)
    }

    #[must_use]
    pub fn get_by_mcp_name(&self, mcp_name: &str) -> Option<&CapabilitySpec> {
        let canonical = self.resolve_mcp_tool_name(mcp_name)?;
        self.specs.get(canonical)
    }

    #[must_use]
    pub fn contains(&self, name_or_alias: &str) -> bool {
        self.resolve_name(name_or_alias).is_some()
    }

    #[must_use]
    pub fn list(&self) -> Vec<&CapabilitySpec> {
        self.specs.values().collect()
    }

    #[must_use]
    pub fn filter(&self, filter: CapabilityFilter<'_>) -> Vec<&CapabilitySpec> {
        self.specs
            .values()
            .filter(|spec| filter.matches(spec))
            .collect()
    }

    #[must_use]
    pub fn by_namespace(&self, namespace: &str) -> Vec<&CapabilitySpec> {
        self.filter(CapabilityFilter {
            namespace: Some(namespace),
            ..CapabilityFilter::default()
        })
    }

    #[must_use]
    pub fn by_risk(&self, risk: CapabilityRisk) -> Vec<&CapabilitySpec> {
        self.filter(CapabilityFilter {
            risk: Some(risk),
            ..CapabilityFilter::default()
        })
    }

    #[must_use]
    pub fn mcp_tool_entries(&self) -> Vec<(String, &CapabilitySpec)> {
        self.mcp_index
            .iter()
            .filter_map(|(mcp_name, canonical)| {
                let spec = self.specs.get(canonical)?;
                if spec.exposure.mcp {
                    Some((mcp_name.clone(), spec))
                } else {
                    None
                }
            })
            .collect()
    }

    #[must_use]
    pub fn provider_ids(&self) -> Vec<&str> {
        self.providers.iter().map(String::as_str).collect()
    }
}
