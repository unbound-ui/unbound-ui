use std::collections::BTreeSet;
use std::fmt;

use crate::theme_file::{CURRENT_THEME_SCHEMA_VERSION, ThemeFile};
use crate::validation::{DiagnosticSeverity, ThemeDiagnostic, ThemeDiagnostics};

pub const DIAG_THEME_MIGRATION_STEP_APPLIED: &str = "THEME_MIGRATION_STEP_APPLIED";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeMigrationError {
    InvalidJson(String),
    InvalidRootType { found: &'static str },
    MissingSchemaVersion,
    InvalidSchemaVersion { detail: String },
    UnsupportedFutureVersion { found: u32, max_supported: u32 },
    InvalidMigrationChain { detail: String },
    MissingMigrationStep { from: u32, to: u32 },
    StepFailed { from: u32, to: u32, detail: String },
    InvalidMigratedTheme(String),
}

impl fmt::Display for ThemeMigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(msg) => write!(f, "invalid theme JSON: {msg}"),
            Self::InvalidRootType { found } => {
                write!(f, "theme JSON root must be an object, found {found}")
            }
            Self::MissingSchemaVersion => write!(f, "missing required field `schema_version`"),
            Self::InvalidSchemaVersion { detail } => {
                write!(f, "invalid `schema_version`: {detail}")
            }
            Self::UnsupportedFutureVersion {
                found,
                max_supported,
            } => write!(
                f,
                "unsupported future theme schema_version {found} (max supported: {max_supported})"
            ),
            Self::InvalidMigrationChain { detail } => {
                write!(f, "invalid theme migration chain: {detail}")
            }
            Self::MissingMigrationStep { from, to } => {
                write!(f, "missing migration step from v{from} to v{to}")
            }
            Self::StepFailed { from, to, detail } => {
                write!(f, "migration step v{from} -> v{to} failed: {detail}")
            }
            Self::InvalidMigratedTheme(msg) => {
                write!(f, "failed to deserialize migrated theme file: {msg}")
            }
        }
    }
}

impl std::error::Error for ThemeMigrationError {}

#[derive(Copy, Clone, Debug)]
pub struct MigrationStep {
    pub from_version: u32,
    pub to_version: u32,
    pub migrate: fn(&mut serde_json::Value) -> Result<Vec<ThemeDiagnostic>, ThemeMigrationError>,
}

