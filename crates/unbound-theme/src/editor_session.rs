use std::fmt;

use crate::ThemeSet;
use crate::dirty_flags::{ThemeDirtyFlags, diff_resolved_theme};
use crate::floating_metrics::{
    FLOATING_MAX_CTRL_HEIGHT, FLOATING_MAX_DOCK_WIDTH, FLOATING_MAX_PANEL_WIDTH,
    FLOATING_MAX_SEG_HEIGHT, FLOATING_MAX_SPACING, FLOATING_MIN_CTRL_HEIGHT,
    FLOATING_MIN_DOCK_WIDTH, FLOATING_MIN_PANEL_WIDTH, FLOATING_MIN_SEG_HEIGHT,
};
use crate::floating_surface::{
    FLOATING_BLUR_MAX, FLOATING_BLUR_MIN, FLOATING_BORDER_OPACITY_MAX, FLOATING_BORDER_OPACITY_MIN,
    FLOATING_BORDER_WIDTH_MAX, FLOATING_BORDER_WIDTH_MIN, FLOATING_LUMINOSITY_OPACITY_MAX,
    FLOATING_LUMINOSITY_OPACITY_MIN, FLOATING_NOISE_OPACITY_MAX, FLOATING_NOISE_OPACITY_MIN,
    FLOATING_PANEL_ALPHA_MAX, FLOATING_SATURATION_MAX, FLOATING_SATURATION_MIN,
    FLOATING_SURFACE_OPACITY_MAX, FLOATING_SURFACE_OPACITY_MIN, FloatingTintPreset, TabActiveStyle,
};
use crate::theme_file::{
    CURRENT_THEME_SCHEMA_VERSION, ResolvedTheme, ThemeFile, ThemeFileError, ThemeResolveContext,
    resolve_theme_file,
};
use crate::validation::{
    ADR_0127_DARK_MIN_TRANSLUCENT_ALPHA, ADR_0127_LIGHT_MIN_TRANSLUCENT_ALPHA, DIAG_L0_CLAMPED,
    DIAG_L1_DARK_HIGH_SAT_MUDDY, DIAG_L1_LOW_OPACITY_LOW_BLUR, DIAG_L1_METRICS_WRAP_OVERFLOW,
    DIAG_L1_TAB_ACTIVE_CONTRAST, DIAG_L1_TEXT_CONTRAST, DIAG_L1_TRANSLUCENT_VISIBILITY,
    DIAG_L1_UI_CONTRAST, DiagnosticSeverity, L1_LOW_BLUR_THRESHOLD, L1_MIN_DOCK_INNER_WIDTH,
    L1_MIN_PANEL_INNER_WIDTH, ThemeDiagnostic, ThemeDiagnostics,
};

pub const DEFAULT_SLIDER_COALESCE_WINDOW_MS: u64 = 300;
pub const DEFAULT_EDITOR_HISTORY_LIMIT: usize = 64;

const FLOAT_EPSILON: f32 = 1e-5;
const SAFE_DARK_SATURATION_FALLBACK: f32 = 1.15;
const SAFE_DARK_OPACITY_FALLBACK: f32 = 0.62;
const SAFE_DARK_LUMINOSITY_FALLBACK: f32 = 0.16;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ThemeEditOutcome {
    pub changed: bool,
    pub draft_rev: u64,
    pub dirty_flags: ThemeDirtyFlags,
    pub coalesced: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeCommitSnapshot {
    pub committed_rev: u64,
    pub committed: ThemeFile,
    pub resolved: ResolvedTheme,
    pub diagnostics: ThemeDiagnostics,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeImportError {
    InvalidJson(String),
    UnsupportedSchemaVersion { found: u32, max_supported: u32 },
}

impl fmt::Display for ThemeImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(msg) => write!(f, "invalid theme JSON: {msg}"),
            Self::UnsupportedSchemaVersion {
                found,
                max_supported,
            } => write!(
                f,
                "unsupported theme schema_version {found} (supported 1..={max_supported})"
            ),
        }
    }
}

