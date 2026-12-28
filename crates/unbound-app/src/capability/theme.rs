use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use unbound_theme::ThemeKind;
use unbound_theme::dirty_flags::ThemeDirtyFlags;
use unbound_theme::floating_metrics::{FloatingMetrics, FloatingSpacingPreset};
use unbound_theme::floating_surface::{
    FloatingSurfaceRecipe, FloatingTintPreset, ResolvedFloatingSurface, TabActiveStyle,
};
use unbound_theme::store::{
    ThemeDryRunOutcome, ThemeRevision, ThemeStore, ThemeStoreError, ThemeStoreSnapshot,
    ThemeUpdateOutcome,
};
use unbound_theme::surface::SurfaceStyle;
use unbound_theme::theme_file::{
    FloatingMetricsPatch, ResolvedTheme, ThemeFile, ThemeIntents, ThemeMeta, ThemeOverlayPatch,
};
use unbound_theme::validation::{
    ADR_0127_DARK_MIN_TRANSLUCENT_ALPHA, ADR_0127_LIGHT_MIN_TRANSLUCENT_ALPHA,
    AccessibilityContext, ThemeDiagnostics,
};

use crate::capability::registry::CapabilityRegistry;
use crate::capability::types::{
    CapabilityError, CapabilityExposure, CapabilityHandler, CapabilityProvider, CapabilityResult,
    CapabilityRisk, CapabilitySpec, ExecutionMode, InvocationContext,
};

pub const THEME_CAPABILITY_PROVIDER_ID: &str = "builtin.theme";
pub const THEME_CAPABILITY_GROUP: &str = "theme";

pub const CAPABILITY_THEME_GET: &str = "theme.get";
pub const CAPABILITY_THEME_PATCH: &str = "theme.patch";
pub const CAPABILITY_THEME_DIAGNOSTICS: &str = "theme.diagnostics";
pub const CAPABILITY_THEME_RESET: &str = "theme.reset";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeDirtyFlagsView {
    pub bits: u8,
    pub visual_uniform: bool,
    pub geometry_paint: bool,
    pub pipeline_material: bool,
    pub layout_metrics: bool,
}

