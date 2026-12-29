use std::fmt;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

use crate::corner::CornerContext;
use crate::dirty_flags::{ThemeDirtyFlags, diff_resolved_theme};
use crate::migration::{ThemeMigrationError, ThemeMigrator};
use crate::theme_file::{
    ResolvedTheme, ThemeFile, ThemeFileError, ThemeMeta, ThemeResolveContext, resolve_theme_file,
    to_json_string_pretty, validate_theme_file,
};
use crate::validation::{
    AccessibilityContext, DiagnosticSeverity, ThemeDiagnostic, ThemeDiagnostics,
};
use crate::{ThemeKind, ThemeLut, ThemeSet};

pub const DIAG_THEME_HYDRATE_FALLBACK_INVALID_JSON: &str = "THEME_HYDRATE_FALLBACK_INVALID_JSON";
pub const DIAG_THEME_HYDRATE_FALLBACK_FUTURE_VERSION: &str =
    "THEME_HYDRATE_FALLBACK_FUTURE_VERSION";
pub const DIAG_THEME_HYDRATE_FALLBACK_MIGRATION_ERROR: &str =
    "THEME_HYDRATE_FALLBACK_MIGRATION_ERROR";

#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[repr(transparent)]
pub struct ThemeRevision(u64);

impl ThemeRevision {
    pub const INITIAL: Self = Self(0);

    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

impl fmt::Display for ThemeRevision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeStoreError {
    LockPoisoned,
    RevisionConflict {
        expected: ThemeRevision,
        current: ThemeRevision,
    },
    File(ThemeFileError),
    Migration(ThemeMigrationError),
}

impl fmt::Display for ThemeStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LockPoisoned => write!(f, "theme store lock poisoned"),
            Self::RevisionConflict { expected, current } => write!(
                f,
                "theme revision conflict: expected {expected}, current {current}"
            ),
            Self::File(err) => write!(f, "{err}"),
            Self::Migration(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for ThemeStoreError {}

impl From<ThemeFileError> for ThemeStoreError {
    fn from(value: ThemeFileError) -> Self {
        Self::File(value)
    }
}

impl From<ThemeMigrationError> for ThemeStoreError {
    fn from(value: ThemeMigrationError) -> Self {
        Self::Migration(value)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeStoreSnapshot {
    pub revision: ThemeRevision,
    pub file: ThemeFile,
    pub resolved: ResolvedTheme,
    pub lut: ThemeLut,
    pub diagnostics: ThemeDiagnostics,
    pub resolve_context: ThemeResolveContext,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeUpdateOutcome {
    pub revision: ThemeRevision,
    pub previous_revision: ThemeRevision,
    pub changed: bool,
    pub dirty_flags: ThemeDirtyFlags,
    pub diagnostics: ThemeDiagnostics,
    pub resolved: ResolvedTheme,
    pub fallback_applied: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeDryRunOutcome {
    pub revision: ThemeRevision,
    pub dirty_flags: ThemeDirtyFlags,
    pub diagnostics: ThemeDiagnostics,
    pub resolved: ResolvedTheme,
    pub preview_file: ThemeFile,
}

#[must_use]
pub fn safe_theme_file(theme_kind: ThemeKind) -> ThemeFile {
    let mut meta = ThemeMeta::new("safe-default", "Safe Default");
    meta.base_theme = Some(theme_kind);
    let mut file = ThemeFile::new(meta);
    file.intents.theme_kind = Some(theme_kind);
    file
}

#[derive(Debug)]
struct ThemeStoreInner {
    revision: ThemeRevision,
    base_theme_set: ThemeSet,
    resolve_context: ThemeResolveContext,
    migrator: ThemeMigrator,
    file: ThemeFile,
    resolved: ResolvedTheme,
    lut: ThemeLut,
    diagnostics: ThemeDiagnostics,
}

impl ThemeStoreInner {
    fn new(
        base_theme_set: ThemeSet,
        file: ThemeFile,
        resolve_context: ThemeResolveContext,
        migrator: ThemeMigrator,
    ) -> Self {
        let (resolved, diagnostics) = resolve_theme_file(&file, &base_theme_set, resolve_context);
        let lut = resolved.to_lut();
        Self {
            revision: ThemeRevision::INITIAL,
            base_theme_set,
            resolve_context,
            migrator,
            file,
            resolved,
            lut,
            diagnostics,
        }
    }

    fn check_expected_revision(
        &self,
        expected: Option<ThemeRevision>,
    ) -> Result<(), ThemeStoreError> {
        if let Some(expected_rev) = expected
            && expected_rev != self.revision
        {
            return Err(ThemeStoreError::RevisionConflict {
                expected: expected_rev,
                current: self.revision,
            });
        }
        Ok(())
    }

    fn commit(
        &mut self,
        next_file: ThemeFile,
        next_context: ThemeResolveContext,
        prefix_diagnostics: ThemeDiagnostics,
        force_increment: bool,
        fallback_applied: bool,
    ) -> ThemeUpdateOutcome {
        let previous_revision = self.revision;
        let old_snapshot = self.resolved.snapshot();
        let (next_resolved, resolve_diagnostics) =
            resolve_theme_file(&next_file, &self.base_theme_set, next_context);

        let mut combined_diagnostics = prefix_diagnostics;
        combined_diagnostics.extend(resolve_diagnostics);

        let new_snapshot = next_resolved.snapshot();
        let dirty_flags = diff_resolved_theme(&old_snapshot, &new_snapshot);
        let file_changed = self.file != next_file;
        let context_changed = self.resolve_context != next_context;
        let changed = file_changed || context_changed || !dirty_flags.is_empty();

        if changed || force_increment {
            self.revision = self.revision.next();
        }
        if dirty_flags.needs_visual_uniform() || self.resolved.palette != next_resolved.palette {
            self.lut = next_resolved.to_lut();
        }
        self.file = next_file;
        self.resolve_context = next_context;
        self.resolved = next_resolved.clone();
        self.diagnostics = combined_diagnostics.clone();

        ThemeUpdateOutcome {
            revision: self.revision,
            previous_revision,
            changed,
            dirty_flags,
            diagnostics: combined_diagnostics,
            resolved: next_resolved,
            fallback_applied,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThemeStore {
    inner: Arc<RwLock<ThemeStoreInner>>,
}

impl Default for ThemeStore {
    fn default() -> Self {
        Self::safe_default(ThemeKind::Dark)
    }
}

impl ThemeStore {
    #[must_use]
    pub fn new(
        base_theme_set: ThemeSet,
        file: ThemeFile,
        resolve_context: ThemeResolveContext,
    ) -> Self {
        Self::with_migrator(
            base_theme_set,
            file,
            resolve_context,
            ThemeMigrator::builtin(),
        )
    }

    #[must_use]
    pub fn with_migrator(
        base_theme_set: ThemeSet,
        file: ThemeFile,
        resolve_context: ThemeResolveContext,
        migrator: ThemeMigrator,
    ) -> Self {
        let inner = ThemeStoreInner::new(base_theme_set, file, resolve_context, migrator);
        Self {
            inner: Arc::new(RwLock::new(inner)),
        }
    }

    #[must_use]
    pub fn safe_default(theme_kind: ThemeKind) -> Self {
        let base_theme_set = ThemeSet::default_set();
        let file = safe_theme_file(theme_kind);
        let resolve_context = ThemeResolveContext::new(
            AccessibilityContext::new(theme_kind, true),
            CornerContext::default(),
            1.0,
        );
        Self::new(base_theme_set, file, resolve_context)
    }

    pub fn revision(&self) -> Result<ThemeRevision, ThemeStoreError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        Ok(guard.revision)
    }

    pub fn snapshot(&self) -> Result<ThemeStoreSnapshot, ThemeStoreError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        Ok(ThemeStoreSnapshot {
            revision: guard.revision,
            file: guard.file.clone(),
            resolved: guard.resolved.clone(),
            lut: guard.lut.clone(),
            diagnostics: guard.diagnostics.clone(),
            resolve_context: guard.resolve_context,
        })
    }

    pub fn current_file(&self) -> Result<ThemeFile, ThemeStoreError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        Ok(guard.file.clone())
    }

    pub fn resolved(&self) -> Result<ResolvedTheme, ThemeStoreError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        Ok(guard.resolved.clone())
    }

    pub fn diagnostics(&self) -> Result<ThemeDiagnostics, ThemeStoreError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        Ok(guard.diagnostics.clone())
    }

    pub fn resolve_context(&self) -> Result<ThemeResolveContext, ThemeStoreError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        Ok(guard.resolve_context)
    }

    pub fn validate_current(&self) -> Result<ThemeDiagnostics, ThemeStoreError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        Ok(validate_theme_file(
            &guard.file,
            &guard.base_theme_set,
            guard.resolve_context,
        ))
    }

    pub fn export_theme_json(&self) -> Result<String, ThemeStoreError> {
        let guard = self
            .inner
            .read()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        to_json_string_pretty(&guard.file).map_err(ThemeStoreError::from)
    }

    pub fn hydrate_theme_json(
        &self,
        raw_json: &str,
    ) -> Result<ThemeUpdateOutcome, ThemeStoreError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        let (file, migration_diagnostics) = guard.migrator.migrate_to_theme_file(raw_json)?;
        let ctx = guard.resolve_context;
        Ok(guard.commit(file, ctx, migration_diagnostics, false, false))
    }

    pub fn hydrate_theme_json_or_safe_fallback(
        &self,
        raw_json: &str,
    ) -> Result<ThemeUpdateOutcome, ThemeStoreError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        let ctx = guard.resolve_context;
        match guard.migrator.migrate_to_theme_file(raw_json) {
            Ok((file, migration_diagnostics)) => {
                Ok(guard.commit(file, ctx, migration_diagnostics, false, false))
            }
            Err(err) => {
                let mut prefix = ThemeDiagnostics::new();
                prefix.push(diagnostic_for_migration_fallback(&err));
                let fallback_file = safe_theme_file(ctx.a11y.theme_kind);
                Ok(guard.commit(fallback_file, ctx, prefix, true, true))
            }
        }
    }