impl std::error::Error for ThemeImportError {}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeImportOutcome {
    pub edit: ThemeEditOutcome,
    pub diagnostics: ThemeDiagnostics,
    pub was_clamped: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ThemeSafeFixAction {
    ClampL0OverlayValues,
    SetSurfaceOpacity {
        value: f32,
    },
    SetBlurRadius {
        value: f32,
    },
    SetDarkAntiMuddy {
        saturation: f32,
        surface_opacity: f32,
        luminosity_opacity: f32,
    },
    RestoreTextPrimaryContrast {
        surface_opacity: f32,
        clear_overrides: bool,
    },
    RestoreTextSecondaryContrast {
        surface_opacity: f32,
        clear_override: bool,
    },
    ResetTabActiveStyleSafe,
    RepairPanelInnerWidth {
        panel_w: f32,
        clear_padding_overrides: bool,
    },
    RepairDockInnerWidth {
        dock_w: f32,
        clear_padding_overrides: bool,
    },
    ClearLayoutHeightOverrides,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeSafeFix {
    pub diagnostic_code: String,
    pub path: String,
    pub summary: String,
    pub action: ThemeSafeFixAction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingCoalesce {
    key: String,
    last_update_ms: u64,
}

#[derive(Clone, Debug)]
pub struct ThemeEditorSession {
    committed: ThemeFile,
    draft: ThemeFile,
    committed_rev: u64,
    draft_rev: u64,
    undo_stack: Vec<ThemeFile>,
    redo_stack: Vec<ThemeFile>,
    max_history: usize,
    coalesce_window_ms: u64,
    active_coalesce: Option<PendingCoalesce>,
    pending_dirty: ThemeDirtyFlags,
    base_theme_set: ThemeSet,
    resolve_ctx: ThemeResolveContext,
    resolved_draft: ResolvedTheme,
    diagnostics: ThemeDiagnostics,
}

impl ThemeEditorSession {
    #[must_use]
    pub fn new(
        initial: ThemeFile,
        base_theme_set: ThemeSet,
        resolve_ctx: ThemeResolveContext,
    ) -> Self {
        let (resolved_draft, diagnostics) =
            resolve_theme_file(&initial, &base_theme_set, resolve_ctx);
        Self {
            committed: initial.clone(),
            draft: initial,
            committed_rev: 0,
            draft_rev: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_history: DEFAULT_EDITOR_HISTORY_LIMIT,
            coalesce_window_ms: DEFAULT_SLIDER_COALESCE_WINDOW_MS,
            active_coalesce: None,
            pending_dirty: ThemeDirtyFlags::NONE,
            base_theme_set,
            resolve_ctx,
            resolved_draft,
            diagnostics,
        }
    }

    #[must_use]
    pub const fn with_history_limit(mut self, max_history: usize) -> Self {
        self.max_history = if max_history == 0 { 1 } else { max_history };
        self
    }

    #[must_use]
    pub const fn with_coalesce_window_ms(mut self, window_ms: u64) -> Self {
        self.coalesce_window_ms = window_ms;
        self
    }

    #[must_use]
    pub const fn committed(&self) -> &ThemeFile {
        &self.committed
    }

    #[must_use]
    pub const fn draft(&self) -> &ThemeFile {
        &self.draft
    }

    #[must_use]
    pub const fn committed_rev(&self) -> u64 {
        self.committed_rev
    }

    #[must_use]
    pub const fn draft_rev(&self) -> u64 {
        self.draft_rev
    }

    #[must_use]
    pub const fn resolved_draft(&self) -> &ResolvedTheme {
        &self.resolved_draft
    }

    #[must_use]
    pub const fn diagnostics(&self) -> &ThemeDiagnostics {
        &self.diagnostics
    }

    #[must_use]
    pub const fn resolve_ctx(&self) -> ThemeResolveContext {
        self.resolve_ctx
    }

    #[must_use]
    pub const fn pending_dirty_flags(&self) -> ThemeDirtyFlags {
        self.pending_dirty
    }

    pub fn take_dirty_flags(&mut self) -> ThemeDirtyFlags {
        let flags = self.pending_dirty;
        self.pending_dirty = ThemeDirtyFlags::NONE;
        flags
    }

    #[must_use]
    pub fn diff_from_committed(&self) -> ThemeDirtyFlags {
        let (resolved_committed, _) =
            resolve_theme_file(&self.committed, &self.base_theme_set, self.resolve_ctx);
        diff_resolved_theme(
            &resolved_committed.snapshot(),
            &self.resolved_draft.snapshot(),
        )
    }

    #[must_use]
    pub fn has_uncommitted_changes(&self) -> bool {
        self.draft != self.committed
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    #[must_use]
    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    #[must_use]
    pub fn undo_stack(&self) -> &[ThemeFile] {
        &self.undo_stack
    }

    #[must_use]
    pub fn redo_stack(&self) -> &[ThemeFile] {
        &self.redo_stack
    }

    #[must_use]
    pub const fn has_active_continuous_edit(&self) -> bool {
        self.active_coalesce.is_some()
    }

    pub fn update_resolve_context(&mut self, resolve_ctx: ThemeResolveContext) -> ThemeDirtyFlags {
        self.resolve_ctx = resolve_ctx;
        self.recompute_resolved_draft()
    }

    pub fn update_base_theme_set(&mut self, base_theme_set: ThemeSet) -> ThemeDirtyFlags {
        self.base_theme_set = base_theme_set;
        self.recompute_resolved_draft()
    }

    pub fn edit_draft(&mut self, edit: impl FnOnce(&mut ThemeFile)) -> ThemeEditOutcome {
        self.commit_continuous_edit();
        let before = self.draft.clone();
        edit(&mut self.draft);
        if self.draft == before {
            return self.no_op_outcome();
        }
        self.push_undo_snapshot(before);
        self.redo_stack.clear();
        self.finish_draft_mutation(false)
    }

    pub fn edit_draft_coalesced(
        &mut self,
        coalesce_key: impl Into<String>,
        now_ms: u64,
        edit: impl FnOnce(&mut ThemeFile),
    ) -> ThemeEditOutcome {
        let key = coalesce_key.into();
        let can_coalesce = self.active_coalesce.as_ref().is_some_and(|pending| {
            pending.key == key
                && now_ms.saturating_sub(pending.last_update_ms) < self.coalesce_window_ms
        });
        if !can_coalesce {
            self.commit_continuous_edit();
        }

        let before = self.draft.clone();
        edit(&mut self.draft);
        if self.draft == before {
            return self.no_op_outcome();
        }

        if can_coalesce {
            if let Some(pending) = &mut self.active_coalesce {
                pending.last_update_ms = now_ms;
            }
        } else {
            self.push_undo_snapshot(before);
            self.redo_stack.clear();
            self.active_coalesce = Some(PendingCoalesce {
                key,
                last_update_ms: now_ms,
            });
        }

        self.finish_draft_mutation(can_coalesce)
    }

    pub fn commit_continuous_edit(&mut self) {
        if self.active_coalesce.take().is_some()
            && self.undo_stack.last().is_some_and(|top| *top == self.draft)
        {
            self.undo_stack.pop();
        }
    }

    pub fn apply(&mut self) -> ThemeCommitSnapshot {
        self.commit_continuous_edit();
        if self.committed != self.draft {
            self.committed = self.draft.clone();
            self.committed_rev = self.draft_rev;
        }
        ThemeCommitSnapshot {
            committed_rev: self.committed_rev,
            committed: self.committed.clone(),
            resolved: self.resolved_draft.clone(),
            diagnostics: self.diagnostics.clone(),
        }
    }

    pub fn discard(&mut self) -> ThemeEditOutcome {
        self.active_coalesce = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        if self.draft == self.committed {
            return self.no_op_outcome();
        }
        self.draft = self.committed.clone();
        self.finish_draft_mutation(false)
    }

    pub fn undo(&mut self) -> ThemeEditOutcome {
        self.commit_continuous_edit();
        let Some(prev) = self.undo_stack.pop() else {
            return self.no_op_outcome();
        };
        let current = std::mem::replace(&mut self.draft, prev);
        self.push_redo_snapshot(current);
        self.finish_draft_mutation(false)
    }

    pub fn redo(&mut self) -> ThemeEditOutcome {
        self.commit_continuous_edit();
        let Some(next) = self.redo_stack.pop() else {
            return self.no_op_outcome();
        };
        let current = std::mem::replace(&mut self.draft, next);
        self.push_undo_snapshot(current);
        self.finish_draft_mutation(false)
    }

    pub fn reset_to(&mut self, target: ThemeFile) -> ThemeEditOutcome {
        self.edit_draft(|draft| {
            *draft = target;
        })
    }

    pub fn reset_to_preset(&mut self, preset: FloatingTintPreset) -> ThemeEditOutcome {
        let mut target = ThemeFile::new(self.draft.meta.clone());
        target.intents.tint_preset = Some(preset);
        self.reset_to(target)
    }

    pub fn reset_to_safe_default(&mut self) -> ThemeEditOutcome {
        let target = ThemeFile::new(self.draft.meta.clone());
        self.reset_to(target)
    }

    pub fn export_draft_json(&self) -> Result<String, ThemeFileError> {
        self.draft.to_json_string_pretty()
    }

    pub fn export_committed_json(&self) -> Result<String, ThemeFileError> {
        self.committed.to_json_string_pretty()
    }

    pub fn import_json_str(&mut self, json: &str) -> Result<ThemeImportOutcome, ThemeImportError> {
        let parsed = ThemeFile::from_json_str(json)
            .map_err(|err| ThemeImportError::InvalidJson(err.to_string()))?;
        if parsed.schema_version == 0 || parsed.schema_version > CURRENT_THEME_SCHEMA_VERSION {
            return Err(ThemeImportError::UnsupportedSchemaVersion {
                found: parsed.schema_version,
                max_supported: CURRENT_THEME_SCHEMA_VERSION,
            });
        }

        let (sanitized, mut import_diags, was_clamped) =
            sanitize_theme_file_for_import(&parsed, &self.base_theme_set, self.resolve_ctx);
        let edit = self.reset_to(sanitized);

        for item in &self.diagnostics.items {
            if !import_diags.items.contains(item) {
                import_diags.push(item.clone());
            }
        }

        Ok(ThemeImportOutcome {
            edit,
            diagnostics: import_diags,
            was_clamped,
        })
    }

    #[must_use]
    pub fn available_safe_fixes(&self) -> Vec<ThemeSafeFix> {
        let mut fixes = Vec::new();
        let mut has_l0_fix = false;

        for diag in &self.diagnostics.items {
            if diag.code == DIAG_L0_CLAMPED {
                if !has_l0_fix {
                    has_l0_fix = true;
                    fixes.push(ThemeSafeFix {
                        diagnostic_code: diag.code.clone(),
                        path: diag.path.clone(),
                        summary: "clamp out-of-range values to safe L0 bounds".to_owned(),
                        action: ThemeSafeFixAction::ClampL0OverlayValues,
                    });
                }
                continue;
            }

            if let Some(fix) = self.compute_l1_safe_fix(diag)
                && !fixes.iter().any(|existing: &ThemeSafeFix| {
                    existing.diagnostic_code == fix.diagnostic_code && existing.path == fix.path
                })
            {
                fixes.push(fix);
            }
        }

        fixes
    }

    pub fn apply_safe_fix(&mut self, diagnostic_code: &str, path: &str) -> ThemeEditOutcome {
        let Some(fix) = self
            .available_safe_fixes()
            .into_iter()
            .find(|item| item.diagnostic_code == diagnostic_code && item.path == path)
        else {
            return self.no_op_outcome();
        };

        let clamped_recipe = self.resolved_draft.clamped_recipe;
        self.edit_draft(|draft| apply_safe_fix_action(draft, &fix.action, clamped_recipe))
    }

    pub fn apply_all_safe_fixes(&mut self) -> ThemeEditOutcome {
        let fixes = self.available_safe_fixes();
        if fixes.is_empty() {
            return self.no_op_outcome();
        }
        let clamped_recipe = self.resolved_draft.clamped_recipe;
        self.edit_draft(|draft| {
            for fix in &fixes {
                apply_safe_fix_action(draft, &fix.action, clamped_recipe);
            }
        })
    }

    fn compute_l1_safe_fix(&self, diag: &ThemeDiagnostic) -> Option<ThemeSafeFix> {
        let surface = self.resolved_draft.surface;
        let metrics = self.resolved_draft.metrics;
        let tint_luma = surface.tint_srgb[0] * 0.299
            + surface.tint_srgb[1] * 0.587
            + surface.tint_srgb[2] * 0.114;
        let is_light_tint = tint_luma > 0.5;
        let preset_baseline = self
            .resolved_draft
            .tint_preset
            .recipe(self.resolved_draft.theme_kind);

        match diag.code.as_str() {
            DIAG_L1_TRANSLUCENT_VISIBILITY => {
                let floor = if is_light_tint {
                    ADR_0127_LIGHT_MIN_TRANSLUCENT_ALPHA
                } else {
                    ADR_0127_DARK_MIN_TRANSLUCENT_ALPHA
                };
                let target = surface.tint_srgb[3].max(floor);
                Some(ThemeSafeFix {
                    diagnostic_code: diag.code.clone(),
                    path: diag.path.clone(),
                    summary: format!("raise surface_opacity to {target:.2}"),
                    action: ThemeSafeFixAction::SetSurfaceOpacity { value: target },
                })
            }
            DIAG_L1_LOW_OPACITY_LOW_BLUR => {
                let target = surface.blur_radius.max(L1_LOW_BLUR_THRESHOLD);
                Some(ThemeSafeFix {
                    diagnostic_code: diag.code.clone(),
                    path: diag.path.clone(),
                    summary: format!("raise blur_radius to {target:.1}px"),
                    action: ThemeSafeFixAction::SetBlurRadius { value: target },
                })
            }
            DIAG_L1_DARK_HIGH_SAT_MUDDY => {
                let target_sat = surface.saturation.min(SAFE_DARK_SATURATION_FALLBACK);
                let target_op = surface.tint_srgb[3].max(SAFE_DARK_OPACITY_FALLBACK);
                let target_lum = surface
                    .luminosity_opacity
                    .max(SAFE_DARK_LUMINOSITY_FALLBACK);
                Some(ThemeSafeFix {
                    diagnostic_code: diag.code.clone(),
                    path: diag.path.clone(),
                    summary: format!(
                        "set saturation={target_sat:.2}, surface_opacity={target_op:.2}, luminosity_opacity={target_lum:.2}"
                    ),
                    action: ThemeSafeFixAction::SetDarkAntiMuddy {
                        saturation: target_sat,
                        surface_opacity: target_op,
                        luminosity_opacity: target_lum,
                    },
                })
            }
            DIAG_L1_TEXT_CONTRAST => {
                let target_op = surface.tint_srgb[3]
                    .max(preset_baseline.surface_opacity)
                    .max(0.78);
                let has_text_override = self.draft.palette_overrides.contains_key("TEXT_PRIMARY")
                    || self.draft.palette_overrides.contains_key("CANVAS_BACKDROP")
                    || self
                        .draft
                        .palette_overrides
                        .contains_key("FLOATING_GLASS_TINT");
                Some(ThemeSafeFix {
                    diagnostic_code: diag.code.clone(),
                    path: diag.path.clone(),
                    summary: format!(
                        "restore primary text contrast with surface_opacity={target_op:.2}"
                    ),
                    action: ThemeSafeFixAction::RestoreTextPrimaryContrast {
                        surface_opacity: target_op,
                        clear_overrides: has_text_override,
                    },
                })
            }
            DIAG_L1_UI_CONTRAST if diag.path == "palette.text_secondary" => {
                let target_op = surface.tint_srgb[3]
                    .max(preset_baseline.surface_opacity)
                    .max(0.74);
                let has_override = self.draft.palette_overrides.contains_key("TEXT_SECONDARY");
                Some(ThemeSafeFix {
                    diagnostic_code: diag.code.clone(),
                    path: diag.path.clone(),
                    summary: format!(
                        "restore secondary text contrast with surface_opacity={target_op:.2}"
                    ),
                    action: ThemeSafeFixAction::RestoreTextSecondaryContrast {
                        surface_opacity: target_op,
                        clear_override: has_override,
                    },
                })
            }
            DIAG_L1_TAB_ACTIVE_CONTRAST | DIAG_L1_UI_CONTRAST
                if diag.path == "overlays.tab_active_style" =>
            {
                Some(ThemeSafeFix {
                    diagnostic_code: diag.code.clone(),
                    path: diag.path.clone(),
                    summary: "reset tab_active_style to AdaptiveMonochrome safe tokens".to_owned(),
                    action: ThemeSafeFixAction::ResetTabActiveStyleSafe,
                })
            }
            DIAG_L1_METRICS_WRAP_OVERFLOW if diag.path == "metrics.panel_w" => {
                let required =
                    2.0 * (metrics.panel_pad + metrics.section_pad) + L1_MIN_PANEL_INNER_WIDTH;
                let clear_padding_overrides = required > FLOATING_MAX_PANEL_WIDTH;
                let panel_w = if clear_padding_overrides {
                    FLOATING_MIN_PANEL_WIDTH.max(292.0)
                } else {
                    required.clamp(FLOATING_MIN_PANEL_WIDTH, FLOATING_MAX_PANEL_WIDTH)
                };
                Some(ThemeSafeFix {
                    diagnostic_code: diag.code.clone(),
                    path: diag.path.clone(),
                    summary: format!("expand panel_w to {panel_w:.0}px"),
                    action: ThemeSafeFixAction::RepairPanelInnerWidth {
                        panel_w,
                        clear_padding_overrides,
                    },
                })
            }
            DIAG_L1_METRICS_WRAP_OVERFLOW if diag.path == "metrics.dock_w" => {
                let required = 2.0 * metrics.dock_px + L1_MIN_DOCK_INNER_WIDTH;
                let clear_padding_overrides = required > FLOATING_MAX_DOCK_WIDTH;
                let dock_w = if clear_padding_overrides {
                    FLOATING_MIN_DOCK_WIDTH.max(284.0)
                } else {
                    required.clamp(FLOATING_MIN_DOCK_WIDTH, FLOATING_MAX_DOCK_WIDTH)
                };
                Some(ThemeSafeFix {
                    diagnostic_code: diag.code.clone(),
                    path: diag.path.clone(),
                    summary: format!("expand dock_w to {dock_w:.0}px"),
                    action: ThemeSafeFixAction::RepairDockInnerWidth {
                        dock_w,
                        clear_padding_overrides,
                    },
                })
            }
            DIAG_L1_METRICS_WRAP_OVERFLOW => Some(ThemeSafeFix {
                diagnostic_code: diag.code.clone(),
                path: diag.path.clone(),
                summary: "clear conflicting floating metrics height overrides".to_owned(),
                action: ThemeSafeFixAction::ClearLayoutHeightOverrides,
            }),
            _ => None,
        }
    }

    fn no_op_outcome(&self) -> ThemeEditOutcome {
        ThemeEditOutcome {
            changed: false,
            draft_rev: self.draft_rev,
            dirty_flags: ThemeDirtyFlags::NONE,
            coalesced: false,
        }
    }

    fn push_undo_snapshot(&mut self, snapshot: ThemeFile) {
        if self.undo_stack.len() >= self.max_history {
            let overflow = self.undo_stack.len() - self.max_history + 1;
            self.undo_stack.drain(0..overflow);
        }
        self.undo_stack.push(snapshot);
    }

    fn push_redo_snapshot(&mut self, snapshot: ThemeFile) {
        if self.redo_stack.len() >= self.max_history {
            let overflow = self.redo_stack.len() - self.max_history + 1;
            self.redo_stack.drain(0..overflow);
        }
        self.redo_stack.push(snapshot);
    }

    fn recompute_resolved_draft(&mut self) -> ThemeDirtyFlags {
        let old_snap = self.resolved_draft.snapshot();
        let (new_resolved, new_diags) =
            resolve_theme_file(&self.draft, &self.base_theme_set, self.resolve_ctx);
        let dirty = diff_resolved_theme(&old_snap, &new_resolved.snapshot());
        self.pending_dirty |= dirty;
        self.resolved_draft = new_resolved;
        self.diagnostics = new_diags;
        dirty
    }

    fn finish_draft_mutation(&mut self, coalesced: bool) -> ThemeEditOutcome {
        self.draft_rev = self.draft_rev.saturating_add(1);
        let dirty_flags = self.recompute_resolved_draft();
        ThemeEditOutcome {
            changed: true,
            draft_rev: self.draft_rev,
            dirty_flags,
            coalesced,
        }
    }
}

fn clamp_optional_f32(
    field: &mut Option<f32>,
    min: f32,
    max: f32,
    fallback: f32,
    path: &str,
    diagnostics: &mut ThemeDiagnostics,
    clamped_any: &mut bool,
) {
    let Some(value) = *field else {
        return;
    };
    if !value.is_finite() {
        *field = Some(fallback);
        *clamped_any = true;
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L0_CLAMPED,
            path,
            format!("non-finite value replaced with {fallback:.3} (allowed {min:.3}..={max:.3})"),
            Some(format!("use a finite value within {min:.3}..={max:.3}")),
        ));
        return;
    }
    let clamped = value.clamp(min, max);
    if (clamped - value).abs() > FLOAT_EPSILON {
        *field = Some(clamped);
        *clamped_any = true;
        diagnostics.push(ThemeDiagnostic::new(
            DiagnosticSeverity::Warning,
            DIAG_L0_CLAMPED,
            path,
            format!("value {value:.3} clamped to {clamped:.3} (allowed {min:.3}..={max:.3})"),
            Some(format!("keep {path} within {min:.3}..={max:.3}")),
        ));
    }
}

fn clamp_srgb_rgba_in_place(
    rgba: &mut [f32; 4],
    path: &str,
    diagnostics: &mut ThemeDiagnostics,
    clamped_any: &mut bool,
) {
    for (idx, ch) in rgba.iter_mut().enumerate() {
        if !ch.is_finite() {
            *ch = 0.0;
            *clamped_any = true;
            diagnostics.push(ThemeDiagnostic::new(
                DiagnosticSeverity::Warning,
                DIAG_L0_CLAMPED,
                format!("{path}[{idx}]"),
                "non-finite sRGB channel replaced with 0.000 (allowed 0.000..=1.000)",
                Some("use a finite channel value within 0.0..=1.0".to_owned()),
            ));
        } else {
            let clamped = ch.clamp(0.0, 1.0);
            if (clamped - *ch).abs() > FLOAT_EPSILON {
                let raw = *ch;
                *ch = clamped;
                *clamped_any = true;
                diagnostics.push(ThemeDiagnostic::new(
                    DiagnosticSeverity::Warning,
                    DIAG_L0_CLAMPED,
                    format!("{path}[{idx}]"),
                    format!(
                        "sRGB channel {raw:.3} clamped to {clamped:.3} (allowed 0.000..=1.000)"
                    ),
                    Some("keep sRGB color channels within 0.0..=1.0".to_owned()),
                ));
            }
        }
    }
}

#[must_use]
pub fn sanitize_theme_file_for_import(
    file: &ThemeFile,
    base_theme_set: &ThemeSet,
    ctx: ThemeResolveContext,
) -> (ThemeFile, ThemeDiagnostics, bool) {
    let mut sanitized = file.clone();
    let mut diagnostics = ThemeDiagnostics::new();
    let mut was_clamped = false;

    if let Some(accent) = &mut sanitized.intents.accent_srgb {
        clamp_srgb_rgba_in_place(
            accent,
            "intents.accent_srgb",
            &mut diagnostics,
            &mut was_clamped,
        );
    }

    for (token_name, rgba) in &mut sanitized.palette_overrides {
        let path = format!("palette_overrides.{token_name}");
        clamp_srgb_rgba_in_place(rgba, &path, &mut diagnostics, &mut was_clamped);
    }

    clamp_optional_f32(
        &mut sanitized.overlays.blur_radius,
        FLOATING_BLUR_MIN,
        FLOATING_BLUR_MAX,
        24.0,
        "overlays.blur_radius",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.overlays.surface_opacity,
        FLOATING_SURFACE_OPACITY_MIN,
        FLOATING_SURFACE_OPACITY_MAX,
        0.74,
        "overlays.surface_opacity",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.overlays.saturation,
        FLOATING_SATURATION_MIN,
        FLOATING_SATURATION_MAX,
        1.50,
        "overlays.saturation",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.overlays.luminosity_opacity,
        FLOATING_LUMINOSITY_OPACITY_MIN,
        FLOATING_LUMINOSITY_OPACITY_MAX,
        0.12,
        "overlays.luminosity_opacity",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.overlays.noise_opacity,
        FLOATING_NOISE_OPACITY_MIN,
        FLOATING_NOISE_OPACITY_MAX,
        0.008,
        "overlays.noise_opacity",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.overlays.border_opacity,
        FLOATING_BORDER_OPACITY_MIN,
        FLOATING_BORDER_OPACITY_MAX,
        0.10,
        "overlays.border_opacity",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.overlays.border_width,
        FLOATING_BORDER_WIDTH_MIN,
        FLOATING_BORDER_WIDTH_MAX,
        1.0,
        "overlays.border_width",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.overlays.shadow_scale,
        0.0,
        2.0,
        1.0,
        "overlays.shadow_scale",
        &mut diagnostics,
        &mut was_clamped,
    );

    if let Some(delta) = sanitized.overlays.panel_alpha_delta {
        let effective_op = sanitized.overlays.surface_opacity.unwrap_or_else(|| {
            let preset = sanitized
                .overlays
                .tint_preset
                .or(sanitized.intents.tint_preset)
                .unwrap_or_default();
            let kind = sanitized
                .intents
                .theme_kind
                .or(sanitized.meta.base_theme)
                .unwrap_or(ctx.a11y.theme_kind);
            preset.recipe(kind).surface_opacity
        });
        let max_delta = (FLOATING_PANEL_ALPHA_MAX - effective_op).max(0.0);
        if !delta.is_finite() || delta < 0.0 || delta > max_delta + FLOAT_EPSILON {
            let clamped = if delta.is_finite() {
                delta.clamp(0.0, max_delta)
            } else {
                0.0
            };
            sanitized.overlays.panel_alpha_delta = Some(clamped);
            was_clamped = true;
            diagnostics.push(ThemeDiagnostic::new(
                DiagnosticSeverity::Warning,
                DIAG_L0_CLAMPED,
                "overlays.panel_alpha_delta",
                format!(
                    "panel_alpha_delta {delta:.3} clamped to {clamped:.3} (max {max_delta:.3})"
                ),
                Some(format!(
                    "keep surface_opacity + panel_alpha_delta <= {FLOATING_PANEL_ALPHA_MAX:.2}"
                )),
            ));
        }
    }

    clamp_optional_f32(
        &mut sanitized.metrics.edge_inset,
        0.0,
        FLOATING_MAX_SPACING,
        24.0,
        "metrics.edge_inset",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.bar_pad,
        0.0,
        FLOATING_MAX_SPACING,
        5.0,
        "metrics.bar_pad",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.cluster_pad,
        0.0,
        FLOATING_MAX_SPACING,
        2.0,
        "metrics.cluster_pad",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.cluster_gap,
        0.0,
        FLOATING_MAX_SPACING,
        3.0,
        "metrics.cluster_gap",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.btn_gap,
        0.0,
        FLOATING_MAX_SPACING,
        3.0,
        "metrics.btn_gap",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.ctrl_h,
        FLOATING_MIN_CTRL_HEIGHT,
        FLOATING_MAX_CTRL_HEIGHT,
        32.0,
        "metrics.ctrl_h",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.btn_px,
        0.0,
        FLOATING_MAX_SPACING,
        10.0,
        "metrics.btn_px",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.panel_w,
        FLOATING_MIN_PANEL_WIDTH,
        FLOATING_MAX_PANEL_WIDTH,
        292.0,
        "metrics.panel_w",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.panel_pad,
        0.0,
        FLOATING_MAX_SPACING,
        12.0,
        "metrics.panel_pad",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.section_gap,
        0.0,
        FLOATING_MAX_SPACING,
        9.0,
        "metrics.section_gap",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.section_pad,
        0.0,
        FLOATING_MAX_SPACING,
        10.0,
        "metrics.section_pad",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.item_gap,
        0.0,
        FLOATING_MAX_SPACING,
        8.0,
        "metrics.item_gap",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.seg_h,
        FLOATING_MIN_SEG_HEIGHT,
        FLOATING_MAX_SEG_HEIGHT,
        26.0,
        "metrics.seg_h",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.seg_pad,
        0.0,
        FLOATING_MAX_SPACING,
        3.0,
        "metrics.seg_pad",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.seg_gap,
        0.0,
        FLOATING_MAX_SPACING,
        3.0,
        "metrics.seg_gap",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.dock_w,
        FLOATING_MIN_DOCK_WIDTH,
        FLOATING_MAX_DOCK_WIDTH,
        284.0,
        "metrics.dock_w",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.dock_py,
        0.0,
        FLOATING_MAX_SPACING,
        8.0,
        "metrics.dock_py",
        &mut diagnostics,
        &mut was_clamped,
    );
    clamp_optional_f32(
        &mut sanitized.metrics.dock_px,
        0.0,
        FLOATING_MAX_SPACING,
        12.0,
        "metrics.dock_px",
        &mut diagnostics,
        &mut was_clamped,
    );

    let (_, resolved_diags) = resolve_theme_file(&sanitized, base_theme_set, ctx);
    for item in resolved_diags.items {
        if !diagnostics.items.contains(&item) {
            diagnostics.push(item);
        }
    }

    (sanitized, diagnostics, was_clamped)
}

fn clamp_panel_alpha_delta_for_opacity(draft: &mut ThemeFile, opacity: f32) {
    if let Some(delta) = draft.overlays.panel_alpha_delta {
        let max_delta = (FLOATING_PANEL_ALPHA_MAX - opacity).max(0.0);
        if delta > max_delta {
            draft.overlays.panel_alpha_delta = Some(max_delta);
        }
    }
}

fn apply_safe_fix_action(
    draft: &mut ThemeFile,
    action: &ThemeSafeFixAction,
    clamped_recipe: crate::floating_surface::FloatingSurfaceRecipe,
) {
    match action {
        ThemeSafeFixAction::ClampL0OverlayValues => {
            if draft.overlays.blur_radius.is_some() {
                draft.overlays.blur_radius = Some(clamped_recipe.blur_radius);
            }
            if draft.overlays.saturation.is_some() {
                draft.overlays.saturation = Some(clamped_recipe.saturation);
            }
            if draft.overlays.surface_opacity.is_some() {
                draft.overlays.surface_opacity = Some(clamped_recipe.surface_opacity);
            }
            if draft.overlays.panel_alpha_delta.is_some() {
                draft.overlays.panel_alpha_delta = Some(clamped_recipe.panel_alpha_delta);
            }
            if draft.overlays.luminosity_opacity.is_some() {
                draft.overlays.luminosity_opacity = Some(clamped_recipe.luminosity_opacity);
            }
            if draft.overlays.noise_opacity.is_some() {
                draft.overlays.noise_opacity = Some(clamped_recipe.noise_opacity);
            }
            if draft.overlays.border_opacity.is_some() {
                draft.overlays.border_opacity = Some(clamped_recipe.border_opacity);
            }
            if draft.overlays.border_width.is_some() {
                draft.overlays.border_width = Some(clamped_recipe.border_width);
            }
            if draft.overlays.shadow_scale.is_some() {
                draft.overlays.shadow_scale = Some(clamped_recipe.shadow_scale);
            }
            if let Some(accent) = &mut draft.intents.accent_srgb {
                for ch in accent.iter_mut() {
                    *ch = if ch.is_finite() {
                        ch.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            for rgba in draft.palette_overrides.values_mut() {
                for ch in rgba.iter_mut() {
                    *ch = if ch.is_finite() {
                        ch.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
        }
        ThemeSafeFixAction::SetSurfaceOpacity { value } => {
            draft.overlays.surface_opacity = Some(*value);
            clamp_panel_alpha_delta_for_opacity(draft, *value);
        }
        ThemeSafeFixAction::SetBlurRadius { value } => {
            draft.overlays.blur_radius = Some(*value);
        }
        ThemeSafeFixAction::SetDarkAntiMuddy {
            saturation,
            surface_opacity,
            luminosity_opacity,
        } => {
            draft.overlays.saturation = Some(*saturation);
            draft.overlays.surface_opacity = Some(*surface_opacity);
            draft.overlays.luminosity_opacity = Some(*luminosity_opacity);
            clamp_panel_alpha_delta_for_opacity(draft, *surface_opacity);
        }
        ThemeSafeFixAction::RestoreTextPrimaryContrast {
            surface_opacity,
            clear_overrides,
        } => {
            draft.overlays.surface_opacity = Some(*surface_opacity);
            clamp_panel_alpha_delta_for_opacity(draft, *surface_opacity);
            if *clear_overrides {
                draft.palette_overrides.remove("TEXT_PRIMARY");
                draft.palette_overrides.remove("CANVAS_BACKDROP");
                draft.palette_overrides.remove("FLOATING_GLASS_TINT");
            }
        }
        ThemeSafeFixAction::RestoreTextSecondaryContrast {
            surface_opacity,
            clear_override,
        } => {
            draft.overlays.surface_opacity = Some(*surface_opacity);
            clamp_panel_alpha_delta_for_opacity(draft, *surface_opacity);
            if *clear_override {
                draft.palette_overrides.remove("TEXT_SECONDARY");
            }
        }
        ThemeSafeFixAction::ResetTabActiveStyleSafe => {
            draft.overlays.tab_active_style = Some(TabActiveStyle::AdaptiveMonochrome);
            draft.intents.tab_active_style = Some(TabActiveStyle::AdaptiveMonochrome);
            draft.palette_overrides.remove("TAB_ACTIVE_FILL_ADAPTIVE");
            draft.palette_overrides.remove("TAB_ACTIVE_TEXT_ADAPTIVE");
            draft
                .palette_overrides
                .remove("TAB_ACTIVE_FILL_ACCENT_SOFT");
            draft
                .palette_overrides
                .remove("TAB_ACTIVE_BORDER_ACCENT_SOFT");
        }
        ThemeSafeFixAction::RepairPanelInnerWidth {
            panel_w,
            clear_padding_overrides,
        } => {
            if *clear_padding_overrides {
                draft.metrics.panel_pad = None;
                draft.metrics.section_pad = None;
            }
            draft.metrics.panel_w = Some(*panel_w);
        }
        ThemeSafeFixAction::RepairDockInnerWidth {
            dock_w,
            clear_padding_overrides,
        } => {
            if *clear_padding_overrides {
                draft.metrics.dock_px = None;
            }
            draft.metrics.dock_w = Some(*dock_w);
        }
        ThemeSafeFixAction::ClearLayoutHeightOverrides => {
            draft.metrics.ctrl_h = None;
            draft.metrics.bar_pad = None;
            draft.metrics.cluster_pad = None;
            draft.metrics.seg_h = None;
            draft.metrics.seg_pad = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corner::CornerContext;
    use crate::floating_metrics::FloatingSpacingPreset;
    use crate::theme_file::ThemeMeta;
    use crate::validation::AccessibilityContext;
    use crate::{SurfaceStyle, ThemeKind};

    fn make_session(theme_kind: ThemeKind) -> ThemeEditorSession {
        let initial = ThemeFile::new(ThemeMeta::new("custom.glass", "Custom Glass"));
        let ctx = ThemeResolveContext::new(
            AccessibilityContext::new(theme_kind, true),
            CornerContext::default(),
            1.0,
        );
        ThemeEditorSession::new(initial, ThemeSet::default_set(), ctx)
    }

    #[test]
    fn undo_redo_tracks_revisions_and_exact_dirty_flags() {
        let mut session = make_session(ThemeKind::Dark);
        assert_eq!(session.draft_rev(), 0);
        assert_eq!(session.committed_rev(), 0);
        assert!(!session.has_uncommitted_changes());
        assert!(!session.can_undo());
        assert!(!session.can_redo());

        let blur_edit = session.edit_draft(|draft| {
            draft.overlays.blur_radius = Some(32.0);
        });
        assert!(blur_edit.changed);
        assert_eq!(blur_edit.draft_rev, 1);
        assert_eq!(blur_edit.dirty_flags, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(
            !blur_edit
                .dirty_flags
                .contains(ThemeDirtyFlags::LAYOUT_METRICS)
        );
        assert!(session.has_uncommitted_changes());
        assert_eq!(session.undo_len(), 1);
        assert_eq!(session.redo_len(), 0);

        let metrics_edit = session.edit_draft(|draft| {
            draft.metrics.preset = Some(FloatingSpacingPreset::Spacious);
        });
        assert!(metrics_edit.changed);
        assert_eq!(metrics_edit.draft_rev, 2);
        assert!(
            metrics_edit
                .dirty_flags
                .contains(ThemeDirtyFlags::LAYOUT_METRICS)
        );
        assert_eq!(session.undo_len(), 2);

        let undone = session.undo();
        assert!(undone.changed);
        assert_eq!(undone.draft_rev, 3);
        assert!(undone.dirty_flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));
        assert_eq!(session.draft().metrics.preset, None);
        assert_eq!(session.draft().overlays.blur_radius, Some(32.0));
        assert_eq!(session.undo_len(), 1);
        assert_eq!(session.redo_len(), 1);

        let redone = session.redo();
        assert!(redone.changed);
        assert_eq!(redone.draft_rev, 4);
        assert_eq!(
            session.draft().metrics.preset,
            Some(FloatingSpacingPreset::Spacious)
        );
        assert_eq!(session.undo_len(), 2);
        assert_eq!(session.redo_len(), 0);

        let _ = session.undo();
        let _ = session.edit_draft(|draft| {
            draft.overlays.border_width = Some(1.5);
        });
        assert!(!session.can_redo());
        assert_eq!(session.draft().overlays.border_width, Some(1.5));
    }

    #[test]
    fn apply_and_discard_rollback_behave_transactionally() {
        let mut session = make_session(ThemeKind::Dark);

        let _ = session.edit_draft(|draft| {
            draft.overlays.surface_opacity = Some(0.82);
        });
        assert!(session.has_uncommitted_changes());

        let committed = session.apply();
        assert_eq!(committed.committed_rev, session.draft_rev());
        assert_eq!(session.committed().overlays.surface_opacity, Some(0.82));
        assert!(!session.has_uncommitted_changes());

        let _ = session.edit_draft(|draft| {
            draft.overlays.surface_opacity = Some(0.55);
            draft.overlays.surface_style = Some(SurfaceStyle::Solid);
        });
        assert!(session.has_uncommitted_changes());
        assert_ne!(session.diff_from_committed(), ThemeDirtyFlags::NONE);

        let discarded = session.discard();
        assert!(discarded.changed);
        assert!(
            discarded
                .dirty_flags
                .contains(ThemeDirtyFlags::PIPELINE_MATERIAL)
        );
        assert!(
            discarded
                .dirty_flags
                .contains(ThemeDirtyFlags::VISUAL_UNIFORM)
        );
        assert!(!session.has_uncommitted_changes());
        assert_eq!(session.draft().overlays.surface_opacity, Some(0.82));
        assert_eq!(session.draft().overlays.surface_style, None);
        assert!(!session.can_undo());
        assert!(!session.can_redo());
    }

    #[test]
    fn reset_is_undoable() {
        let mut session = make_session(ThemeKind::Dark);
        let _ = session.edit_draft(|draft| {
            draft.overlays.blur_radius = Some(36.0);
            draft.overlays.border_opacity = Some(0.24);
        });

        let reset_out = session.reset_to_safe_default();
        assert!(reset_out.changed);
        assert_eq!(session.draft().overlays.blur_radius, None);
        assert_eq!(session.draft().overlays.border_opacity, None);
        assert!(session.can_undo());

        let undone = session.undo();
        assert!(undone.changed);
        assert_eq!(session.draft().overlays.blur_radius, Some(36.0));
        assert_eq!(session.draft().overlays.border_opacity, Some(0.24));

        let preset_reset = session.reset_to_preset(FloatingTintPreset::CoolSlate);
        assert!(preset_reset.changed);
        assert_eq!(
            session.draft().intents.tint_preset,
            Some(FloatingTintPreset::CoolSlate)
        );
        let _ = session.undo();
        assert_eq!(session.draft().intents.tint_preset, None);
        assert_eq!(session.draft().overlays.blur_radius, Some(36.0));
    }

    #[test]
    fn slider_coalescing_merges_within_300ms_and_splits_on_pointer_up_or_timeout() {
        let mut session = make_session(ThemeKind::Dark);

        let e1 = session.edit_draft_coalesced("overlays.blur_radius", 100, |draft| {
            draft.overlays.blur_radius = Some(26.0);
        });
        assert!(e1.changed);
        assert!(!e1.coalesced);
        assert_eq!(session.undo_len(), 1);

        let e2 = session.edit_draft_coalesced("overlays.blur_radius", 220, |draft| {
            draft.overlays.blur_radius = Some(30.0);
        });
        assert!(e2.changed);
        assert!(e2.coalesced);
        assert_eq!(session.undo_len(), 1);

        let e3 = session.edit_draft_coalesced("overlays.blur_radius", 390, |draft| {
            draft.overlays.blur_radius = Some(34.0);
        });
        assert!(e3.changed);
        assert!(e3.coalesced);
        assert_eq!(session.undo_len(), 1);

        let e4 = session.edit_draft_coalesced("overlays.blur_radius", 700, |draft| {
            draft.overlays.blur_radius = Some(38.0);
        });
        assert!(e4.changed);
        assert!(!e4.coalesced);
        assert_eq!(session.undo_len(), 2);

        session.commit_continuous_edit();
        assert!(!session.has_active_continuous_edit());

        let e5 = session.edit_draft_coalesced("overlays.blur_radius", 750, |draft| {
            draft.overlays.blur_radius = Some(40.0);
        });
        assert!(e5.changed);
        assert!(!e5.coalesced);
        assert_eq!(session.undo_len(), 3);

        let _ = session.undo();
        assert_eq!(session.draft().overlays.blur_radius, Some(38.0));
        let _ = session.undo();
        assert_eq!(session.draft().overlays.blur_radius, Some(34.0));
        let _ = session.undo();
        assert_eq!(session.draft().overlays.blur_radius, None);
    }

    #[test]
    fn import_invalid_json_rejects_without_mutating_and_out_of_range_clamps_into_draft() {
        let mut session = make_session(ThemeKind::Dark);
        let _ = session.edit_draft(|draft| {
            draft.overlays.blur_radius = Some(20.0);
        });
        let _ = session.apply();

        let bad_json = session.import_json_str("{ not valid json");
        assert!(matches!(bad_json, Err(ThemeImportError::InvalidJson(_))));
        assert_eq!(session.draft().overlays.blur_radius, Some(20.0));
        assert_eq!(session.committed().overlays.blur_radius, Some(20.0));

        let future_json = r#"{"schema_version": 99, "meta": {"id": "future", "name": "Future"}}"#;
        let future_res = session.import_json_str(future_json);
        assert_eq!(
            future_res,
            Err(ThemeImportError::UnsupportedSchemaVersion {
                found: 99,
                max_supported: CURRENT_THEME_SCHEMA_VERSION,
            })
        );

        let out_of_range_json = r#"{
            "schema_version": 1,
            "meta": {"id": "shared", "name": "Shared Glass"},
            "overlays": {
                "blur_radius": 999.0,
                "surface_opacity": 0.05,
                "border_opacity": 0.99,
                "saturation": -3.0
            },
            "metrics": {
                "ctrl_h": 8.0,
                "panel_w": 1200.0
            },
            "custom_agent_tag": "keep-me"
        }"#;
        let outcome = session
            .import_json_str(out_of_range_json)
            .expect("clamped import should succeed");
        assert!(outcome.was_clamped);
        assert!(outcome.edit.changed);
        assert!(
            outcome
                .diagnostics
                .items
                .iter()
                .any(|d| d.code == DIAG_L0_CLAMPED)
        );
        assert_eq!(
            session.draft().overlays.blur_radius,
            Some(FLOATING_BLUR_MAX)
        );
        assert_eq!(
            session.draft().overlays.surface_opacity,
            Some(FLOATING_SURFACE_OPACITY_MIN)
        );
        assert_eq!(
            session.draft().overlays.border_opacity,
            Some(FLOATING_BORDER_OPACITY_MAX)
        );
        assert_eq!(
            session.draft().overlays.saturation,
            Some(FLOATING_SATURATION_MIN)
        );
        assert_eq!(
            session.draft().metrics.ctrl_h,
            Some(FLOATING_MIN_CTRL_HEIGHT)
        );
        assert_eq!(
            session.draft().metrics.panel_w,
            Some(FLOATING_MAX_PANEL_WIDTH)
        );
        assert_eq!(
            session.draft().extra.get("custom_agent_tag"),
            Some(&serde_json::Value::String("keep-me".to_owned()))
        );
        assert_eq!(session.committed().overlays.blur_radius, Some(20.0));
        assert!(session.has_uncommitted_changes());
    }

    #[test]
    fn one_click_safe_fixes_resolve_l1_warnings_and_errors() {
        let mut session = make_session(ThemeKind::Dark);
        let _ = session.edit_draft(|draft| {
            draft.overlays.surface_opacity = Some(0.28);
            draft.overlays.blur_radius = Some(6.0);
            draft.overlays.saturation = Some(1.95);
            draft.overlays.luminosity_opacity = Some(0.0);
            draft.metrics.panel_w = Some(200.0);
            draft.metrics.panel_pad = Some(48.0);
            draft.metrics.section_pad = Some(48.0);
        });

        let diags = session.diagnostics();
        assert!(
            diags
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_TRANSLUCENT_VISIBILITY)
        );
        assert!(
            diags
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_LOW_OPACITY_LOW_BLUR)
        );
        assert!(
            diags
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_DARK_HIGH_SAT_MUDDY)
        );
        assert!(
            diags
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_METRICS_WRAP_OVERFLOW)
        );

        let fixes = session.available_safe_fixes();
        assert!(!fixes.is_empty());

        let blur_fix = session.apply_safe_fix(DIAG_L1_LOW_OPACITY_LOW_BLUR, "overlays.blur_radius");
        assert!(blur_fix.changed);
        assert!(
            !session
                .diagnostics()
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_LOW_OPACITY_LOW_BLUR)
        );

        let all_fix = session.apply_all_safe_fixes();
        assert!(all_fix.changed);
        assert!(session.diagnostics().passed());
        assert!(
            !session
                .diagnostics()
                .items
                .iter()
                .any(|d| d.code == DIAG_L1_DARK_HIGH_SAT_MUDDY
                    || d.code == DIAG_L1_TRANSLUCENT_VISIBILITY
                    || d.code == DIAG_L1_METRICS_WRAP_OVERFLOW)
        );

        let _ = session.undo();
        assert!(!session.diagnostics().passed());
    }
}
