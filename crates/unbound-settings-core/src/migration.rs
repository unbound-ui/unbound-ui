use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map, Value};

pub const CURRENT_SCHEMA_VERSION: u32 = 1;

pub type MigrationFn = Box<dyn Fn(&mut Map<String, Value>) -> Result<(), String> + Send + Sync>;

pub struct Migration {
    pub from_version: u32,
    pub to_version: u32,
    pub description: String,
    apply: MigrationFn,
}

impl fmt::Debug for Migration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Migration")
            .field("from_version", &self.from_version)
            .field("to_version", &self.to_version)
            .field("description", &self.description)
            .finish()
    }
}

impl Migration {
    #[must_use]
    pub fn new<F>(
        from_version: u32,
        to_version: u32,
        description: impl Into<String>,
        apply: F,
    ) -> Self
    where
        F: Fn(&mut Map<String, Value>) -> Result<(), String> + Send + Sync + 'static,
    {
        Self {
            from_version,
            to_version,
            description: description.into(),
            apply: Box::new(apply),
        }
    }

    pub fn run(&self, root: &mut Map<String, Value>) -> Result<(), String> {
        (self.apply)(root)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MigrationError {
    FutureSchemaVersion {
        found: u32,
        current: u32,
    },
    InvalidRootDocument,
    InvalidSchemaVersionField,
    MissingMigrationStep {
        from: u32,
        target: u32,
    },
    InvalidMigrationRegistration {
        detail: String,
    },
    StepFailed {
        from_version: u32,
        to_version: u32,
        reason: String,
    },
}

impl fmt::Display for MigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FutureSchemaVersion { found, current } => write!(
                f,
                "future schema version {found} exceeds supported version {current}; refusing to overwrite"
            ),
            Self::InvalidRootDocument => write!(f, "settings document root must be a JSON object"),
            Self::InvalidSchemaVersionField => {
                write!(f, "schema_version must be a non-negative integer")
            }
            Self::MissingMigrationStep { from, target } => write!(
                f,
                "no migration step registered from schema version {from} towards {target}"
            ),
            Self::InvalidMigrationRegistration { detail } => {
                write!(f, "invalid migration registration: {detail}")
            }
            Self::StepFailed {
                from_version,
                to_version,
                reason,
            } => write!(
                f,
                "migration v{from_version} -> v{to_version} failed: {reason}"
            ),
        }
    }
}

impl std::error::Error for MigrationError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationReport {
    pub initial_version: u32,
    pub final_version: u32,
    pub applied_steps: Vec<(u32, u32, String)>,
}

impl MigrationReport {
    #[must_use]
    pub fn was_migrated(&self) -> bool {
        !self.applied_steps.is_empty()
    }
}

#[derive(Debug)]
pub struct MigrationPipeline {
    target_version: u32,
    steps: BTreeMap<u32, Migration>,
}

impl Default for MigrationPipeline {
    fn default() -> Self {
        Self::new(CURRENT_SCHEMA_VERSION)
    }
}

impl MigrationPipeline {
    #[must_use]
    pub const fn new(target_version: u32) -> Self {
        Self {
            target_version,
            steps: BTreeMap::new(),
        }
    }

    #[must_use]
    pub const fn target_version(&self) -> u32 {
        self.target_version
    }

    pub fn register(&mut self, migration: Migration) -> Result<(), MigrationError> {
        if migration.to_version <= migration.from_version {
            return Err(MigrationError::InvalidMigrationRegistration {
                detail: format!(
                    "to_version ({}) must be greater than from_version ({})",
                    migration.to_version, migration.from_version
                ),
            });
        }
        if migration.to_version > self.target_version {
            return Err(MigrationError::InvalidMigrationRegistration {
                detail: format!(
                    "to_version ({}) exceeds pipeline target_version ({})",
                    migration.to_version, self.target_version
                ),
            });
        }
        if self.steps.contains_key(&migration.from_version) {
            return Err(MigrationError::InvalidMigrationRegistration {
                detail: format!(
                    "duplicate migration registered for from_version {}",
                    migration.from_version
                ),
            });
        }
        self.steps.insert(migration.from_version, migration);
        Ok(())
    }

    pub fn read_version(root: &Map<String, Value>) -> Result<u32, MigrationError> {
        match root.get("schema_version") {
            None => Ok(0),
            Some(v) => {
                let raw = v
                    .as_u64()
                    .ok_or(MigrationError::InvalidSchemaVersionField)?;
                u32::try_from(raw).map_err(|_| MigrationError::InvalidSchemaVersionField)
            }
        }
    }

    pub fn migrate_value(&self, doc: &mut Value) -> Result<MigrationReport, MigrationError> {
        let root = doc
            .as_object_mut()
            .ok_or(MigrationError::InvalidRootDocument)?;
        let initial_version = Self::read_version(root)?;

        if initial_version > self.target_version {
            return Err(MigrationError::FutureSchemaVersion {
                found: initial_version,
                current: self.target_version,
            });
        }

        let mut current = initial_version;
        let mut applied_steps = Vec::new();

        if current == 0
            && !self.steps.contains_key(&0)
            && self.target_version == CURRENT_SCHEMA_VERSION
        {
            root.insert(
                "schema_version".to_owned(),
                Value::from(self.target_version),
            );
            return Ok(MigrationReport {
                initial_version,
                final_version: self.target_version,
                applied_steps,
            });
        }

        while current < self.target_version {
            let step = self
                .steps
                .get(&current)
                .ok_or(MigrationError::MissingMigrationStep {
                    from: current,
                    target: self.target_version,
                })?;
            step.run(root)
                .map_err(|reason| MigrationError::StepFailed {
                    from_version: step.from_version,
                    to_version: step.to_version,
                    reason,
                })?;
            current = step.to_version;
            root.insert("schema_version".to_owned(), Value::from(current));
            applied_steps.push((step.from_version, step.to_version, step.description.clone()));
        }

        Ok(MigrationReport {
            initial_version,
            final_version: current,
            applied_steps,
        })
    }
}

pub fn migrate_legacy_drag_threshold_in_document(root: &mut Map<String, Value>) -> bool {
    let Some(section) = root
        .get_mut("input_and_search")
        .and_then(Value::as_object_mut)
    else {
        return false;
    };
    let has_drag_guard = section.get("drag_guard").is_some_and(|val| match val {
        Value::Null => false,
        Value::Object(map) => !map.is_empty(),
        _ => true,
    });
    if has_drag_guard {
        return false;
    }
    let Some(legacy_px) = section
        .get("mouse_drag_threshold_px")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
    else {
        return false;
    };
    let clamped_dp = legacy_px.max(crate::model::MIN_DRAG_GUARD_START_DP);
    let mut drag_guard = Map::new();
    drag_guard.insert("drag_start_dp".to_owned(), Value::from(clamped_dp));
    section.insert("drag_guard".to_owned(), Value::Object(drag_guard));
    true
}