    pub fn replace_file(
        &self,
        file: ThemeFile,
        expected_revision: Option<ThemeRevision>,
    ) -> Result<ThemeUpdateOutcome, ThemeStoreError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        guard.check_expected_revision(expected_revision)?;
        let ctx = guard.resolve_context;
        Ok(guard.commit(file, ctx, ThemeDiagnostics::new(), false, false))
    }

    pub fn update_file<F>(
        &self,
        expected_revision: Option<ThemeRevision>,
        mutator: F,
    ) -> Result<ThemeUpdateOutcome, ThemeStoreError>
    where
        F: FnOnce(&mut ThemeFile),
    {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        guard.check_expected_revision(expected_revision)?;
        let mut next_file = guard.file.clone();
        mutator(&mut next_file);
        let ctx = guard.resolve_context;
        Ok(guard.commit(next_file, ctx, ThemeDiagnostics::new(), false, false))
    }

    pub fn preview_update<F>(
        &self,
        expected_revision: Option<ThemeRevision>,
        mutator: F,
    ) -> Result<ThemeDryRunOutcome, ThemeStoreError>
    where
        F: FnOnce(&mut ThemeFile),
    {
        let guard = self
            .inner
            .read()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        guard.check_expected_revision(expected_revision)?;
        let mut preview_file = guard.file.clone();
        mutator(&mut preview_file);
        let (resolved, diagnostics) =
            resolve_theme_file(&preview_file, &guard.base_theme_set, guard.resolve_context);
        let dirty_flags = diff_resolved_theme(&guard.resolved.snapshot(), &resolved.snapshot());
        Ok(ThemeDryRunOutcome {
            revision: guard.revision,
            dirty_flags,
            diagnostics,
            resolved,
            preview_file,
        })
    }

    pub fn set_resolve_context(
        &self,
        resolve_context: ThemeResolveContext,
    ) -> Result<ThemeUpdateOutcome, ThemeStoreError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        let file = guard.file.clone();
        Ok(guard.commit(file, resolve_context, ThemeDiagnostics::new(), false, false))
    }

    pub fn reset_to_safe_theme(
        &self,
        expected_revision: Option<ThemeRevision>,
    ) -> Result<ThemeUpdateOutcome, ThemeStoreError> {
        let mut guard = self
            .inner
            .write()
            .map_err(|_| ThemeStoreError::LockPoisoned)?;
        guard.check_expected_revision(expected_revision)?;
        let ctx = guard.resolve_context;
        let safe_file = safe_theme_file(ctx.a11y.theme_kind);
        Ok(guard.commit(safe_file, ctx, ThemeDiagnostics::new(), true, false))
    }
}