impl From<ThemeDirtyFlags> for ThemeDirtyFlagsView {
    fn from(flags: ThemeDirtyFlags) -> Self {
        Self {
            bits: flags.bits(),
            visual_uniform: flags.needs_visual_uniform(),
            geometry_paint: flags.needs_geometry_paint(),
            pipeline_material: flags.needs_pipeline_material(),
            layout_metrics: flags.needs_layout_metrics(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VisibilityFloorReport {
    pub theme_kind: ThemeKind,
    pub light_min_alpha: f32,
    pub dark_min_alpha: f32,
    pub active_min_alpha: f32,
    pub effective_style: SurfaceStyle,
    pub surface_alpha: f32,
    pub panel_alpha: f32,
    pub translucent_surface: bool,
    pub compliant: bool,
}

impl VisibilityFloorReport {
    #[must_use]
    pub fn from_resolved(resolved: &ResolvedTheme) -> Self {
        let active_min_alpha = match resolved.theme_kind {
            ThemeKind::Light => ADR_0127_LIGHT_MIN_TRANSLUCENT_ALPHA,
            ThemeKind::Dark | ThemeKind::HighContrast => ADR_0127_DARK_MIN_TRANSLUCENT_ALPHA,
        };
        let effective_style = resolved.surface.effective_style;
        let translucent_surface = matches!(
            effective_style,
            SurfaceStyle::Acrylic | SurfaceStyle::Translucent
        );
        let surface_alpha = resolved.surface.tint_srgb[3];
        let panel_alpha = resolved.surface.panel_tint_srgb[3];
        let compliant = !translucent_surface
            || (surface_alpha + 1.0e-4 >= active_min_alpha
                && panel_alpha + 1.0e-4 >= active_min_alpha);
        Self {
            theme_kind: resolved.theme_kind,
            light_min_alpha: ADR_0127_LIGHT_MIN_TRANSLUCENT_ALPHA,
            dark_min_alpha: ADR_0127_DARK_MIN_TRANSLUCENT_ALPHA,
            active_min_alpha,
            effective_style,
            surface_alpha,
            panel_alpha,
            translucent_surface,
            compliant,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeCapabilityMutationEvent {
    pub capability: &'static str,
    pub revision: u64,
    pub previous_revision: u64,
    pub changed: bool,
    pub force_instant: bool,
    pub dirty_flags: ThemeDirtyFlags,
}

pub type ThemeMutationListener = Arc<dyn Fn(&ThemeCapabilityMutationEvent) + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Serialize)]
struct AccessibilityView {
    theme_kind: ThemeKind,
    system_transparency_enabled: bool,
    l2_hard_degraded: bool,
}

impl From<AccessibilityContext> for AccessibilityView {
    fn from(a11y: AccessibilityContext) -> Self {
        Self {
            theme_kind: a11y.theme_kind,
            system_transparency_enabled: a11y.system_transparency_enabled,
            l2_hard_degraded: a11y.forces_solid(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct ResolvedSurfaceView {
    effective_style: SurfaceStyle,
    tint_srgb: [f32; 4],
    panel_tint_srgb: [f32; 4],
    blur_radius: f32,
    saturation: f32,
    luminosity_opacity: f32,
    noise_opacity: f32,
    border_opacity: f32,
    border_width: f32,
    shadow_scale: f32,
    tab_active_style: TabActiveStyle,
}

impl From<&ResolvedFloatingSurface> for ResolvedSurfaceView {
    fn from(surface: &ResolvedFloatingSurface) -> Self {
        Self {
            effective_style: surface.effective_style,
            tint_srgb: surface.tint_srgb,
            panel_tint_srgb: surface.panel_tint_srgb,
            blur_radius: surface.blur_radius,
            saturation: surface.saturation,
            luminosity_opacity: surface.luminosity_opacity,
            noise_opacity: surface.noise_opacity,
            border_opacity: surface.border_opacity,
            border_width: surface.border_width,
            shadow_scale: surface.shadow_scale,
            tab_active_style: surface.tab_active_style,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct ClampedRecipeView {
    blur_radius: f32,
    saturation: f32,
    surface_opacity: f32,
    panel_alpha_delta: f32,
    luminosity_opacity: f32,
    noise_opacity: f32,
    border_opacity: f32,
    border_width: f32,
    shadow_scale: f32,
    tab_active_style: TabActiveStyle,
}

impl From<&FloatingSurfaceRecipe> for ClampedRecipeView {
    fn from(recipe: &FloatingSurfaceRecipe) -> Self {
        Self {
            blur_radius: recipe.blur_radius,
            saturation: recipe.saturation,
            surface_opacity: recipe.surface_opacity,
            panel_alpha_delta: recipe.panel_alpha_delta,
            luminosity_opacity: recipe.luminosity_opacity,
            noise_opacity: recipe.noise_opacity,
            border_opacity: recipe.border_opacity,
            border_width: recipe.border_width,
            shadow_scale: recipe.shadow_scale,
            tab_active_style: recipe.tab_active_style,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct FloatingMetricsView {
    preset: FloatingSpacingPreset,
    dpi_scale: f32,
    edge_inset: f32,
    bar_pad: f32,
    cluster_pad: f32,
    cluster_gap: f32,
    btn_gap: f32,
    ctrl_h: f32,
    btn_px: f32,
    bar_h: f32,
    cluster_h: f32,
    panel_w: f32,
    panel_pad: f32,
    section_gap: f32,
    section_pad: f32,
    item_gap: f32,
    seg_h: f32,
    seg_pad: f32,
    seg_gap: f32,
    seg_container_h: f32,
    dock_w: f32,
    dock_py: f32,
    dock_px: f32,
    corner_n: f32,
    bar_outer_radius: f32,
    cluster_radius: f32,
    ctrl_radius: f32,
    panel_outer_radius: f32,
    section_radius: f32,
    seg_container_radius: f32,
    seg_item_radius: f32,
    dock_outer_radius: f32,
}

impl From<&FloatingMetrics> for FloatingMetricsView {
    fn from(metrics: &FloatingMetrics) -> Self {
        Self {
            preset: metrics.preset,
            dpi_scale: metrics.dpi_scale,
            edge_inset: metrics.edge_inset,
            bar_pad: metrics.bar_pad,
            cluster_pad: metrics.cluster_pad,
            cluster_gap: metrics.cluster_gap,
            btn_gap: metrics.btn_gap,
            ctrl_h: metrics.ctrl_h,
            btn_px: metrics.btn_px,
            bar_h: metrics.bar_h,
            cluster_h: metrics.cluster_h,
            panel_w: metrics.panel_w,
            panel_pad: metrics.panel_pad,
            section_gap: metrics.section_gap,
            section_pad: metrics.section_pad,
            item_gap: metrics.item_gap,
            seg_h: metrics.seg_h,
            seg_pad: metrics.seg_pad,
            seg_gap: metrics.seg_gap,
            seg_container_h: metrics.seg_container_h,
            dock_w: metrics.dock_w,
            dock_py: metrics.dock_py,
            dock_px: metrics.dock_px,
            corner_n: metrics.corner_n,
            bar_outer_radius: metrics.bar_outer_radius,
            cluster_radius: metrics.cluster_radius,
            ctrl_radius: metrics.ctrl_radius,
            panel_outer_radius: metrics.panel_outer_radius,
            section_radius: metrics.section_radius,
            seg_container_radius: metrics.seg_container_radius,
            seg_item_radius: metrics.seg_item_radius,
            dock_outer_radius: metrics.dock_outer_radius,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct ResolvedThemeSummary {
    schema_version: u32,
    theme_kind: ThemeKind,
    tint_preset: FloatingTintPreset,
    requested_style: SurfaceStyle,
    clamped_recipe: ClampedRecipeView,
    surface: ResolvedSurfaceView,
    metrics: FloatingMetricsView,
}

impl From<&ResolvedTheme> for ResolvedThemeSummary {
    fn from(resolved: &ResolvedTheme) -> Self {
        Self {
            schema_version: resolved.schema_version,
            theme_kind: resolved.theme_kind,
            tint_preset: resolved.tint_preset,
            requested_style: resolved.requested_style,
            clamped_recipe: ClampedRecipeView::from(&resolved.clamped_recipe),
            surface: ResolvedSurfaceView::from(&resolved.surface),
            metrics: FloatingMetricsView::from(&resolved.metrics),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeGetParams {
    #[serde(default)]
    include_diagnostics: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeDiagnosticsParams {}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeMetaPatchInput {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    author: Option<Option<String>>,
    #[serde(default)]
    description: Option<Option<String>>,
    #[serde(default)]
    base_theme: Option<Option<ThemeKind>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeIntentsPatchInput {
    #[serde(default)]
    theme_kind: Option<Option<ThemeKind>>,
    #[serde(default)]
    tint_preset: Option<Option<FloatingTintPreset>>,
    #[serde(default)]
    surface_style: Option<Option<SurfaceStyle>>,
    #[serde(default)]
    spacing_preset: Option<Option<FloatingSpacingPreset>>,
    #[serde(default)]
    tab_active_style: Option<Option<TabActiveStyle>>,
    #[serde(default)]
    accent_srgb: Option<Option<[f32; 4]>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeOverlayPatchInput {
    #[serde(default)]
    tint_preset: Option<Option<FloatingTintPreset>>,
    #[serde(default)]
    surface_style: Option<Option<SurfaceStyle>>,
    #[serde(default)]
    blur_radius: Option<Option<f32>>,
    #[serde(default)]
    saturation: Option<Option<f32>>,
    #[serde(default)]
    surface_opacity: Option<Option<f32>>,
    #[serde(default)]
    panel_alpha_delta: Option<Option<f32>>,
    #[serde(default)]
    luminosity_opacity: Option<Option<f32>>,
    #[serde(default)]
    noise_opacity: Option<Option<f32>>,
    #[serde(default)]
    border_opacity: Option<Option<f32>>,
    #[serde(default)]
    border_width: Option<Option<f32>>,
    #[serde(default)]
    shadow_scale: Option<Option<f32>>,
    #[serde(default)]
    tab_active_style: Option<Option<TabActiveStyle>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FloatingMetricsPatchInput {
    #[serde(default)]
    preset: Option<Option<FloatingSpacingPreset>>,
    #[serde(default)]
    edge_inset: Option<Option<f32>>,
    #[serde(default)]
    bar_pad: Option<Option<f32>>,
    #[serde(default)]
    cluster_pad: Option<Option<f32>>,
    #[serde(default)]
    cluster_gap: Option<Option<f32>>,
    #[serde(default)]
    btn_gap: Option<Option<f32>>,
    #[serde(default)]
    ctrl_h: Option<Option<f32>>,
    #[serde(default)]
    btn_px: Option<Option<f32>>,
    #[serde(default)]
    panel_w: Option<Option<f32>>,
    #[serde(default)]
    panel_pad: Option<Option<f32>>,
    #[serde(default)]
    section_gap: Option<Option<f32>>,
    #[serde(default)]
    section_pad: Option<Option<f32>>,
    #[serde(default)]
    item_gap: Option<Option<f32>>,
    #[serde(default)]
    seg_h: Option<Option<f32>>,
    #[serde(default)]
    seg_pad: Option<Option<f32>>,
    #[serde(default)]
    seg_gap: Option<Option<f32>>,
    #[serde(default)]
    dock_w: Option<Option<f32>>,
    #[serde(default)]
    dock_py: Option<Option<f32>>,
    #[serde(default)]
    dock_px: Option<Option<f32>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemePatchParams {
    #[serde(default)]
    expected_revision: Option<u64>,
    #[serde(default)]
    force_instant: bool,
    #[serde(default)]
    dry_run: bool,
    #[serde(default)]
    meta: Option<ThemeMetaPatchInput>,
    #[serde(default)]
    intents: Option<ThemeIntentsPatchInput>,
    #[serde(default)]
    overlays: Option<ThemeOverlayPatchInput>,
    #[serde(default)]
    metrics: Option<FloatingMetricsPatchInput>,
    #[serde(default)]
    palette_overrides: Option<BTreeMap<String, Option<[f32; 4]>>>,
    #[serde(default)]
    clear_palette_overrides: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeResetParams {
    #[serde(default)]
    expected_revision: Option<u64>,
    #[serde(default)]
    force_instant: bool,
}

#[derive(Clone, Debug, Serialize)]
struct ThemeGetResponse {
    revision: u64,
    file: ThemeFile,
    resolved: ResolvedThemeSummary,
    accessibility: AccessibilityView,
    visibility_floor: VisibilityFloorReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostics: Option<ThemeDiagnostics>,
}

#[derive(Clone, Debug, Serialize)]
struct ThemeDiagnosticsResponse {
    revision: u64,
    has_blocking: bool,
    diagnostics: ThemeDiagnostics,
    accessibility: AccessibilityView,
    visibility_floor: VisibilityFloorReport,
}

#[derive(Clone, Debug, Serialize)]
struct ThemePatchResponse {
    revision: u64,
    previous_revision: u64,
    applied: bool,
    changed: bool,
    dry_run: bool,
    force_instant: bool,
    has_blocking: bool,
    dirty_flags: ThemeDirtyFlagsView,
    diagnostics: ThemeDiagnostics,
    visibility_floor: VisibilityFloorReport,
    accessibility: AccessibilityView,
    resolved: ResolvedThemeSummary,
    file: ThemeFile,
}

#[derive(Clone, Debug, Serialize)]
struct ThemeResetResponse {
    revision: u64,
    previous_revision: u64,
    changed: bool,
    force_instant: bool,
    has_blocking: bool,
    dirty_flags: ThemeDirtyFlagsView,
    diagnostics: ThemeDiagnostics,
    visibility_floor: VisibilityFloorReport,
    accessibility: AccessibilityView,
    resolved: ResolvedThemeSummary,
    file: ThemeFile,
}

#[derive(Clone)]
pub struct ThemeCapabilityService {
    store: ThemeStore,
    listener: Option<ThemeMutationListener>,
}

impl std::fmt::Debug for ThemeCapabilityService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThemeCapabilityService")
            .field("store", &self.store)
            .field("has_listener", &self.listener.is_some())
            .finish()
    }
}

impl ThemeCapabilityService {
    #[must_use]
    pub fn new(store: ThemeStore) -> Self {
        Self {
            store,
            listener: None,
        }
    }

    #[must_use]
    pub fn with_listener(mut self, listener: ThemeMutationListener) -> Self {
        self.listener = Some(listener);
        self
    }

    #[must_use]
    pub fn store(&self) -> &ThemeStore {
        &self.store
    }

    pub fn register_into_registry(
        &self,
        registry: &mut CapabilityRegistry,
    ) -> Result<(), CapabilityError> {
        registry.register_provider(self)
    }

    #[cfg(feature = "control-plane")]
    pub fn register_into_gateway(
        &self,
        gateway: &crate::control_plane::ControlPlaneGateway,
    ) -> Result<(), CapabilityError> {
        for (spec, handler) in self.capability_entries() {
            gateway.register_capability(spec, handler)?;
        }
        Ok(())
    }

    #[must_use]
    pub fn capability_entries(&self) -> Vec<(CapabilitySpec, Arc<dyn CapabilityHandler>)> {
        let specs = theme_capability_specs();
        let mut entries: Vec<(CapabilitySpec, Arc<dyn CapabilityHandler>)> =
            Vec::with_capacity(specs.len());
        for spec in specs {
            let service = self.clone();
            let capability_name = spec.name.clone();
            let handler: Arc<dyn CapabilityHandler> =
                Arc::new(move |ctx: &InvocationContext, params: Value| {
                    service.invoke(&capability_name, ctx, params)
                });
            entries.push((spec, handler));
        }
        entries
    }

    pub fn invoke(
        &self,
        capability: &str,
        ctx: &InvocationContext,
        params: Value,
    ) -> CapabilityResult {
        match capability {
            CAPABILITY_THEME_GET => self.handle_get(params),
            CAPABILITY_THEME_PATCH => self.handle_patch(ctx, params),
            CAPABILITY_THEME_DIAGNOSTICS => self.handle_diagnostics(params),
            CAPABILITY_THEME_RESET => self.handle_reset(ctx, params),
            other => Err(CapabilityError::not_found(
                format!("unknown theme capability '{other}'"),
                Some(other.to_owned()),
            )),
        }
    }

    fn handle_get(&self, params: Value) -> CapabilityResult {
        let parsed: ThemeGetParams = parse_strict_params(CAPABILITY_THEME_GET, params)?;
        let snapshot = self.store.snapshot().map_err(map_store_error)?;
        let include_diagnostics = parsed.include_diagnostics.unwrap_or(true);
        let response = build_get_response(snapshot, include_diagnostics);
        serialize_response(response)
    }

    fn handle_diagnostics(&self, params: Value) -> CapabilityResult {
        let _parsed: ThemeDiagnosticsParams =
            parse_strict_params(CAPABILITY_THEME_DIAGNOSTICS, params)?;
        let snapshot = self.store.snapshot().map_err(map_store_error)?;
        let diagnostics = self.store.validate_current().map_err(map_store_error)?;
        let visibility_floor = VisibilityFloorReport::from_resolved(&snapshot.resolved);
        let response = ThemeDiagnosticsResponse {
            revision: snapshot.revision.raw(),
            has_blocking: diagnostics.has_errors(),
            diagnostics,
            accessibility: AccessibilityView::from(snapshot.resolve_context.a11y),
            visibility_floor,
        };
        serialize_response(response)
    }

    fn handle_patch(&self, ctx: &InvocationContext, params: Value) -> CapabilityResult {
        let parsed: ThemePatchParams = parse_strict_params(CAPABILITY_THEME_PATCH, params)?;
        validate_patch_floats(&parsed)?;
        let expected_revision = resolve_expected_revision(parsed.expected_revision, ctx)?;
        let force_instant = parsed.force_instant;

        if parsed.dry_run {
            let outcome: ThemeDryRunOutcome = self
                .store
                .preview_update(expected_revision, |file| apply_patch_to_file(file, &parsed))
                .map_err(map_store_error)?;
            let resolve_context = self.store.resolve_context().map_err(map_store_error)?;
            let visibility_floor = VisibilityFloorReport::from_resolved(&outcome.resolved);
            let response = ThemePatchResponse {
                revision: outcome.revision.raw(),
                previous_revision: outcome.revision.raw(),
                applied: false,
                changed: !outcome.dirty_flags.is_empty(),
                dry_run: true,
                force_instant,
                has_blocking: outcome.diagnostics.has_errors(),
                dirty_flags: ThemeDirtyFlagsView::from(outcome.dirty_flags),
                diagnostics: outcome.diagnostics,
                visibility_floor,
                accessibility: AccessibilityView::from(resolve_context.a11y),
                resolved: ResolvedThemeSummary::from(&outcome.resolved),
                file: outcome.preview_file,
            };
            return serialize_response(response);
        }

        let outcome: ThemeUpdateOutcome = self
            .store
            .update_file(expected_revision, |file| apply_patch_to_file(file, &parsed))
            .map_err(map_store_error)?;
        let snapshot = self.store.snapshot().map_err(map_store_error)?;

        if let Some(listener) = &self.listener {
            let event = ThemeCapabilityMutationEvent {
                capability: CAPABILITY_THEME_PATCH,
                revision: outcome.revision.raw(),
                previous_revision: outcome.previous_revision.raw(),
                changed: outcome.changed,
                force_instant,
                dirty_flags: outcome.dirty_flags,
            };
            listener(&event);
        }

        let visibility_floor = VisibilityFloorReport::from_resolved(&outcome.resolved);
        let response = ThemePatchResponse {
            revision: outcome.revision.raw(),
            previous_revision: outcome.previous_revision.raw(),
            applied: true,
            changed: outcome.changed,
            dry_run: false,
            force_instant,
            has_blocking: outcome.diagnostics.has_errors(),
            dirty_flags: ThemeDirtyFlagsView::from(outcome.dirty_flags),
            diagnostics: outcome.diagnostics,
            visibility_floor,
            accessibility: AccessibilityView::from(snapshot.resolve_context.a11y),
            resolved: ResolvedThemeSummary::from(&outcome.resolved),
            file: snapshot.file,
        };
        serialize_response(response)
    }

    fn handle_reset(&self, ctx: &InvocationContext, params: Value) -> CapabilityResult {
        let parsed: ThemeResetParams = parse_strict_params(CAPABILITY_THEME_RESET, params)?;
        let expected_revision = resolve_expected_revision(parsed.expected_revision, ctx)?;
        let force_instant = parsed.force_instant;

        let outcome = self
            .store
            .reset_to_safe_theme(expected_revision)
            .map_err(map_store_error)?;
        let snapshot = self.store.snapshot().map_err(map_store_error)?;

        if let Some(listener) = &self.listener {
            let event = ThemeCapabilityMutationEvent {
                capability: CAPABILITY_THEME_RESET,
                revision: outcome.revision.raw(),
                previous_revision: outcome.previous_revision.raw(),
                changed: outcome.changed,
                force_instant,
                dirty_flags: outcome.dirty_flags,
            };
            listener(&event);
        }

        let visibility_floor = VisibilityFloorReport::from_resolved(&outcome.resolved);
        let response = ThemeResetResponse {
            revision: outcome.revision.raw(),
            previous_revision: outcome.previous_revision.raw(),
            changed: outcome.changed,
            force_instant,
            has_blocking: outcome.diagnostics.has_errors(),
            dirty_flags: ThemeDirtyFlagsView::from(outcome.dirty_flags),
            diagnostics: outcome.diagnostics,
            visibility_floor,
            accessibility: AccessibilityView::from(snapshot.resolve_context.a11y),
            resolved: ResolvedThemeSummary::from(&outcome.resolved),
            file: snapshot.file,
        };
        serialize_response(response)
    }
}

impl CapabilityProvider for ThemeCapabilityService {
    fn provider_id(&self) -> &str {
        THEME_CAPABILITY_PROVIDER_ID
    }

    fn specs(&self) -> Vec<CapabilitySpec> {
        theme_capability_specs()
    }
}

pub fn register_theme_capabilities(
    registry: &mut CapabilityRegistry,
) -> Result<(), CapabilityError> {
    struct StaticThemeProvider;

    impl CapabilityProvider for StaticThemeProvider {
        fn provider_id(&self) -> &str {
            THEME_CAPABILITY_PROVIDER_ID
        }

        fn specs(&self) -> Vec<CapabilitySpec> {
            theme_capability_specs()
        }
    }

    registry.register_provider(&StaticThemeProvider)
}

#[must_use]
pub fn theme_capability_specs() -> Vec<CapabilitySpec> {
    vec![
        build_theme_get_spec(),
        build_theme_patch_spec(),
        build_theme_diagnostics_spec(),
        build_theme_reset_spec(),
    ]
}

fn mcp_sync_exposure() -> CapabilityExposure {
    CapabilityExposure {
        mcp: true,
        cli: true,
        palette: true,
        host_ipc: true,
    }
}

fn build_theme_get_spec() -> CapabilitySpec {
    CapabilitySpec::new(
        CAPABILITY_THEME_GET,
        "Read current theme snapshot, revision, resolved surface/metrics, accessibility context, visibility floor report, and optional diagnostics.",
        CapabilityRisk::ReadOnly,
        theme_get_input_schema(),
    )
    .expect("theme.get capability name is valid")
    .with_group(THEME_CAPABILITY_GROUP)
    .with_execution_mode(ExecutionMode::Sync)
    .with_exposure(mcp_sync_exposure())
    .with_output_schema(theme_get_output_schema())
}

fn build_theme_patch_spec() -> CapabilitySpec {
    CapabilitySpec::new(
        CAPABILITY_THEME_PATCH,
        "Apply or dry-run a partial theme patch with optimistic expected_revision locking, force_instant rendering toggle, and synchronous L1 ThemeDiagnostics.",
        CapabilityRisk::Mutating,
        theme_patch_input_schema(),
    )
    .expect("theme.patch capability name is valid")
    .with_group(THEME_CAPABILITY_GROUP)
    .with_execution_mode(ExecutionMode::Sync)
    .with_exposure(mcp_sync_exposure())
    .with_output_schema(theme_patch_output_schema())
}

fn build_theme_diagnostics_spec() -> CapabilitySpec {
    CapabilitySpec::new(
        CAPABILITY_THEME_DIAGNOSTICS,
        "Run L0/L1/L2 validation diagnostics on the active theme including WCAG contrast checks and ADR-0127 translucent visibility floors.",
        CapabilityRisk::ReadOnly,
        theme_diagnostics_input_schema(),
    )
    .expect("theme.diagnostics capability name is valid")
    .with_group(THEME_CAPABILITY_GROUP)
    .with_execution_mode(ExecutionMode::Sync)
    .with_exposure(mcp_sync_exposure())
    .with_output_schema(theme_diagnostics_output_schema())
}

fn build_theme_reset_spec() -> CapabilitySpec {
    CapabilitySpec::new(
        CAPABILITY_THEME_RESET,
        "Reset theme and surface overrides to the safe baseline, increment revision, and preserve L2 accessibility hard-degradation invariants.",
        CapabilityRisk::Mutating,
        theme_reset_input_schema(),
    )
    .expect("theme.reset capability name is valid")
    .with_group(THEME_CAPABILITY_GROUP)
    .with_execution_mode(ExecutionMode::Sync)
    .with_exposure(mcp_sync_exposure())
    .with_output_schema(theme_reset_output_schema())
}

fn theme_kind_schema() -> Value {
    json!({
        "type": "string",
        "enum": ["light", "dark", "high-contrast"]
    })
}

fn nullable_theme_kind_schema() -> Value {
    json!({
        "type": ["string", "null"],
        "enum": ["light", "dark", "high-contrast", null]
    })
}

fn nullable_tint_preset_schema() -> Value {
    json!({
        "type": ["string", "null"],
        "enum": [
            "obsidian",
            "deep-clear",
            "ultra-clear",
            "high-contrast-glass",
            "cool-slate",
            "warm-paper",
            null
        ]
    })
}

fn nullable_surface_style_schema() -> Value {
    json!({
        "type": ["string", "null"],
        "enum": ["Acrylic", "Solid", "Translucent", "Flat", null]
    })
}

fn nullable_spacing_preset_schema() -> Value {
    json!({
        "type": ["string", "null"],
        "enum": [
            "ultra-compact",
            "compact",
            "standard",
            "relaxed",
            "airy",
            "spacious",
            null
        ]
    })
}

fn nullable_tab_active_style_schema() -> Value {
    json!({
        "type": ["string", "null"],
        "enum": [
            "adaptive-monochrome",
            "translucent-accent-border",
            "solid-accent",
            null
        ]
    })
}

fn nullable_rgba_schema() -> Value {
    json!({
        "oneOf": [
            { "type": "null" },
            {
                "type": "array",
                "items": { "type": "number" },
                "minItems": 4,
                "maxItems": 4
            }
        ]
    })
}

fn nullable_number_schema() -> Value {
    json!({
        "type": ["number", "null"]
    })
}

fn theme_get_input_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "include_diagnostics": {
                "type": "boolean",
                "default": true
            }
        }
    })
}

fn theme_diagnostics_input_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {}
    })
}

fn theme_patch_input_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "expected_revision": {
                "type": "integer",
                "minimum": 0
            },
            "force_instant": {
                "type": "boolean",
                "default": false
            },
            "dry_run": {
                "type": "boolean",
                "default": false
            },
            "meta": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "author": { "type": ["string", "null"] },
                    "description": { "type": ["string", "null"] },
                    "base_theme": nullable_theme_kind_schema()
                }
            },
            "intents": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "theme_kind": nullable_theme_kind_schema(),
                    "tint_preset": nullable_tint_preset_schema(),
                    "surface_style": nullable_surface_style_schema(),
                    "spacing_preset": nullable_spacing_preset_schema(),
                    "tab_active_style": nullable_tab_active_style_schema(),
                    "accent_srgb": nullable_rgba_schema()
                }
            },
            "overlays": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "tint_preset": nullable_tint_preset_schema(),
                    "surface_style": nullable_surface_style_schema(),
                    "blur_radius": nullable_number_schema(),
                    "saturation": nullable_number_schema(),
                    "surface_opacity": nullable_number_schema(),
                    "panel_alpha_delta": nullable_number_schema(),
                    "luminosity_opacity": nullable_number_schema(),
                    "noise_opacity": nullable_number_schema(),
                    "border_opacity": nullable_number_schema(),
                    "border_width": nullable_number_schema(),
                    "shadow_scale": nullable_number_schema(),
                    "tab_active_style": nullable_tab_active_style_schema()
                }
            },
            "metrics": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "preset": nullable_spacing_preset_schema(),
                    "edge_inset": nullable_number_schema(),
                    "bar_pad": nullable_number_schema(),
                    "cluster_pad": nullable_number_schema(),
                    "cluster_gap": nullable_number_schema(),
                    "btn_gap": nullable_number_schema(),
                    "ctrl_h": nullable_number_schema(),
                    "btn_px": nullable_number_schema(),
                    "panel_w": nullable_number_schema(),
                    "panel_pad": nullable_number_schema(),
                    "section_gap": nullable_number_schema(),
                    "section_pad": nullable_number_schema(),
                    "item_gap": nullable_number_schema(),
                    "seg_h": nullable_number_schema(),
                    "seg_pad": nullable_number_schema(),
                    "seg_gap": nullable_number_schema(),
                    "dock_w": nullable_number_schema(),
                    "dock_py": nullable_number_schema(),
                    "dock_px": nullable_number_schema()
                }
            },
            "palette_overrides": {
                "type": "object",
                "additionalProperties": nullable_rgba_schema()
            },
            "clear_palette_overrides": {
                "type": "boolean",
                "default": false
            }
        }
    })
}

fn theme_reset_input_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "expected_revision": {
                "type": "integer",
                "minimum": 0
            },
            "force_instant": {
                "type": "boolean",
                "default": false
            }
        }
    })
}

fn dirty_flags_output_schema() -> Value {
    json!({
        "type": "object",
        "required": [
            "bits",
            "visual_uniform",
            "geometry_paint",
            "pipeline_material",
            "layout_metrics"
        ],
        "properties": {
            "bits": { "type": "integer", "minimum": 0, "maximum": 15 },
            "visual_uniform": { "type": "boolean" },
            "geometry_paint": { "type": "boolean" },
            "pipeline_material": { "type": "boolean" },
            "layout_metrics": { "type": "boolean" }
        }
    })
}

fn visibility_floor_output_schema() -> Value {
    json!({
        "type": "object",
        "required": [
            "theme_kind",
            "light_min_alpha",
            "dark_min_alpha",
            "active_min_alpha",
            "effective_style",
            "surface_alpha",
            "panel_alpha",
            "translucent_surface",
            "compliant"
        ],
        "properties": {
            "theme_kind": theme_kind_schema(),
            "light_min_alpha": { "type": "number" },
            "dark_min_alpha": { "type": "number" },
            "active_min_alpha": { "type": "number" },
            "effective_style": {
                "type": "string",
                "enum": ["Acrylic", "Solid", "Translucent", "Flat"]
            },
            "surface_alpha": { "type": "number" },
            "panel_alpha": { "type": "number" },
            "translucent_surface": { "type": "boolean" },
            "compliant": { "type": "boolean" }
        }
    })
}

fn theme_get_output_schema() -> Value {
    json!({
        "type": "object",
        "required": ["revision", "file", "resolved", "accessibility", "visibility_floor"],
        "properties": {
            "revision": { "type": "integer", "minimum": 0 },
            "file": { "type": "object" },
            "resolved": { "type": "object" },
            "accessibility": { "type": "object" },
            "visibility_floor": visibility_floor_output_schema(),
            "diagnostics": { "type": "object" }
        }
    })
}

fn theme_diagnostics_output_schema() -> Value {
    json!({
        "type": "object",
        "required": [
            "revision",
            "has_blocking",
            "diagnostics",
            "accessibility",
            "visibility_floor"
        ],
        "properties": {
            "revision": { "type": "integer", "minimum": 0 },
            "has_blocking": { "type": "boolean" },
            "diagnostics": { "type": "object" },
            "accessibility": { "type": "object" },
            "visibility_floor": visibility_floor_output_schema()
        }
    })
}

fn theme_patch_output_schema() -> Value {
    json!({
        "type": "object",
        "required": [
            "revision",
            "previous_revision",
            "applied",
            "changed",
            "dry_run",
            "force_instant",
            "has_blocking",
            "dirty_flags",
            "diagnostics",
            "visibility_floor",
            "accessibility",
            "resolved",
            "file"
        ],
        "properties": {
            "revision": { "type": "integer", "minimum": 0 },
            "previous_revision": { "type": "integer", "minimum": 0 },
            "applied": { "type": "boolean" },
            "changed": { "type": "boolean" },
            "dry_run": { "type": "boolean" },
            "force_instant": { "type": "boolean" },
            "has_blocking": { "type": "boolean" },
            "dirty_flags": dirty_flags_output_schema(),
            "diagnostics": { "type": "object" },
            "visibility_floor": visibility_floor_output_schema(),
            "accessibility": { "type": "object" },
            "resolved": { "type": "object" },
            "file": { "type": "object" }
        }
    })
}

fn theme_reset_output_schema() -> Value {
    json!({
        "type": "object",
        "required": [
            "revision",
            "previous_revision",
            "changed",
            "force_instant",
            "has_blocking",
            "dirty_flags",
            "diagnostics",
            "visibility_floor",
            "accessibility",
            "resolved",
            "file"
        ],
        "properties": {
            "revision": { "type": "integer", "minimum": 0 },
            "previous_revision": { "type": "integer", "minimum": 0 },
            "changed": { "type": "boolean" },
            "force_instant": { "type": "boolean" },
            "has_blocking": { "type": "boolean" },
            "dirty_flags": dirty_flags_output_schema(),
            "diagnostics": { "type": "object" },
            "visibility_floor": visibility_floor_output_schema(),
            "accessibility": { "type": "object" },
            "resolved": { "type": "object" },
            "file": { "type": "object" }
        }
    })
}

fn parse_strict_params<T>(capability: &str, params: Value) -> Result<T, CapabilityError>
where
    T: for<'de> Deserialize<'de>,
{
    let normalized = match params {
        Value::Null => Value::Object(Map::new()),
        Value::Object(map) => Value::Object(map),
        other => {
            return Err(CapabilityError::invalid_input_with_details(
                format!("{capability} params must be a JSON object"),
                json!({
                    "capability": capability,
                    "actual_type": json_type_name(&other),
                }),
            ));
        }
    };
    serde_json::from_value(normalized).map_err(|err| {
        CapabilityError::invalid_input_with_details(
            format!("invalid {capability} params: {err}"),
            json!({
                "capability": capability,
            }),
        )
    })
}

fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn resolve_expected_revision(
    param_expected: Option<u64>,
    ctx: &InvocationContext,
) -> Result<Option<ThemeRevision>, CapabilityError> {
    let ctx_expected = ctx.expected_revision();
    match (param_expected, ctx_expected) {
        (Some(p), Some(c)) if p != c => Err(CapabilityError::invalid_input_with_details(
            format!(
                "conflicting expected_revision between params ({p}) and invocation context ({c})"
            ),
            json!({
                "params_expected_revision": p,
                "context_expected_revision": c,
            }),
        )),
        (Some(p), _) => Ok(Some(ThemeRevision::new(p))),
        (None, Some(c)) => Ok(Some(ThemeRevision::new(c))),
        (None, None) => Ok(None),
    }
}

fn check_finite_opt(name: &str, value: Option<Option<f32>>) -> Result<(), CapabilityError> {
    if let Some(Some(v)) = value
        && !v.is_finite()
    {
        return Err(CapabilityError::invalid_input(format!(
            "field '{name}' must be a finite number"
        )));
    }
    Ok(())
}

fn check_finite_rgba(name: &str, rgba: [f32; 4]) -> Result<(), CapabilityError> {
    if rgba.iter().any(|c| !c.is_finite()) {
        return Err(CapabilityError::invalid_input(format!(
            "color '{name}' channels must be finite numbers"
        )));
    }
    Ok(())
}

fn validate_patch_floats(patch: &ThemePatchParams) -> Result<(), CapabilityError> {
    if let Some(intents) = &patch.intents
        && let Some(Some(accent)) = intents.accent_srgb
    {
        check_finite_rgba("intents.accent_srgb", accent)?;
    }
    if let Some(overlays) = &patch.overlays {
        check_finite_opt("overlays.blur_radius", overlays.blur_radius)?;
        check_finite_opt("overlays.saturation", overlays.saturation)?;
        check_finite_opt("overlays.surface_opacity", overlays.surface_opacity)?;
        check_finite_opt("overlays.panel_alpha_delta", overlays.panel_alpha_delta)?;
        check_finite_opt("overlays.luminosity_opacity", overlays.luminosity_opacity)?;
        check_finite_opt("overlays.noise_opacity", overlays.noise_opacity)?;
        check_finite_opt("overlays.border_opacity", overlays.border_opacity)?;
        check_finite_opt("overlays.border_width", overlays.border_width)?;
        check_finite_opt("overlays.shadow_scale", overlays.shadow_scale)?;
    }
    if let Some(metrics) = &patch.metrics {
        check_finite_opt("metrics.edge_inset", metrics.edge_inset)?;
        check_finite_opt("metrics.bar_pad", metrics.bar_pad)?;
        check_finite_opt("metrics.cluster_pad", metrics.cluster_pad)?;
        check_finite_opt("metrics.cluster_gap", metrics.cluster_gap)?;
        check_finite_opt("metrics.btn_gap", metrics.btn_gap)?;
        check_finite_opt("metrics.ctrl_h", metrics.ctrl_h)?;
        check_finite_opt("metrics.btn_px", metrics.btn_px)?;
        check_finite_opt("metrics.panel_w", metrics.panel_w)?;
        check_finite_opt("metrics.panel_pad", metrics.panel_pad)?;
        check_finite_opt("metrics.section_gap", metrics.section_gap)?;
        check_finite_opt("metrics.section_pad", metrics.section_pad)?;
        check_finite_opt("metrics.item_gap", metrics.item_gap)?;
        check_finite_opt("metrics.seg_h", metrics.seg_h)?;
        check_finite_opt("metrics.seg_pad", metrics.seg_pad)?;
        check_finite_opt("metrics.seg_gap", metrics.seg_gap)?;
        check_finite_opt("metrics.dock_w", metrics.dock_w)?;
        check_finite_opt("metrics.dock_py", metrics.dock_py)?;
        check_finite_opt("metrics.dock_px", metrics.dock_px)?;
    }
    if let Some(overrides) = &patch.palette_overrides {
        for (token, maybe_rgba) in overrides {
            if let Some(rgba) = maybe_rgba {
                check_finite_rgba(token, *rgba)?;
            }
        }
    }
    Ok(())
}

fn apply_meta_patch(meta: &mut ThemeMeta, patch: &ThemeMetaPatchInput) {
    if let Some(id) = &patch.id {
        meta.id = id.clone();
    }
    if let Some(name) = &patch.name {
        meta.name = name.clone();
    }
    if let Some(author) = &patch.author {
        meta.author = author.clone();
    }
    if let Some(description) = &patch.description {
        meta.description = description.clone();
    }
    if let Some(base_theme) = patch.base_theme {
        meta.base_theme = base_theme;
    }
}

fn apply_intents_patch(intents: &mut ThemeIntents, patch: &ThemeIntentsPatchInput) {
    if let Some(v) = patch.theme_kind {
        intents.theme_kind = v;
    }
    if let Some(v) = patch.tint_preset {
        intents.tint_preset = v;
    }
    if let Some(v) = patch.surface_style {
        intents.surface_style = v;
    }
    if let Some(v) = patch.spacing_preset {
        intents.spacing_preset = v;
    }
    if let Some(v) = patch.tab_active_style {
        intents.tab_active_style = v;
    }
    if let Some(v) = patch.accent_srgb {
        intents.accent_srgb = v;
    }
}

fn apply_overlays_patch(overlays: &mut ThemeOverlayPatch, patch: &ThemeOverlayPatchInput) {
    if let Some(v) = patch.tint_preset {
        overlays.tint_preset = v;
    }
    if let Some(v) = patch.surface_style {
        overlays.surface_style = v;
    }
    if let Some(v) = patch.blur_radius {
        overlays.blur_radius = v;
    }
    if let Some(v) = patch.saturation {
        overlays.saturation = v;
    }
    if let Some(v) = patch.surface_opacity {
        overlays.surface_opacity = v;
    }
    if let Some(v) = patch.panel_alpha_delta {
        overlays.panel_alpha_delta = v;
    }
    if let Some(v) = patch.luminosity_opacity {
        overlays.luminosity_opacity = v;
    }
    if let Some(v) = patch.noise_opacity {
        overlays.noise_opacity = v;
    }
    if let Some(v) = patch.border_opacity {
        overlays.border_opacity = v;
    }
    if let Some(v) = patch.border_width {
        overlays.border_width = v;
    }
    if let Some(v) = patch.shadow_scale {
        overlays.shadow_scale = v;
    }
    if let Some(v) = patch.tab_active_style {
        overlays.tab_active_style = v;
    }
}

fn apply_metrics_patch(metrics: &mut FloatingMetricsPatch, patch: &FloatingMetricsPatchInput) {
    if let Some(v) = patch.preset {
        metrics.preset = v;
    }
    if let Some(v) = patch.edge_inset {
        metrics.edge_inset = v;
    }
    if let Some(v) = patch.bar_pad {
        metrics.bar_pad = v;
    }
    if let Some(v) = patch.cluster_pad {
        metrics.cluster_pad = v;
    }
    if let Some(v) = patch.cluster_gap {
        metrics.cluster_gap = v;
    }
    if let Some(v) = patch.btn_gap {
        metrics.btn_gap = v;
    }
    if let Some(v) = patch.ctrl_h {
        metrics.ctrl_h = v;
    }
    if let Some(v) = patch.btn_px {
        metrics.btn_px = v;
    }
    if let Some(v) = patch.panel_w {
        metrics.panel_w = v;
    }
    if let Some(v) = patch.panel_pad {
        metrics.panel_pad = v;
    }
    if let Some(v) = patch.section_gap {
        metrics.section_gap = v;
    }
    if let Some(v) = patch.section_pad {
        metrics.section_pad = v;
    }
    if let Some(v) = patch.item_gap {
        metrics.item_gap = v;
    }
    if let Some(v) = patch.seg_h {
        metrics.seg_h = v;
    }
    if let Some(v) = patch.seg_pad {
        metrics.seg_pad = v;
    }
    if let Some(v) = patch.seg_gap {
        metrics.seg_gap = v;
    }
    if let Some(v) = patch.dock_w {
        metrics.dock_w = v;
    }
    if let Some(v) = patch.dock_py {
        metrics.dock_py = v;
    }
    if let Some(v) = patch.dock_px {
        metrics.dock_px = v;
    }
}

fn apply_patch_to_file(file: &mut ThemeFile, patch: &ThemePatchParams) {
    if let Some(meta_patch) = &patch.meta {
        apply_meta_patch(&mut file.meta, meta_patch);
    }
    if let Some(intents_patch) = &patch.intents {
        apply_intents_patch(&mut file.intents, intents_patch);
    }
    if let Some(overlays_patch) = &patch.overlays {
        apply_overlays_patch(&mut file.overlays, overlays_patch);
    }
    if let Some(metrics_patch) = &patch.metrics {
        apply_metrics_patch(&mut file.metrics, metrics_patch);
    }
    if patch.clear_palette_overrides {
        file.palette_overrides.clear();
    }
    if let Some(overrides) = &patch.palette_overrides {
        for (token, maybe_rgba) in overrides {
            match maybe_rgba {
                Some(rgba) => {
                    file.palette_overrides.insert(token.clone(), *rgba);
                }
                None => {
                    file.palette_overrides.remove(token);
                }
            }
        }
    }
}

fn build_get_response(snapshot: ThemeStoreSnapshot, include_diagnostics: bool) -> ThemeGetResponse {
    let visibility_floor = VisibilityFloorReport::from_resolved(&snapshot.resolved);
    ThemeGetResponse {
        revision: snapshot.revision.raw(),
        file: snapshot.file,
        resolved: ResolvedThemeSummary::from(&snapshot.resolved),
        accessibility: AccessibilityView::from(snapshot.resolve_context.a11y),
        visibility_floor,
        diagnostics: if include_diagnostics {
            Some(snapshot.diagnostics)
        } else {
            None
        },
    }
}

fn map_store_error(err: ThemeStoreError) -> CapabilityError {
    match err {
        ThemeStoreError::RevisionConflict { expected, current } => {
            CapabilityError::revision_conflict(
                format!(
                    "theme revision conflict: expected {}, current {}",
                    expected.raw(),
                    current.raw()
                ),
                Some(expected.raw()),
                Some(current.raw()),
            )
        }
        ThemeStoreError::LockPoisoned => CapabilityError::internal("theme store lock poisoned"),
        ThemeStoreError::File(file_err) => {
            CapabilityError::invalid_input(format!("theme file error: {file_err}"))
        }
        ThemeStoreError::Migration(mig_err) => {
            CapabilityError::invalid_input(format!("theme migration error: {mig_err}"))
        }
    }
}

fn serialize_response<T: Serialize>(value: T) -> CapabilityResult {
    serde_json::to_value(value).map_err(|err| {
        CapabilityError::internal(format!(
            "failed to serialize theme capability result: {err}"
        ))
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;
    use unbound_theme::corner::CornerContext;
    use unbound_theme::theme_file::ThemeResolveContext;
    use unbound_theme::validation::{
        ADR_0127_DARK_MIN_TRANSLUCENT_ALPHA, ADR_0127_LIGHT_MIN_TRANSLUCENT_ALPHA,
        AccessibilityContext, DIAG_L1_TEXT_CONTRAST, DIAG_L1_TRANSLUCENT_VISIBILITY,
        DIAG_L2_A11Y_DEGRADED,
    };
    use unbound_theme::{SurfaceStyle, ThemeKind};

    use super::*;
    use crate::capability::types::InvocationActor;

    fn agent_ctx(request_id: &str) -> InvocationContext {
        InvocationContext::new(InvocationActor::Agent, request_id)
    }

    #[test]
    fn registers_four_sync_mcp_capabilities_with_accurate_risk_and_strict_schemas() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let service = ThemeCapabilityService::new(store);
        let mut registry = CapabilityRegistry::new();
        service
            .register_into_registry(&mut registry)
            .expect("register theme capabilities");

        let expected = [
            (CAPABILITY_THEME_GET, CapabilityRisk::ReadOnly, "theme_get"),
            (
                CAPABILITY_THEME_PATCH,
                CapabilityRisk::Mutating,
                "theme_patch",
            ),
            (
                CAPABILITY_THEME_DIAGNOSTICS,
                CapabilityRisk::ReadOnly,
                "theme_diagnostics",
            ),
            (
                CAPABILITY_THEME_RESET,
                CapabilityRisk::Mutating,
                "theme_reset",
            ),
        ];

        assert_eq!(registry.by_namespace("theme").len(), 4);
        for (name, risk, mcp_name) in expected {
            let spec = registry.get(name).expect("spec registered");
            assert_eq!(spec.execution_mode, ExecutionMode::Sync);
            assert!(spec.exposure.mcp);
            assert_eq!(spec.risk, risk);
            assert_eq!(spec.mcp_tool_name(), mcp_name);
            assert_eq!(registry.resolve_mcp_tool_name(mcp_name), Some(name));
            assert_eq!(
                spec.input_schema.get("additionalProperties"),
                Some(&json!(false))
            );
            assert!(spec.output_schema.is_some());
        }
    }

    #[test]
    fn patch_updates_store_monotonically_tracks_force_instant_and_notifies_listener() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let recorded: Arc<Mutex<Vec<ThemeCapabilityMutationEvent>>> =
            Arc::new(Mutex::new(Vec::new()));
        let recorded_clone = Arc::clone(&recorded);
        let service = ThemeCapabilityService::new(store).with_listener(Arc::new(move |evt| {
            recorded_clone.lock().expect("lock").push(evt.clone());
        }));

        let initial = service
            .invoke(CAPABILITY_THEME_GET, &agent_ctx("get-0"), json!({}))
            .expect("initial get");
        assert_eq!(initial["revision"], 0);

        let patched = service
            .invoke(
                CAPABILITY_THEME_PATCH,
                &agent_ctx("patch-1"),
                json!({
                    "expected_revision": 0,
                    "force_instant": true,
                    "overlays": {
                        "blur_radius": 30.0,
                        "surface_opacity": 0.72
                    }
                }),
            )
            .expect("patch succeeds");
        assert_eq!(patched["applied"], true);
        assert_eq!(patched["changed"], true);
        assert_eq!(patched["dry_run"], false);
        assert_eq!(patched["force_instant"], true);
        assert_eq!(patched["previous_revision"], 0);
        assert_eq!(patched["revision"], 1);
        assert_eq!(patched["dirty_flags"]["visual_uniform"], true);
        assert_eq!(patched["dirty_flags"]["layout_metrics"], false);

        let after = service
            .invoke(CAPABILITY_THEME_GET, &agent_ctx("get-1"), json!({}))
            .expect("after get");
        assert_eq!(after["revision"], 1);
        assert_eq!(after["file"]["overlays"]["blur_radius"], 30.0);

        let events = recorded.lock().expect("lock");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].capability, CAPABILITY_THEME_PATCH);
        assert_eq!(events[0].revision, 1);
        assert!(events[0].force_instant);
    }