impl MigrationStep {
    #[must_use]
    pub const fn new(
        from_version: u32,
        to_version: u32,
        migrate: fn(&mut serde_json::Value) -> Result<Vec<ThemeDiagnostic>, ThemeMigrationError>,
    ) -> Self {
        Self {
            from_version,
            to_version,
            migrate,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeMigrationOutcome {
    pub value: serde_json::Value,
    pub from_version: u32,
    pub to_version: u32,
    pub steps_applied: usize,
    pub diagnostics: ThemeDiagnostics,
}

impl ThemeMigrationOutcome {
    #[must_use]
    pub const fn was_migrated(&self) -> bool {
        self.steps_applied > 0
    }

    pub fn into_theme_file(self) -> Result<(ThemeFile, ThemeDiagnostics), ThemeMigrationError> {
        let file = serde_json::from_value(self.value)
            .map_err(|err| ThemeMigrationError::InvalidMigratedTheme(err.to_string()))?;
        Ok((file, self.diagnostics))
    }
}

#[derive(Clone, Debug)]
pub struct ThemeMigrator {
    target_version: u32,
    steps: Vec<MigrationStep>,
}

impl Default for ThemeMigrator {
    fn default() -> Self {
        Self::builtin()
    }
}

impl ThemeMigrator {
    #[must_use]
    pub fn builtin() -> Self {
        Self {
            target_version: CURRENT_THEME_SCHEMA_VERSION,
            steps: Vec::new(),
        }
    }

    pub fn new(
        target_version: u32,
        mut steps: Vec<MigrationStep>,
    ) -> Result<Self, ThemeMigrationError> {
        if target_version == 0 {
            return Err(ThemeMigrationError::InvalidMigrationChain {
                detail: "target_version must be >= 1".to_owned(),
            });
        }
        let mut seen_from = BTreeSet::new();
        for step in &steps {
            if step.from_version == 0 {
                return Err(ThemeMigrationError::InvalidMigrationChain {
                    detail: "step from_version must be >= 1".to_owned(),
                });
            }
            let expected_to = step.from_version.checked_add(1).ok_or_else(|| {
                ThemeMigrationError::InvalidMigrationChain {
                    detail: format!("step from_version {} overflows u32", step.from_version),
                }
            })?;
            if step.to_version != expected_to {
                return Err(ThemeMigrationError::InvalidMigrationChain {
                    detail: format!(
                        "step v{} -> v{} must increment schema_version by exactly 1",
                        step.from_version, step.to_version
                    ),
                });
            }
            if step.to_version > target_version {
                return Err(ThemeMigrationError::InvalidMigrationChain {
                    detail: format!(
                        "step v{} -> v{} exceeds target_version v{target_version}",
                        step.from_version, step.to_version
                    ),
                });
            }
            if !seen_from.insert(step.from_version) {
                return Err(ThemeMigrationError::InvalidMigrationChain {
                    detail: format!("duplicate migration step from v{}", step.from_version),
                });
            }
        }
        steps.sort_by_key(|step| step.from_version);
        Ok(Self {
            target_version,
            steps,
        })
    }

    #[must_use]
    pub const fn target_version(&self) -> u32 {
        self.target_version
    }

    #[must_use]
    pub fn steps(&self) -> &[MigrationStep] {
        &self.steps
    }

    pub fn migrate_value(
        &self,
        mut value: serde_json::Value,
    ) -> Result<ThemeMigrationOutcome, ThemeMigrationError> {
        let from_version = extract_schema_version(&value)?;
        if from_version > self.target_version {
            return Err(ThemeMigrationError::UnsupportedFutureVersion {
                found: from_version,
                max_supported: self.target_version,
            });
        }
        if from_version == self.target_version {
            return Ok(ThemeMigrationOutcome {
                value,
                from_version,
                to_version: from_version,
                steps_applied: 0,
                diagnostics: ThemeDiagnostics::new(),
            });
        }

        let mut diagnostics = ThemeDiagnostics::new();
        let mut current = from_version;
        let mut steps_applied = 0usize;

        while current < self.target_version {
            let next = current + 1;
            let step = self
                .steps
                .iter()
                .find(|candidate| candidate.from_version == current && candidate.to_version == next)
                .ok_or(ThemeMigrationError::MissingMigrationStep {
                    from: current,
                    to: next,
                })?;

            let step_diagnostics = (step.migrate)(&mut value)?;
            let Some(root_obj) = value.as_object_mut() else {
                return Err(ThemeMigrationError::StepFailed {
                    from: current,
                    to: next,
                    detail: format!(
                        "migration step replaced root JSON object with {}",
                        json_type_name(&value)
                    ),
                });
            };
            root_obj.insert("schema_version".to_owned(), serde_json::Value::from(next));

            diagnostics.push(ThemeDiagnostic::new(
                DiagnosticSeverity::Info,
                DIAG_THEME_MIGRATION_STEP_APPLIED,
                "schema_version",
                format!("migrated theme schema from v{current} to v{next}"),
                None,
            ));
            for item in step_diagnostics {
                diagnostics.push(item);
            }

            current = next;
            steps_applied += 1;
        }

        Ok(ThemeMigrationOutcome {
            value,
            from_version,
            to_version: current,
            steps_applied,
            diagnostics,
        })
    }

    pub fn migrate_json_str(
        &self,
        input: &str,
    ) -> Result<ThemeMigrationOutcome, ThemeMigrationError> {
        let value: serde_json::Value = serde_json::from_str(input)
            .map_err(|err| ThemeMigrationError::InvalidJson(err.to_string()))?;
        self.migrate_value(value)
    }

    pub fn migrate_to_theme_file(
        &self,
        input: &str,
    ) -> Result<(ThemeFile, ThemeDiagnostics), ThemeMigrationError> {
        self.migrate_json_str(input)?.into_theme_file()
    }
}

pub fn migrate_theme_json(
    value: serde_json::Value,
) -> Result<ThemeMigrationOutcome, ThemeMigrationError> {
    ThemeMigrator::builtin().migrate_value(value)
}

pub fn migrate_theme_json_str(input: &str) -> Result<ThemeMigrationOutcome, ThemeMigrationError> {
    ThemeMigrator::builtin().migrate_json_str(input)
}

pub fn migrate_and_parse_theme_file(
    input: &str,
) -> Result<(ThemeFile, ThemeDiagnostics), ThemeMigrationError> {
    ThemeMigrator::builtin().migrate_to_theme_file(input)
}

fn extract_schema_version(value: &serde_json::Value) -> Result<u32, ThemeMigrationError> {
    let Some(obj) = value.as_object() else {
        return Err(ThemeMigrationError::InvalidRootType {
            found: json_type_name(value),
        });
    };
    let Some(raw_version) = obj.get("schema_version") else {
        return Err(ThemeMigrationError::MissingSchemaVersion);
    };
    let Some(as_u64) = raw_version.as_u64() else {
        return Err(ThemeMigrationError::InvalidSchemaVersion {
            detail: format!(
                "expected positive integer, found {} ({raw_version})",
                json_type_name(raw_version)
            ),
        });
    };
    if as_u64 == 0 {
        return Err(ThemeMigrationError::InvalidSchemaVersion {
            detail: "schema_version must be >= 1, found 0".to_owned(),
        });
    }
    u32::try_from(as_u64).map_err(|_| ThemeMigrationError::InvalidSchemaVersion {
        detail: format!("schema_version {as_u64} exceeds u32::MAX"),
    })
}

const fn json_type_name(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "boolean",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::theme_file::{from_json_str, to_json_string_pretty};

    fn synthetic_step_v1_to_v2(
        value: &mut serde_json::Value,
    ) -> Result<Vec<ThemeDiagnostic>, ThemeMigrationError> {
        let mut logs = Vec::new();
        if let Some(overlays) = value
            .as_object_mut()
            .and_then(|root| root.get_mut("overlays"))
            .and_then(serde_json::Value::as_object_mut)
            && let Some(legacy_blur) = overlays.remove("legacy_blur")
        {
            overlays.insert("blur_radius".to_owned(), legacy_blur);
            logs.push(ThemeDiagnostic::new(
                DiagnosticSeverity::Info,
                "SYNTHETIC_V1_TO_V2_RENAME_BLUR",
                "overlays.blur_radius",
                "renamed overlays.legacy_blur to overlays.blur_radius",
                None,
            ));
        }
        Ok(logs)
    }

    fn synthetic_step_v2_to_v3(
        value: &mut serde_json::Value,
    ) -> Result<Vec<ThemeDiagnostic>, ThemeMigrationError> {
        let mut logs = Vec::new();
        if let Some(intents) = value
            .as_object_mut()
            .and_then(|root| root.get_mut("intents"))
            .and_then(serde_json::Value::as_object_mut)
            && let Some(legacy_preset) = intents.remove("legacy_preset")
        {
            intents.insert("tint_preset".to_owned(), legacy_preset);
            logs.push(ThemeDiagnostic::new(
                DiagnosticSeverity::Info,
                "SYNTHETIC_V2_TO_V3_RENAME_PRESET",
                "intents.tint_preset",
                "renamed intents.legacy_preset to intents.tint_preset",
                None,
            ));
        }
        Ok(logs)
    }

    #[test]
    fn same_version_is_zero_overhead_passthrough() {
        let original = json!({
            "schema_version": CURRENT_THEME_SCHEMA_VERSION,
            "meta": {
                "id": "obsidian-custom",
                "name": "Obsidian Custom",
                "x_meta_flag": true
            },
            "overlays": {
                "blur_radius": 28.0
            },
            "agent_extension": {
                "origin": "synthetic-test"
            }
        });

        let outcome = migrate_theme_json(original.clone()).expect("same version must pass through");
        assert!(!outcome.was_migrated());
        assert_eq!(outcome.steps_applied, 0);
        assert_eq!(outcome.from_version, CURRENT_THEME_SCHEMA_VERSION);
        assert_eq!(outcome.to_version, CURRENT_THEME_SCHEMA_VERSION);
        assert!(outcome.diagnostics.is_empty());
        assert_eq!(outcome.value, original);

        let raw = serde_json::to_string(&original).expect("serialize fixture");
        let (theme_file, diagnostics) =
            migrate_and_parse_theme_file(&raw).expect("parse same-version theme file");
        assert!(diagnostics.is_empty());
        assert_eq!(theme_file.schema_version, CURRENT_THEME_SCHEMA_VERSION);
        assert_eq!(theme_file.overlays.blur_radius, Some(28.0));
        assert_eq!(
            theme_file.extra.get("agent_extension"),
            Some(&json!({ "origin": "synthetic-test" }))
        );
    }

    #[test]
    fn synthetic_chained_migration_steps_sequentially_with_info_logs() {
        let migrator = ThemeMigrator::new(
            3,
            vec![
                MigrationStep::new(2, 3, synthetic_step_v2_to_v3),
                MigrationStep::new(1, 2, synthetic_step_v1_to_v2),
            ],
        )
        .expect("valid synthetic chain");

        let v1_fixture = json!({
            "schema_version": 1,
            "meta": {
                "id": "legacy-glass",
                "name": "Legacy Glass"
            },
            "intents": {
                "theme_kind": "dark",
                "legacy_preset": "cool-slate"
            },
            "overlays": {
                "legacy_blur": 26.0
            }
        });

        let outcome = migrator
            .migrate_value(v1_fixture)
            .expect("chained v1 -> v2 -> v3 migration must succeed");
        assert!(outcome.was_migrated());
        assert_eq!(outcome.from_version, 1);
        assert_eq!(outcome.to_version, 3);
        assert_eq!(outcome.steps_applied, 2);
        assert_eq!(outcome.value["schema_version"], json!(3));
        assert_eq!(outcome.value["overlays"]["blur_radius"], json!(26.0));
        assert!(outcome.value["overlays"].get("legacy_blur").is_none());
        assert_eq!(outcome.value["intents"]["tint_preset"], json!("cool-slate"));
        assert!(outcome.value["intents"].get("legacy_preset").is_none());

        assert!(!outcome.diagnostics.has_errors());
        assert!(!outcome.diagnostics.has_warnings());
        assert_eq!(outcome.diagnostics.len(), 4);
        assert!(
            outcome
                .diagnostics
                .items
                .iter()
                .all(|item| item.severity == DiagnosticSeverity::Info)
        );
        assert_eq!(
            outcome.diagnostics.items[0].code,
            DIAG_THEME_MIGRATION_STEP_APPLIED
        );
        assert!(outcome.diagnostics.items[0].detail.contains("v1 to v2"));
        assert_eq!(
            outcome.diagnostics.items[1].code,
            "SYNTHETIC_V1_TO_V2_RENAME_BLUR"
        );
        assert_eq!(
            outcome.diagnostics.items[2].code,
            DIAG_THEME_MIGRATION_STEP_APPLIED
        );
        assert!(outcome.diagnostics.items[2].detail.contains("v2 to v3"));
        assert_eq!(
            outcome.diagnostics.items[3].code,
            "SYNTHETIC_V2_TO_V3_RENAME_PRESET"
        );

        let v2_fixture = json!({
            "schema_version": 2,
            "intents": {
                "legacy_preset": "warm-paper"
            }
        });
        let partial = migrator
            .migrate_value(v2_fixture)
            .expect("v2 -> v3 partial migration must succeed");
        assert_eq!(partial.from_version, 2);
        assert_eq!(partial.to_version, 3);
        assert_eq!(partial.steps_applied, 1);
        assert_eq!(partial.value["intents"]["tint_preset"], json!("warm-paper"));
    }

    #[test]
    fn missing_or_invalid_schema_version_returns_explicit_error() {
        let missing = json!({
            "overlays": { "blur_radius": 24.0 }
        });
        assert_eq!(
            migrate_theme_json(missing),
            Err(ThemeMigrationError::MissingSchemaVersion)
        );

        for invalid_root in [
            json!([]),
            json!("text"),
            json!(42),
            json!(true),
            json!(null),
        ] {
            assert!(matches!(
                migrate_theme_json(invalid_root),
                Err(ThemeMigrationError::InvalidRootType { .. })
            ));
        }

        for invalid_version in [
            json!(0),
            json!(-1),
            json!(1.5),
            json!("1"),
            json!(true),
            json!(null),
            json!([]),
            json!({}),
            json!(u64::from(u32::MAX) + 1),
        ] {
            let doc = json!({ "schema_version": invalid_version });
            assert!(
                matches!(
                    migrate_theme_json(doc),
                    Err(ThemeMigrationError::InvalidSchemaVersion { .. })
                ),
                "schema_version {invalid_version} must be rejected"
            );
        }

        assert!(matches!(
            migrate_theme_json_str("{ broken json"),
            Err(ThemeMigrationError::InvalidJson(_))
        ));
    }

    #[test]
    fn future_schema_version_returns_unsupported_future_version_error() {
        let future = json!({
            "schema_version": CURRENT_THEME_SCHEMA_VERSION + 1,
            "overlays": { "blur_radius": 20.0 }
        });
        assert_eq!(
            migrate_theme_json(future),
            Err(ThemeMigrationError::UnsupportedFutureVersion {
                found: CURRENT_THEME_SCHEMA_VERSION + 1,
                max_supported: CURRENT_THEME_SCHEMA_VERSION,
            })
        );

        let migrator =
            ThemeMigrator::new(2, vec![MigrationStep::new(1, 2, synthetic_step_v1_to_v2)])
                .expect("valid v2 migrator");
        let far_future = json!({ "schema_version": 99 });
        assert_eq!(
            migrator.migrate_value(far_future),
            Err(ThemeMigrationError::UnsupportedFutureVersion {
                found: 99,
                max_supported: 2,
            })
        );
    }

    #[test]
    fn unknown_extra_fields_are_preserved_across_chained_migration_and_theme_file_roundtrip() {
        let migrator = ThemeMigrator::new(
            3,
            vec![
                MigrationStep::new(1, 2, synthetic_step_v1_to_v2),
                MigrationStep::new(2, 3, synthetic_step_v2_to_v3),
            ],
        )
        .expect("valid synthetic chain");

        let v1_with_extras = json!({
            "schema_version": 1,
            "meta": {
                "id": "extra-fidelity",
                "name": "Extra Fidelity",
                "x_meta_tags": ["alpha", "beta"],
                "x_meta_rev": 7
            },
            "intents": {
                "theme_kind": "dark",
                "legacy_preset": "obsidian",
                "x_intent_payload": { "enabled": true, "ratio": 0.5 }
            },
            "overlays": {
                "legacy_blur": 30.0,
                "x_overlay_shader": "frosted-v9"
            },
            "metrics": {
                "ctrl_h": 34.0,
                "x_metrics_hint": [1, 2, 3]
            },
            "future_plugin": {
                "nested": [1, "two", { "three": true, "four": null }]
            },
            "agent_signature": "sha256:0123456789abcdef"
        });

        let migrated = migrator
            .migrate_value(v1_with_extras)
            .expect("migration with extra fields must succeed");
        assert_eq!(migrated.value["schema_version"], json!(3));
        assert_eq!(migrated.value["overlays"]["blur_radius"], json!(30.0));
        assert_eq!(migrated.value["intents"]["tint_preset"], json!("obsidian"));
        assert_eq!(
            migrated.value["meta"]["x_meta_tags"],
            json!(["alpha", "beta"])
        );
        assert_eq!(migrated.value["meta"]["x_meta_rev"], json!(7));
        assert_eq!(
            migrated.value["intents"]["x_intent_payload"],
            json!({ "enabled": true, "ratio": 0.5 })
        );
        assert_eq!(
            migrated.value["overlays"]["x_overlay_shader"],
            json!("frosted-v9")
        );
        assert_eq!(
            migrated.value["metrics"]["x_metrics_hint"],
            json!([1, 2, 3])
        );
        assert_eq!(
            migrated.value["future_plugin"],
            json!({ "nested": [1, "two", { "three": true, "four": null }] })
        );
        assert_eq!(
            migrated.value["agent_signature"],
            json!("sha256:0123456789abcdef")
        );

        let expected_value = migrated.value.clone();
        let (theme_file, _) = migrated
            .into_theme_file()
            .expect("migrated value must deserialize into ThemeFile");
        assert_eq!(theme_file.schema_version, 3);
        assert_eq!(theme_file.overlays.blur_radius, Some(30.0));
        assert_eq!(
            theme_file.extra.get("agent_signature"),
            Some(&json!("sha256:0123456789abcdef"))
        );

        let roundtrip_json = to_json_string_pretty(&theme_file).expect("serialize ThemeFile");
        let reparsed = from_json_str(&roundtrip_json).expect("reparse ThemeFile");
        assert_eq!(reparsed, theme_file);

        let roundtrip_value: serde_json::Value =
            serde_json::from_str(&roundtrip_json).expect("parse roundtrip Value");
        assert_eq!(roundtrip_value, expected_value);
    }

    #[test]
    fn missing_step_and_invalid_chain_configuration_fail_explicitly() {
        let gapped = ThemeMigrator::new(3, vec![MigrationStep::new(2, 3, synthetic_step_v2_to_v3)])
            .expect("migrator with partial chain can still be constructed");
        let v1_doc = json!({ "schema_version": 1 });
        assert_eq!(
            gapped.migrate_value(v1_doc),
            Err(ThemeMigrationError::MissingMigrationStep { from: 1, to: 2 })
        );

        assert!(matches!(
            ThemeMigrator::new(0, vec![]),
            Err(ThemeMigrationError::InvalidMigrationChain { .. })
        ));
        assert!(matches!(
            ThemeMigrator::new(3, vec![MigrationStep::new(1, 3, synthetic_step_v1_to_v2)]),
            Err(ThemeMigrationError::InvalidMigrationChain { .. })
        ));
        assert!(matches!(
            ThemeMigrator::new(2, vec![MigrationStep::new(2, 3, synthetic_step_v2_to_v3)]),
            Err(ThemeMigrationError::InvalidMigrationChain { .. })
        ));
        assert!(matches!(
            ThemeMigrator::new(
                2,
                vec![
                    MigrationStep::new(1, 2, synthetic_step_v1_to_v2),
                    MigrationStep::new(1, 2, synthetic_step_v1_to_v2),
                ]
            ),
            Err(ThemeMigrationError::InvalidMigrationChain { .. })
        ));

        fn failing_step(
            _value: &mut serde_json::Value,
        ) -> Result<Vec<ThemeDiagnostic>, ThemeMigrationError> {
            Err(ThemeMigrationError::StepFailed {
                from: 1,
                to: 2,
                detail: "synthetic step failure".to_owned(),
            })
        }

        let failing_migrator = ThemeMigrator::new(2, vec![MigrationStep::new(1, 2, failing_step)])
            .expect("valid chain");
        assert_eq!(
            failing_migrator.migrate_value(json!({ "schema_version": 1 })),
            Err(ThemeMigrationError::StepFailed {
                from: 1,
                to: 2,
                detail: "synthetic step failure".to_owned(),
            })
        );
    }
}