fn diagnostic_for_migration_fallback(err: &ThemeMigrationError) -> ThemeDiagnostic {
    match err {
        ThemeMigrationError::UnsupportedFutureVersion {
            found,
            max_supported,
        } => ThemeDiagnostic::new(
            DiagnosticSeverity::Error,
            DIAG_THEME_HYDRATE_FALLBACK_FUTURE_VERSION,
            "schema_version",
            format!(
                "theme schema_version {found} exceeds max supported version {max_supported}; fell back to built-in safe theme"
            ),
            Some(
                "upgrade the application or supply a theme file with a supported schema_version"
                    .to_owned(),
            ),
        ),
        ThemeMigrationError::InvalidJson(_) | ThemeMigrationError::InvalidRootType { .. } => {
            ThemeDiagnostic::new(
                DiagnosticSeverity::Error,
                DIAG_THEME_HYDRATE_FALLBACK_INVALID_JSON,
                "$",
                format!("{err}; fell back to built-in safe theme"),
                Some("repair or replace the malformed theme JSON file".to_owned()),
            )
        }
        _ => ThemeDiagnostic::new(
            DiagnosticSeverity::Error,
            DIAG_THEME_HYDRATE_FALLBACK_MIGRATION_ERROR,
            "schema_version",
            format!("{err}; fell back to built-in safe theme"),
            Some("verify schema_version and theme file structure".to_owned()),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use serde_json::json;

    use super::*;
    use crate::floating_metrics::FloatingSpacingPreset;
    use crate::floating_surface::{FloatingTintPreset, TabActiveStyle};
    use crate::migration::{DIAG_THEME_MIGRATION_STEP_APPLIED, MigrationStep};
    use crate::surface::SurfaceStyle;
    use crate::theme_file::CURRENT_THEME_SCHEMA_VERSION;
    use crate::validation::{DIAG_L0_CLAMPED, DIAG_L2_A11Y_DEGRADED};

    #[test]
    fn monotonic_revision_and_exact_dirty_flags_across_visual_geometry_pipeline_and_layout() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        assert_eq!(store.revision().expect("rev"), ThemeRevision::INITIAL);

        let r1 = store
            .update_file(Some(ThemeRevision::new(0)), |f| {
                f.overlays.blur_radius = Some(30.0);
                f.overlays.tab_active_style = Some(TabActiveStyle::SolidAccent);
            })
            .expect("visual update");
        assert!(r1.changed);
        assert_eq!(r1.previous_revision, ThemeRevision::new(0));
        assert_eq!(r1.revision, ThemeRevision::new(1));
        assert_eq!(r1.dirty_flags, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(!r1.dirty_flags.needs_layout_metrics());

        let r2 = store
            .update_file(Some(ThemeRevision::new(1)), |f| {
                f.overlays.border_width = Some(1.5);
            })
            .expect("geometry update");
        assert_eq!(r2.revision, ThemeRevision::new(2));
        assert_eq!(r2.dirty_flags, ThemeDirtyFlags::GEOMETRY_PAINT);
        assert!(!r2.dirty_flags.needs_layout_metrics());

        let r3 = store
            .update_file(Some(ThemeRevision::new(2)), |f| {
                f.overlays.surface_style = Some(SurfaceStyle::Solid);
            })
            .expect("pipeline update");
        assert_eq!(r3.revision, ThemeRevision::new(3));
        assert!(r3.dirty_flags.needs_pipeline_material());
        assert!(!r3.dirty_flags.needs_layout_metrics());

        let r4 = store
            .update_file(Some(ThemeRevision::new(3)), |f| {
                f.metrics.preset = Some(FloatingSpacingPreset::Airy);
            })
            .expect("layout update");
        assert_eq!(r4.revision, ThemeRevision::new(4));
        assert!(r4.dirty_flags.needs_layout_metrics());

        let noop = store
            .update_file(Some(ThemeRevision::new(4)), |_| {})
            .expect("noop update");
        assert!(!noop.changed);
        assert_eq!(noop.revision, ThemeRevision::new(4));
        assert_eq!(noop.dirty_flags, ThemeDirtyFlags::NONE);
    }

    #[test]
    fn optimistic_locking_rejects_stale_revision_and_dry_run_does_not_mutate_store() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let first = store
            .update_file(Some(ThemeRevision::new(0)), |f| {
                f.overlays.blur_radius = Some(28.0);
            })
            .expect("first update");
        assert_eq!(first.revision, ThemeRevision::new(1));

        let err = store
            .update_file(Some(ThemeRevision::new(0)), |f| {
                f.overlays.blur_radius = Some(18.0);
            })
            .expect_err("stale revision must fail");
        assert_eq!(
            err,
            ThemeStoreError::RevisionConflict {
                expected: ThemeRevision::new(0),
                current: ThemeRevision::new(1),
            }
        );

        let dry = store
            .preview_update(Some(ThemeRevision::new(1)), |f| {
                f.overlays.blur_radius = Some(120.0);
            })
            .expect("dry run succeeds");
        assert_eq!(dry.revision, ThemeRevision::new(1));
        assert!(dry.dirty_flags.needs_visual_uniform());
        assert!(
            dry.diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_L0_CLAMPED)
        );

        let after_dry = store.snapshot().expect("snapshot after dry run");
        assert_eq!(after_dry.revision, ThemeRevision::new(1));
        assert_eq!(after_dry.file.overlays.blur_radius, Some(28.0));
    }

    #[test]
    fn export_and_hydrate_theme_json_roundtrip_and_synthetic_migration() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        store
            .update_file(None, |f| {
                f.intents.tint_preset = Some(FloatingTintPreset::CoolSlate);
                f.overlays.blur_radius = Some(30.0);
                f.extra
                    .insert("custom_ext".to_owned(), json!({ "enabled": true }));
            })
            .expect("update before export");

        let exported = store.export_theme_json().expect("export json");

        let restored = ThemeStore::safe_default(ThemeKind::Dark);
        let outcome = restored
            .hydrate_theme_json(&exported)
            .expect("hydrate exported json");
        assert!(!outcome.fallback_applied);
        assert!(outcome.changed);
        assert_eq!(outcome.revision, ThemeRevision::new(1));
        assert!(outcome.dirty_flags.needs_visual_uniform());
        assert_eq!(
            restored
                .current_file()
                .expect("file")
                .extra
                .get("custom_ext"),
            Some(&json!({ "enabled": true }))
        );

        fn step_v1_to_v2(
            value: &mut serde_json::Value,
        ) -> Result<Vec<ThemeDiagnostic>, ThemeMigrationError> {
            if let Some(overlays) = value
                .as_object_mut()
                .and_then(|root| root.get_mut("overlays"))
                .and_then(serde_json::Value::as_object_mut)
                && let Some(old_blur) = overlays.remove("legacy_blur")
            {
                overlays.insert("blur_radius".to_owned(), old_blur);
            }
            Ok(Vec::new())
        }

        let migrator = ThemeMigrator::new(2, vec![MigrationStep::new(1, 2, step_v1_to_v2)])
            .expect("valid migrator");
        let migrating_store = ThemeStore::with_migrator(
            ThemeSet::default_set(),
            safe_theme_file(ThemeKind::Dark),
            ThemeResolveContext::new(
                AccessibilityContext::new(ThemeKind::Dark, true),
                CornerContext::default(),
                1.0,
            ),
            migrator,
        );
        let legacy_json = r#"{
            "schema_version": 1,
            "overlays": { "legacy_blur": 32.0 },
            "extra_payload": "kept"
        }"#;
        let migrated = migrating_store
            .hydrate_theme_json(legacy_json)
            .expect("migrated hydrate");
        assert_eq!(migrated.resolved.clamped_recipe.blur_radius, 32.0);
        assert!(
            migrated
                .diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_THEME_MIGRATION_STEP_APPLIED)
        );
        assert_eq!(
            migrating_store
                .current_file()
                .expect("migrated file")
                .extra
                .get("extra_payload"),
            Some(&json!("kept"))
        );
    }

    #[test]
    fn hydrate_fallback_recovers_safely_on_invalid_json_and_future_version() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        store
            .update_file(None, |f| {
                f.overlays.blur_radius = Some(36.0);
            })
            .expect("seed custom blur");

        let strict_err = store
            .hydrate_theme_json("{ broken json")
            .expect_err("strict hydrate rejects invalid json");
        assert!(matches!(
            strict_err,
            ThemeStoreError::Migration(ThemeMigrationError::InvalidJson(_))
        ));

        let fallback_bad = store
            .hydrate_theme_json_or_safe_fallback("{ broken json")
            .expect("fallback must not error");
        assert!(fallback_bad.fallback_applied);
        assert!(fallback_bad.diagnostics.has_errors());
        assert!(
            fallback_bad
                .diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_THEME_HYDRATE_FALLBACK_INVALID_JSON)
        );
        assert_eq!(
            store.current_file().expect("safe file"),
            safe_theme_file(ThemeKind::Dark)
        );

        let future_json = format!(
            r#"{{ "schema_version": {}, "overlays": {{ "blur_radius": 20.0 }} }}"#,
            CURRENT_THEME_SCHEMA_VERSION + 5
        );
        let fallback_future = store
            .hydrate_theme_json_or_safe_fallback(&future_json)
            .expect("future version fallback must not panic");
        assert!(fallback_future.fallback_applied);
        assert!(fallback_future.diagnostics.has_errors());
        assert!(
            fallback_future
                .diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_THEME_HYDRATE_FALLBACK_FUTURE_VERSION)
        );
    }

    #[test]
    fn reset_and_l2_accessibility_context_preserve_invariants_and_multithreaded_monotonicity() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        store
            .update_file(None, |f| {
                f.overlays.blur_radius = Some(30.0);
            })
            .expect("modify blur");

        let hc_ctx = ThemeResolveContext::new(
            AccessibilityContext::new(ThemeKind::HighContrast, true),
            CornerContext::default(),
            1.0,
        );
        let hc_outcome = store
            .set_resolve_context(hc_ctx)
            .expect("apply high contrast context");
        assert_eq!(
            hc_outcome.resolved.surface.effective_style,
            SurfaceStyle::Solid
        );
        assert_eq!(hc_outcome.resolved.surface.blur_radius, 0.0);
        assert!(
            hc_outcome
                .diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_L2_A11Y_DEGRADED)
        );
        assert_eq!(
            store
                .current_file()
                .expect("file untouched")
                .overlays
                .blur_radius,
            Some(30.0)
        );

        let reset = store
            .reset_to_safe_theme(Some(hc_outcome.revision))
            .expect("reset");
        assert_eq!(reset.revision, hc_outcome.revision.next());
        assert_eq!(reset.resolved.surface.effective_style, SurfaceStyle::Solid);

        let concurrent = ThemeStore::safe_default(ThemeKind::Dark);
        let mut handles = Vec::new();
        for worker in 0..4u32 {
            let cloned = concurrent.clone();
            handles.push(thread::spawn(move || {
                let mut last_rev = ThemeRevision::INITIAL;
                for step in 0..15u32 {
                    let blur = 8.0 + ((worker * 15 + step) % 30) as f32;
                    let out = cloned
                        .update_file(None, |f| {
                            f.overlays.blur_radius = Some(blur);
                            f.meta.name = format!("worker-{worker}-step-{step}");
                        })
                        .expect("concurrent update");
                    assert!(out.revision > last_rev);
                    last_rev = out.revision;
                }
            }));
        }
        for handle in handles {
            handle.join().expect("worker thread join");
        }
        assert_eq!(
            concurrent.revision().expect("final rev"),
            ThemeRevision::new(60)
        );
    }

    #[test]
    fn store_emits_precise_dirty_flags_and_generalized_diagnostics_for_widgets_surfaces_and_density()
     {
        let store = ThemeStore::safe_default(ThemeKind::Dark);

        let visual = store
            .update_file(Some(ThemeRevision::new(0)), |f| {
                f.widgets.insert(
                    "button".to_owned(),
                    crate::ThemeWidgetStylePatch {
                        bg: Some("PRIMARY".to_owned()),
                        fg: Some("ON_PRIMARY".to_owned()),
                        ..Default::default()
                    },
                );
            })
            .expect("widget color update");
        assert_eq!(visual.dirty_flags, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(visual.diagnostics.passed());

        let geometry = store
            .update_file(Some(visual.revision), |f| {
                f.widgets.get_mut("button").expect("button patch").radius = Some(8.0);
            })
            .expect("widget radius update");
        assert_eq!(geometry.dirty_flags, ThemeDirtyFlags::GEOMETRY_PAINT);
        assert!(!geometry.dirty_flags.needs_layout_metrics());

        let pipeline = store
            .update_file(Some(geometry.revision), |f| {
                f.surfaces.dialog = Some(crate::ThemeSurfacePatch {
                    surface_style: Some(SurfaceStyle::Flat),
                    ..Default::default()
                });
            })
            .expect("dialog surface style switch");
        assert!(pipeline.dirty_flags.needs_pipeline_material());
        assert!(!pipeline.dirty_flags.needs_layout_metrics());

        let layout = store
            .update_file(Some(pipeline.revision), |f| {
                f.density.control_height = Some(36.0);
            })
            .expect("density height update");
        assert_eq!(layout.dirty_flags, ThemeDirtyFlags::LAYOUT_METRICS);

        let bad_widget = store
            .update_file(Some(layout.revision), |f| {
                f.widgets.insert(
                    "dropdown".to_owned(),
                    crate::ThemeWidgetStylePatch {
                        bg: Some("SURFACE".to_owned()),
                        fg: Some("SURFACE_RAISED".to_owned()),
                        height: Some(14.0),
                        ..Default::default()
                    },
                );
            })
            .expect("bad widget update");
        assert!(bad_widget.diagnostics.has_errors());
        assert!(bad_widget.diagnostics.items.iter().any(|d| {
            d.code == crate::DIAG_L1_WIDGET_CONTRAST && d.path == "widgets.dropdown.fg"
        }));
        assert!(bad_widget.diagnostics.items.iter().any(|d| {
            d.code == crate::DIAG_L1_WIDGET_HIT_TARGET && d.path == "widgets.dropdown.height"
        }));
    }
}