    #[test]
    fn patch_rejects_stale_expected_revision_with_revision_conflict_32009() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let service = ThemeCapabilityService::new(store);

        service
            .invoke(
                CAPABILITY_THEME_PATCH,
                &agent_ctx("patch-ok"),
                json!({
                    "expected_revision": 0,
                    "overlays": { "blur_radius": 28.0 }
                }),
            )
            .expect("first patch succeeds");

        let err_from_param = service
            .invoke(
                CAPABILITY_THEME_PATCH,
                &agent_ctx("patch-stale-param"),
                json!({
                    "expected_revision": 0,
                    "overlays": { "blur_radius": 20.0 }
                }),
            )
            .expect_err("stale revision must fail");
        assert_eq!(err_from_param.json_rpc_code(), -32009);
        assert!(matches!(
            err_from_param,
            CapabilityError::RevisionConflict {
                expected: Some(0),
                actual: Some(1),
                ..
            }
        ));

        let err_from_ctx = service
            .invoke(
                CAPABILITY_THEME_PATCH,
                &agent_ctx("patch-stale-ctx").with_expected_revision(0),
                json!({
                    "overlays": { "blur_radius": 20.0 }
                }),
            )
            .expect_err("stale context revision must fail");
        assert_eq!(err_from_ctx.json_rpc_code(), -32009);

