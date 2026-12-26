use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::schema::SettingSchemaRegistry;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "level", rename_all = "snake_case")]
pub enum ResetLevel {
    Item { key: String },
    Domain { domain: String },
    All,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResetOutcome {
    pub reset_keys: Vec<String>,
    pub skipped_keys: Vec<String>,
}

impl ResetOutcome {
    #[must_use]
    pub fn any_changed(&self) -> bool {
        !self.reset_keys.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeadKeyReport {
    pub dangling_definitions: Vec<String>,
    pub unregistered_keys: Vec<String>,
}

impl DeadKeyReport {
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.dangling_definitions.is_empty() && self.unregistered_keys.is_empty()
    }
}

pub struct DeadKeyGuard;

impl DeadKeyGuard {
    #[must_use]
    pub fn audit<'a, I>(schema: &SettingSchemaRegistry, live_keys: I) -> DeadKeyReport
    where
        I: IntoIterator<Item = &'a str>,
    {
        let live_set: BTreeSet<&str> = live_keys.into_iter().collect();

        let dangling_definitions = schema
            .all_keys()
            .filter(|k| !live_set.contains(k))
            .map(str::to_owned)
            .collect();
        let unregistered_keys = live_set
            .iter()
            .copied()
            .filter(|k| !schema.contains(k))
            .map(str::to_owned)
            .collect();

        DeadKeyReport {
            dangling_definitions,
            unregistered_keys,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResetRegistry {
    bound_keys: BTreeSet<String>,
}

impl ResetRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_bound_key(&mut self, key: impl Into<String>) {
        self.bound_keys.insert(key.into());
    }

    pub fn register_bound_keys<I, S>(&mut self, keys: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for key in keys {
            self.bound_keys.insert(key.into());
        }
    }

    pub fn unregister_bound_key(&mut self, key: &str) -> bool {
        self.bound_keys.remove(key)
    }

    pub fn bound_keys(&self) -> impl Iterator<Item = &str> {
        self.bound_keys.iter().map(String::as_str)
    }

    #[must_use]
    pub fn audit_dead_keys(&self, schema: &SettingSchemaRegistry) -> DeadKeyReport {
        DeadKeyGuard::audit(schema, self.bound_keys())
    }

    #[must_use]
    pub fn plan_reset(
        &self,
        schema: &SettingSchemaRegistry,
        level: &ResetLevel,
    ) -> (Vec<String>, Vec<String>) {
        let mut to_reset = Vec::new();
        let mut skipped = Vec::new();

        match level {
            ResetLevel::Item { key } => {
                if let Some(def) = schema.get(key) {
                    if def.reset_scope.allows_item_reset() {
                        to_reset.push(def.id.clone());
                    } else {
                        skipped.push(def.id.clone());
                    }
                }
            }
            ResetLevel::Domain { domain } => {
                for def in schema.by_domain(domain) {
                    if def.reset_scope.allows_domain_or_all_reset() {
                        to_reset.push(def.id.clone());
                    } else {
                        skipped.push(def.id.clone());
                    }
                }
            }
            ResetLevel::All => {
                for def in schema.iter() {
                    if def.reset_scope.allows_domain_or_all_reset() {
                        to_reset.push(def.id.clone());
                    } else {
                        skipped.push(def.id.clone());
                    }
                }
            }
        }

        (to_reset, skipped)
    }

    #[must_use]
    pub fn is_value_modified(
        schema: &SettingSchemaRegistry,
        key: &str,
        current_value: &Value,
    ) -> bool {
        schema
            .get(key)
            .is_some_and(|def| !json_values_equivalent(&def.default_value, current_value))
    }
}

#[must_use]
pub fn json_values_equivalent(lhs: &Value, rhs: &Value) -> bool {
    if lhs == rhs {
        return true;
    }
    if let (Some(a), Some(b)) = (lhs.as_i64(), rhs.as_i64()) {
        return a == b;
    }
    if let (Some(a), Some(b)) = (lhs.as_u64(), rhs.as_u64()) {
        return a == b;
    }
    if (lhs.is_i64() || lhs.is_u64()) && (rhs.is_i64() || rhs.is_u64()) {
        return false;
    }
    if let (Some(a), Some(b)) = (lhs.as_f64(), rhs.as_f64()) {
        return a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-6;
    }
    false
}