        let err_mismatch = service
            .invoke(
                CAPABILITY_THEME_PATCH,
                &agent_ctx("patch-mismatch").with_expected_revision(1),
                json!({
                    "expected_revision": 0,
                    "overlays": { "blur_radius": 20.0 }
                }),
            )
            .expect_err("mismatched expected_revision sources must fail");
        assert_eq!(err_mismatch.json_rpc_code(), -32602);
    }

    #[test]
    fn patch_dry_run_previews_diagnostics_and_dirty_flags_without_mutating_state() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let notified: Arc<Mutex<usize>> = Arc::new(Mutex::new(0));
        let notified_clone = Arc::clone(&notified);
        let service = ThemeCapabilityService::new(store).with_listener(Arc::new(move |_| {
            *notified_clone.lock().expect("lock") += 1;
        }));

        let preview = service
            .invoke(
                CAPABILITY_THEME_PATCH,
                &agent_ctx("patch-dry"),
                json!({
                    "expected_revision": 0,
                    "dry_run": true,
                    "overlays": {
                        "blur_radius": 36.0,
                        "surface_opacity": 0.20
                    }
                }),
            )
            .expect("dry run succeeds");
        assert_eq!(preview["applied"], false);
        assert_eq!(preview["dry_run"], true);
        assert_eq!(preview["revision"], 0);
        assert_eq!(preview["previous_revision"], 0);
        assert_eq!(preview["dirty_flags"]["visual_uniform"], true);
        assert_eq!(preview["visibility_floor"]["compliant"], false);

        let current = service
            .invoke(CAPABILITY_THEME_GET, &agent_ctx("get-after-dry"), json!({}))
            .expect("get after dry run");
        assert_eq!(current["revision"], 0);
        assert!(current["file"]["overlays"].is_null());
        assert_eq!(*notified.lock().expect("lock"), 0);
    }

    #[test]
    fn diagnostics_and_patch_enforce_adr_0127_visibility_floors_for_light_and_dark() {
        let light_store = ThemeStore::safe_default(ThemeKind::Light);
        let light_service = ThemeCapabilityService::new(light_store);
        let light_patch = light_service
            .invoke(
                CAPABILITY_THEME_PATCH,
                &agent_ctx("light-floor"),
                json!({
                    "expected_revision": 0,
                    "overlays": {
                        "surface_style": "Acrylic",
                        "surface_opacity": 0.35
                    },
                    "palette_overrides": {
                        "TEXT_PRIMARY": [0.95, 0.95, 0.95, 1.0]
                    }
                }),
            )
            .expect("light patch returns diagnostics");

        assert_eq!(
            light_patch["visibility_floor"]["light_min_alpha"]
                .as_f64()
                .expect("f64") as f32,
            ADR_0127_LIGHT_MIN_TRANSLUCENT_ALPHA
        );
        assert_eq!(
            light_patch["visibility_floor"]["dark_min_alpha"]
                .as_f64()
                .expect("f64") as f32,
            ADR_0127_DARK_MIN_TRANSLUCENT_ALPHA
        );
        assert_eq!(
            light_patch["visibility_floor"]["active_min_alpha"]
                .as_f64()
                .expect("f64") as f32,
            ADR_0127_LIGHT_MIN_TRANSLUCENT_ALPHA
        );
        assert_eq!(light_patch["visibility_floor"]["compliant"], false);
        assert_eq!(light_patch["has_blocking"], true);

        let diag_codes: Vec<&str> = light_patch["diagnostics"]["items"]
            .as_array()
            .expect("items array")
            .iter()
            .filter_map(|item| item.get("code").and_then(Value::as_str))
            .collect();
        assert!(diag_codes.contains(&DIAG_L1_TRANSLUCENT_VISIBILITY));
        assert!(diag_codes.contains(&DIAG_L1_TEXT_CONTRAST));

        let light_diag = light_service
            .invoke(
                CAPABILITY_THEME_DIAGNOSTICS,
                &agent_ctx("light-diag"),
                json!({}),
            )
            .expect("diagnostics call");
        assert_eq!(light_diag["has_blocking"], true);
        assert_eq!(light_diag["visibility_floor"]["compliant"], false);

        let dark_store = ThemeStore::safe_default(ThemeKind::Dark);
        let dark_service = ThemeCapabilityService::new(dark_store);
        let dark_patch = dark_service
            .invoke(
                CAPABILITY_THEME_PATCH,
                &agent_ctx("dark-floor"),
                json!({
                    "expected_revision": 0,
                    "overlays": {
                        "surface_style": "Acrylic",
                        "surface_opacity": 0.25
                    }
                }),
            )
            .expect("dark patch returns diagnostics");
        assert_eq!(
            dark_patch["visibility_floor"]["active_min_alpha"]
                .as_f64()
                .expect("f64") as f32,
            ADR_0127_DARK_MIN_TRANSLUCENT_ALPHA
        );
        assert_eq!(dark_patch["visibility_floor"]["compliant"], false);
        let dark_codes: Vec<&str> = dark_patch["diagnostics"]["items"]
            .as_array()
            .expect("items array")
            .iter()
            .filter_map(|item| item.get("code").and_then(Value::as_str))
            .collect();
        assert!(dark_codes.contains(&DIAG_L1_TRANSLUCENT_VISIBILITY));
    }

    #[test]
    fn reset_restores_safe_baseline_increments_revision_and_preserves_l2_a11y_invariants() {
        let hc_store = ThemeStore::safe_default(ThemeKind::HighContrast);
        let hc_service = ThemeCapabilityService::new(hc_store);

        let patched = hc_service
            .invoke(
                CAPABILITY_THEME_PATCH,
                &agent_ctx("hc-patch"),
                json!({
                    "expected_revision": 0,
                    "overlays": {
                        "surface_style": "Acrylic",
                        "blur_radius": 40.0,
                        "surface_opacity": 0.30
                    }
                }),
            )
            .expect("hc patch");
        assert_eq!(patched["revision"], 1);
        assert_eq!(patched["resolved"]["surface"]["effective_style"], "Solid");
        assert_eq!(patched["resolved"]["surface"]["blur_radius"], 0.0);
        assert_eq!(patched["resolved"]["surface"]["tint_srgb"][3], 1.0);
        assert_eq!(patched["accessibility"]["l2_hard_degraded"], true);

        let reset = hc_service
            .invoke(
                CAPABILITY_THEME_RESET,
                &agent_ctx("hc-reset"),
                json!({
                    "expected_revision": 1,
                    "force_instant": true
                }),
            )
            .expect("hc reset");
        assert_eq!(reset["previous_revision"], 1);
        assert_eq!(reset["revision"], 2);
        assert_eq!(reset["force_instant"], true);
        assert_eq!(reset["resolved"]["surface"]["effective_style"], "Solid");
        assert_eq!(reset["resolved"]["surface"]["blur_radius"], 0.0);
        assert_eq!(reset["resolved"]["surface"]["tint_srgb"][3], 1.0);
        assert_eq!(reset["accessibility"]["l2_hard_degraded"], true);
        assert!(reset["file"]["overlays"].is_null());

        let reset_codes: Vec<&str> = reset["diagnostics"]["items"]
            .as_array()
            .expect("items array")
            .iter()
            .filter_map(|item| item.get("code").and_then(Value::as_str))
            .collect();
        assert!(reset_codes.contains(&DIAG_L2_A11Y_DEGRADED));

        let opaque_store = ThemeStore::safe_default(ThemeKind::Dark);
        opaque_store
            .set_resolve_context(ThemeResolveContext::new(
                AccessibilityContext::new(ThemeKind::Dark, false),
                CornerContext::default(),
                1.0,
            ))
            .expect("set non-transparent a11y context");
        let opaque_service = ThemeCapabilityService::new(opaque_store);
        let opaque_reset = opaque_service
            .invoke(
                CAPABILITY_THEME_RESET,
                &agent_ctx("opaque-reset"),
                json!({}),
            )
            .expect("opaque reset");
        assert_eq!(
            opaque_reset["resolved"]["surface"]["effective_style"],
            "Solid"
        );
        assert_eq!(opaque_reset["resolved"]["surface"]["blur_radius"], 0.0);
        assert_eq!(opaque_reset["resolved"]["surface"]["tint_srgb"][3], 1.0);
        assert_eq!(
            opaque_reset["accessibility"]["system_transparency_enabled"],
            false
        );
        assert_eq!(opaque_reset["accessibility"]["l2_hard_degraded"], true);
        assert_eq!(
            opaque_reset["resolved"]["surface"]["effective_style"],
            serde_json::to_value(SurfaceStyle::Solid).expect("solid json")
        );
    }

    #[test]
    fn strict_input_validation_rejects_unknown_fields_and_non_objects() {
        let store = ThemeStore::safe_default(ThemeKind::Dark);
        let service = ThemeCapabilityService::new(store);

        let unknown_err = service
            .invoke(
                CAPABILITY_THEME_PATCH,
                &agent_ctx("bad-field"),
                json!({ "unknown_key": 123 }),
            )
            .expect_err("unknown field must be rejected");
        assert_eq!(unknown_err.json_rpc_code(), -32602);

        let array_err = service
            .invoke(CAPABILITY_THEME_GET, &agent_ctx("bad-type"), json!([1, 2]))
            .expect_err("array params must be rejected");
        assert_eq!(array_err.json_rpc_code(), -32602);

        let diag_unknown_err = service
            .invoke(
                CAPABILITY_THEME_DIAGNOSTICS,
                &agent_ctx("bad-diag"),
                json!({ "extra": true }),
            )
            .expect_err("unknown field on theme.diagnostics must be rejected");
        assert_eq!(diag_unknown_err.json_rpc_code(), -32602);
    }
}
