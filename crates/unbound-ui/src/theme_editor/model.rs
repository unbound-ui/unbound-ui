use std::time::Instant;

use unbound_app::theme_editor_window::{
    ThemeEditorBridge, ThemeEditorHostEnv, ThemeEditorHostUpdate,
};
use unbound_i18n::Locale;
use unbound_theme::{
    DiagnosticSeverity, FLOATING_BLUR_MAX, FLOATING_BLUR_MIN, FLOATING_BORDER_OPACITY_MAX,
    FLOATING_BORDER_OPACITY_MIN, FLOATING_BORDER_WIDTH_MAX, FLOATING_BORDER_WIDTH_MIN,
    FLOATING_LUMINOSITY_OPACITY_MAX, FLOATING_LUMINOSITY_OPACITY_MIN, FLOATING_MAX_CTRL_HEIGHT,
    FLOATING_MAX_SPACING, FLOATING_MIN_CTRL_HEIGHT, FLOATING_NOISE_OPACITY_MAX,
    FLOATING_NOISE_OPACITY_MIN, FLOATING_PANEL_ALPHA_MAX, FLOATING_SATURATION_MAX,
    FLOATING_SATURATION_MIN, FLOATING_SURFACE_OPACITY_MAX, FLOATING_SURFACE_OPACITY_MIN,
    FloatingMetrics, FloatingSpacingPreset, FloatingSurfaceRecipe, FloatingTintPreset,
    SurfaceStyle, TabActiveStyle, ThemeDiagnostics, ThemeDirtyFlags, ThemeEditorSession, ThemeFile,
    ThemeImportError, ThemeKind, ThemeSafeFix, ThemeSet,
};

use crate::theme_editor::i18n::{
    ThemeEditorStrings, host_theme_label_for_locale, preset_label_for_locale,
    section_title_for_locale, spacing_preset_label_for_locale, surface_style_label_for_locale,
    tab_active_style_label_for_locale,
};

pub const SLIDER_SURFACE_OPACITY_MIN: f32 = FLOATING_SURFACE_OPACITY_MIN;
pub const SLIDER_SURFACE_OPACITY_MAX: f32 = FLOATING_SURFACE_OPACITY_MAX;
pub const SLIDER_BLUR_RADIUS_MIN: f32 = FLOATING_BLUR_MIN;
pub const SLIDER_BLUR_RADIUS_MAX: f32 = FLOATING_BLUR_MAX;
pub const SLIDER_SATURATION_MIN: f32 = FLOATING_SATURATION_MIN;
pub const SLIDER_SATURATION_MAX: f32 = FLOATING_SATURATION_MAX;
pub const SLIDER_PANEL_ALPHA_DELTA_MIN: f32 = 0.0;
pub const SLIDER_LUMINOSITY_OPACITY_MIN: f32 = FLOATING_LUMINOSITY_OPACITY_MIN;
pub const SLIDER_LUMINOSITY_OPACITY_MAX: f32 = FLOATING_LUMINOSITY_OPACITY_MAX;
pub const SLIDER_NOISE_OPACITY_MIN: f32 = FLOATING_NOISE_OPACITY_MIN;
pub const SLIDER_NOISE_OPACITY_MAX: f32 = FLOATING_NOISE_OPACITY_MAX;
pub const SLIDER_BORDER_OPACITY_MIN: f32 = FLOATING_BORDER_OPACITY_MIN;
pub const SLIDER_BORDER_OPACITY_MAX: f32 = FLOATING_BORDER_OPACITY_MAX;
pub const SLIDER_BORDER_WIDTH_MIN: f32 = FLOATING_BORDER_WIDTH_MIN;
pub const SLIDER_BORDER_WIDTH_MAX: f32 = FLOATING_BORDER_WIDTH_MAX;
pub const SLIDER_SHADOW_SCALE_MIN: f32 = 0.0;
pub const SLIDER_SHADOW_SCALE_MAX: f32 = 2.0;
pub const SLIDER_SPACING_MIN: f32 = 0.0;
pub const SLIDER_SPACING_MAX: f32 = FLOATING_MAX_SPACING;
pub const SLIDER_CTRL_HEIGHT_MIN: f32 = FLOATING_MIN_CTRL_HEIGHT;
pub const SLIDER_CTRL_HEIGHT_MAX: f32 = FLOATING_MAX_CTRL_HEIGHT;

#[must_use]
pub fn panel_alpha_delta_max_for_opacity(surface_opacity: f32) -> f32 {
    let clamped_opacity = clamp_slider_value(
        surface_opacity,
        SLIDER_SURFACE_OPACITY_MIN,
        SLIDER_SURFACE_OPACITY_MAX,
    );
    (FLOATING_PANEL_ALPHA_MAX - clamped_opacity).max(0.0)
}

#[must_use]
fn clamp_slider_value(value: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        min
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeEditorSection {
    SurfaceAndOpacity,
    BorderAndShadow,
    CornerAndMetrics,
    TabActiveStyle,
    ImportExportShare,
}

impl ThemeEditorSection {
    pub const ALL: [Self; 5] = [
        Self::SurfaceAndOpacity,
        Self::BorderAndShadow,
        Self::CornerAndMetrics,
        Self::TabActiveStyle,
        Self::ImportExportShare,
    ];

    #[must_use]
    pub const fn title_for_locale(self, locale: Locale) -> &'static str {
        section_title_for_locale(locale, self)
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        self.title_for_locale(Locale::ZhCn)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeEditorNoticeTone {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeEditorNotice {
    pub tone: ThemeEditorNoticeTone,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ThemeEditorAction {
    SelectPreset(FloatingTintPreset),
    Undo,
    Redo,
    ToggleKeepHostActivePreview,
    ToggleDiagnosticsDrawer,
    ApplySafeFix { code: String, path: String },
    ApplyAllSafeFixes,
    SetSurfaceStyle(SurfaceStyle),
    SetSurfaceOpacity(f32),
    SetBlurRadius(f32),
    SetSaturation(f32),
    SetPanelAlphaDelta(f32),
    SetLuminosityOpacity(f32),
    SetNoiseOpacity(f32),
    SetBorderOpacity(f32),
    SetBorderWidth(f32),
    SetShadowScale(f32),
    SetSpacingPreset(FloatingSpacingPreset),
    SetEdgeInset(f32),
    SetBarPad(f32),
    SetCtrlHeight(f32),
    SetPanelPad(f32),
    SetSectionGap(f32),
    SetTabActiveStyle(TabActiveStyle),
    ExportJson,
    CopyShareJson,
    ImportJsonFromBuffer,
    UpdateJsonBuffer(String),
    ResetToSafeDefault,
    Discard,
    Apply,
    RequestClose,
    ConfirmApplyAndClose,
    ConfirmDiscardAndClose,
    CancelClose,
    MinimizeWindow,
    StartWindowDrag,
}

impl ThemeEditorAction {
    #[must_use]
    pub const fn is_slider(&self) -> bool {
        matches!(
            self,
            Self::SetSurfaceOpacity(_)
                | Self::SetBlurRadius(_)
                | Self::SetSaturation(_)
                | Self::SetPanelAlphaDelta(_)
                | Self::SetLuminosityOpacity(_)
                | Self::SetNoiseOpacity(_)
                | Self::SetBorderOpacity(_)
                | Self::SetBorderWidth(_)
                | Self::SetShadowScale(_)
                | Self::SetEdgeInset(_)
                | Self::SetBarPad(_)
                | Self::SetCtrlHeight(_)
                | Self::SetPanelPad(_)
                | Self::SetSectionGap(_)
        )
    }
}

#[must_use]
pub const fn host_theme_label(kind: ThemeKind) -> &'static str {
    host_theme_label_for_locale(Locale::ZhCn, kind)
}

#[must_use]
pub const fn preset_label(preset: FloatingTintPreset) -> &'static str {
    preset_label_for_locale(Locale::ZhCn, preset)
}

#[must_use]
pub const fn surface_style_label(style: SurfaceStyle) -> &'static str {
    surface_style_label_for_locale(Locale::ZhCn, style)
}

#[must_use]
pub const fn spacing_preset_label(preset: FloatingSpacingPreset) -> &'static str {
    spacing_preset_label_for_locale(Locale::ZhCn, preset)
}

#[must_use]
pub const fn tab_active_style_label(style: TabActiveStyle) -> &'static str {
    tab_active_style_label_for_locale(Locale::ZhCn, style)
}

pub struct ThemeEditorController {
    bridge: ThemeEditorBridge,
    session: ThemeEditorSession,
    host_env: ThemeEditorHostEnv,
    host_env_generation: u64,
    diagnostics_drawer_open: bool,
    close_confirm_open: bool,
    json_buffer: String,
    notice: Option<ThemeEditorNotice>,
    clock_origin: Instant,
}

impl ThemeEditorController {
    #[must_use]
    pub fn new(bridge: ThemeEditorBridge) -> Self {
        let host_env = bridge.host_env();
        let host_env_generation = bridge.host_env_generation();
        let initial_file = bridge.initial_file();
        let session = ThemeEditorSession::new(
            initial_file,
            ThemeSet::default_set(),
            host_env.resolve_context(),
        );
        let json_buffer = session.export_draft_json().unwrap_or_default();
        Self {
            bridge,
            session,
            host_env,
            host_env_generation,
            diagnostics_drawer_open: false,
            close_confirm_open: false,
            json_buffer,
            notice: None,
            clock_origin: Instant::now(),
        }
    }

    pub fn sync_from_bridge(&mut self) -> bool {
        let generation = self.bridge.host_env_generation();
        if generation == self.host_env_generation {
            return false;
        }
        let next_env = self.bridge.host_env();
        self.host_env_generation = generation;
        if self.host_env == next_env {
            return false;
        }
        self.host_env = next_env;
        let _ = self
            .session
            .update_resolve_context(self.host_env.resolve_context());
        true
    }

    #[must_use]
    pub const fn host_env(&self) -> &ThemeEditorHostEnv {
        &self.host_env
    }

    #[must_use]
    pub const fn locale(&self) -> Locale {
        self.host_env.locale
    }

    #[must_use]
    pub const fn strings(&self) -> ThemeEditorStrings {
        ThemeEditorStrings::for_locale(self.host_env.locale)
    }

    #[must_use]
    pub fn draft(&self) -> &ThemeFile {
        self.session.draft()
    }

    #[must_use]
    pub fn clamped_recipe(&self) -> FloatingSurfaceRecipe {
        self.session.resolved_draft().clamped_recipe
    }

    #[must_use]
    pub fn resolved_metrics(&self) -> FloatingMetrics {
        self.session.resolved_draft().metrics
    }

    #[must_use]
    pub fn current_preset(&self) -> FloatingTintPreset {
        self.session
            .draft()
            .overlays
            .tint_preset
            .or(self.session.draft().intents.tint_preset)
            .unwrap_or(self.session.resolved_draft().tint_preset)
    }

    #[must_use]
    pub fn current_surface_style(&self) -> SurfaceStyle {
        self.session
            .draft()
            .overlays
            .surface_style
            .or(self.session.draft().intents.surface_style)
            .unwrap_or(self.session.resolved_draft().requested_style)
    }

    #[must_use]
    pub fn current_spacing_preset(&self) -> FloatingSpacingPreset {
        self.session
            .draft()
            .metrics
            .preset
            .or(self.session.draft().intents.spacing_preset)
            .unwrap_or(FloatingSpacingPreset::Standard)
    }

    #[must_use]
    pub fn current_tab_active_style(&self) -> TabActiveStyle {
        self.session
            .draft()
            .overlays
            .tab_active_style
            .or(self.session.draft().intents.tab_active_style)
            .unwrap_or(
                self.session
                    .resolved_draft()
                    .clamped_recipe
                    .tab_active_style,
            )
    }

    #[must_use]
    pub fn has_uncommitted_changes(&self) -> bool {
        self.session.has_uncommitted_changes()
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.session.can_undo()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.session.can_redo()
    }

    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.session.undo_len()
    }

    #[must_use]
    pub fn redo_len(&self) -> usize {
        self.session.redo_len()
    }

    #[must_use]
    pub const fn has_active_continuous_edit(&self) -> bool {
        self.session.has_active_continuous_edit()
    }

    #[must_use]
    pub fn panel_alpha_delta_max(&self) -> f32 {
        panel_alpha_delta_max_for_opacity(self.clamped_recipe().surface_opacity)
    }

    #[must_use]
    pub fn diagnostics(&self) -> &ThemeDiagnostics {
        self.session.diagnostics()
    }

    pub fn commit_continuous_edit(&mut self) -> bool {
        if !self.session.has_active_continuous_edit() {
            return false;
        }
        self.session.commit_continuous_edit();
        true
    }

    #[must_use]
    pub fn keep_host_active_preview(&self) -> bool {
        self.bridge.keep_host_active_preview()
    }

    #[must_use]
    pub const fn diagnostics_drawer_open(&self) -> bool {
        self.diagnostics_drawer_open
    }

    #[must_use]
    pub const fn close_confirm_open(&self) -> bool {
        self.close_confirm_open
    }

    #[must_use]
    pub fn json_buffer(&self) -> &str {
        &self.json_buffer
    }

    #[must_use]
    pub fn notice(&self) -> Option<&ThemeEditorNotice> {
        self.notice.as_ref()
    }

    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.session
            .diagnostics()
            .items
            .iter()
            .filter(|d| {
                matches!(
                    d.severity,
                    DiagnosticSeverity::Warning | DiagnosticSeverity::Error
                )
            })
            .count()
    }

    #[must_use]
    pub fn safe_fixes(&self) -> Vec<ThemeSafeFix> {
        self.session.available_safe_fixes()
    }

    fn set_notice(&mut self, tone: ThemeEditorNoticeTone, message: String) {
        self.notice = Some(ThemeEditorNotice { tone, message });
    }

    fn publish_draft(&mut self, dirty_flags: ThemeDirtyFlags, committed_file: Option<ThemeFile>) {
        let resolved = self.session.resolved_draft().clone();
        self.bridge.publish_host_update(ThemeEditorHostUpdate {
            resolved,
            dirty_flags,
            committed_file,
        });
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.clock_origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn edit_slider_coalesced(
        &mut self,
        coalesce_key: &'static str,
        now_ms: u64,
        edit: impl FnOnce(&mut ThemeFile),
    ) -> bool {
        let outcome = self
            .session
            .edit_draft_coalesced(coalesce_key, now_ms, edit);
        if outcome.changed {
            self.publish_draft(outcome.dirty_flags, None);
        }
        outcome.changed
    }

    pub fn handle_action(&mut self, action: ThemeEditorAction) -> bool {
        let now_ms = self.now_ms();
        self.handle_action_at(action, now_ms)
    }

    pub fn handle_action_at(&mut self, action: ThemeEditorAction, now_ms: u64) -> bool {
        if !action.is_slider()
            && !matches!(
                action,
                ThemeEditorAction::MinimizeWindow | ThemeEditorAction::StartWindowDrag
            )
        {
            self.session.commit_continuous_edit();
        }
        match action {
            ThemeEditorAction::SelectPreset(preset) => {
                let outcome = self.session.reset_to_preset(preset);
                self.publish_draft(outcome.dirty_flags, None);
                let strings = self.strings();
                self.set_notice(
                    ThemeEditorNoticeTone::Info,
                    strings.notice_preset_switched(preset),
                );
                true
            }
            ThemeEditorAction::Undo => {
                if !self.session.can_undo() {
                    return false;
                }
                let outcome = self.session.undo();
                self.publish_draft(outcome.dirty_flags, None);
                true
            }
            ThemeEditorAction::Redo => {
                if !self.session.can_redo() {
                    return false;
                }
                let outcome = self.session.redo();
                self.publish_draft(outcome.dirty_flags, None);
                true
            }
            ThemeEditorAction::ToggleKeepHostActivePreview => {
                let next = !self.bridge.keep_host_active_preview();
                self.bridge.set_keep_host_active_preview(next);
                true
            }
            ThemeEditorAction::ToggleDiagnosticsDrawer => {
                self.diagnostics_drawer_open = !self.diagnostics_drawer_open;
                true
            }
            ThemeEditorAction::ApplySafeFix { code, path } => {
                let outcome = self.session.apply_safe_fix(&code, &path);
                if outcome.changed {
                    self.publish_draft(outcome.dirty_flags, None);
                    let strings = self.strings();
                    self.set_notice(
                        ThemeEditorNoticeTone::Success,
                        strings.notice_safe_fix_applied.to_owned(),
                    );
                }
                outcome.changed
            }
            ThemeEditorAction::ApplyAllSafeFixes => {
                let outcome = self.session.apply_all_safe_fixes();
                if outcome.changed {
                    self.publish_draft(outcome.dirty_flags, None);
                    let strings = self.strings();
                    self.set_notice(
                        ThemeEditorNoticeTone::Success,
                        strings.notice_all_safe_fixes_applied.to_owned(),
                    );
                }
                outcome.changed
            }
            ThemeEditorAction::SetSurfaceStyle(style) => {
                let outcome = self.session.edit_draft(|f| {
                    f.intents.surface_style = Some(style);
                    f.overlays.surface_style = Some(style);
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetSurfaceOpacity(value) => {
                let clamped = clamp_slider_value(
                    value,
                    SLIDER_SURFACE_OPACITY_MIN,
                    SLIDER_SURFACE_OPACITY_MAX,
                );
                let max_delta = panel_alpha_delta_max_for_opacity(clamped);
                let current_delta = self.clamped_recipe().panel_alpha_delta;
                self.edit_slider_coalesced("overlays.surface_opacity", now_ms, |f| {
                    f.overlays.surface_opacity = Some(clamped);
                    if f.overlays.panel_alpha_delta.unwrap_or(current_delta) > max_delta {
                        f.overlays.panel_alpha_delta = Some(max_delta);
                    }
                })
            }
            ThemeEditorAction::SetBlurRadius(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_BLUR_RADIUS_MIN, SLIDER_BLUR_RADIUS_MAX);
                self.edit_slider_coalesced("overlays.blur_radius", now_ms, |f| {
                    f.overlays.blur_radius = Some(clamped);
                })
            }
            ThemeEditorAction::SetSaturation(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_SATURATION_MIN, SLIDER_SATURATION_MAX);
                self.edit_slider_coalesced("overlays.saturation", now_ms, |f| {
                    f.overlays.saturation = Some(clamped);
                })
            }
            ThemeEditorAction::SetPanelAlphaDelta(value) => {
                let max_delta = self.panel_alpha_delta_max();
                let clamped = clamp_slider_value(value, SLIDER_PANEL_ALPHA_DELTA_MIN, max_delta);
                self.edit_slider_coalesced("overlays.panel_alpha_delta", now_ms, |f| {
                    f.overlays.panel_alpha_delta = Some(clamped);
                })
            }
            ThemeEditorAction::SetLuminosityOpacity(value) => {
                let clamped = clamp_slider_value(
                    value,
                    SLIDER_LUMINOSITY_OPACITY_MIN,
                    SLIDER_LUMINOSITY_OPACITY_MAX,
                );
                self.edit_slider_coalesced("overlays.luminosity_opacity", now_ms, |f| {
                    f.overlays.luminosity_opacity = Some(clamped);
                })
            }
            ThemeEditorAction::SetNoiseOpacity(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_NOISE_OPACITY_MIN, SLIDER_NOISE_OPACITY_MAX);
                self.edit_slider_coalesced("overlays.noise_opacity", now_ms, |f| {
                    f.overlays.noise_opacity = Some(clamped);
                })
            }
            ThemeEditorAction::SetBorderOpacity(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_BORDER_OPACITY_MIN, SLIDER_BORDER_OPACITY_MAX);
                self.edit_slider_coalesced("overlays.border_opacity", now_ms, |f| {
                    f.overlays.border_opacity = Some(clamped);
                })
            }
            ThemeEditorAction::SetBorderWidth(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_BORDER_WIDTH_MIN, SLIDER_BORDER_WIDTH_MAX);
                self.edit_slider_coalesced("overlays.border_width", now_ms, |f| {
                    f.overlays.border_width = Some(clamped);
                })
            }
            ThemeEditorAction::SetShadowScale(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_SHADOW_SCALE_MIN, SLIDER_SHADOW_SCALE_MAX);
                self.edit_slider_coalesced("overlays.shadow_scale", now_ms, |f| {
                    f.overlays.shadow_scale = Some(clamped);
                })
            }
            ThemeEditorAction::SetSpacingPreset(preset) => {
                let outcome = self.session.edit_draft(|f| {
                    f.intents.spacing_preset = Some(preset);
                    f.metrics.preset = Some(preset);
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetEdgeInset(value) => {
                let clamped = clamp_slider_value(value, SLIDER_SPACING_MIN, SLIDER_SPACING_MAX);
                self.edit_slider_coalesced("metrics.edge_inset", now_ms, |f| {
                    f.metrics.edge_inset = Some(clamped);
                })
            }
            ThemeEditorAction::SetBarPad(value) => {
                let clamped = clamp_slider_value(value, SLIDER_SPACING_MIN, SLIDER_SPACING_MAX);
                self.edit_slider_coalesced("metrics.bar_pad", now_ms, |f| {
                    f.metrics.bar_pad = Some(clamped);
                })
            }
            ThemeEditorAction::SetCtrlHeight(value) => {
                let clamped =
                    clamp_slider_value(value, SLIDER_CTRL_HEIGHT_MIN, SLIDER_CTRL_HEIGHT_MAX);
                self.edit_slider_coalesced("metrics.ctrl_h", now_ms, |f| {
                    f.metrics.ctrl_h = Some(clamped);
                })
            }
            ThemeEditorAction::SetPanelPad(value) => {
                let clamped = clamp_slider_value(value, SLIDER_SPACING_MIN, SLIDER_SPACING_MAX);
                self.edit_slider_coalesced("metrics.panel_pad", now_ms, |f| {
                    f.metrics.panel_pad = Some(clamped);
                })
            }
            ThemeEditorAction::SetSectionGap(value) => {
                let clamped = clamp_slider_value(value, SLIDER_SPACING_MIN, SLIDER_SPACING_MAX);
                self.edit_slider_coalesced("metrics.section_gap", now_ms, |f| {
                    f.metrics.section_gap = Some(clamped);
                })
            }
            ThemeEditorAction::SetTabActiveStyle(style) => {
                let outcome = self.session.edit_draft(|f| {
                    f.intents.tab_active_style = Some(style);
                    f.overlays.tab_active_style = Some(style);
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::ExportJson => {
                let strings = self.strings();
                match self.session.export_draft_json() {
                    Ok(json) => {
                        self.json_buffer = json;
                        self.set_notice(
                            ThemeEditorNoticeTone::Success,
                            strings.notice_exported.to_owned(),
                        );
                        true
                    }
                    Err(err) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Error,
                            strings.notice_export_failed(&err.to_string()),
                        );
                        true
                    }
                }
            }
            ThemeEditorAction::CopyShareJson => {
                let strings = self.strings();
                match self.session.export_draft_json() {
                    Ok(json) => {
                        self.json_buffer = json;
                        self.set_notice(
                            ThemeEditorNoticeTone::Success,
                            strings.notice_share_ready.to_owned(),
                        );
                        true
                    }
                    Err(err) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Error,
                            strings.notice_share_failed(&err.to_string()),
                        );
                        true
                    }
                }
            }
            ThemeEditorAction::ImportJsonFromBuffer => {
                let buf = self.json_buffer.clone();
                self.import_json(&buf)
            }
            ThemeEditorAction::UpdateJsonBuffer(text) => {
                if self.json_buffer == text {
                    return false;
                }
                self.json_buffer = text;
                true
            }
            ThemeEditorAction::ResetToSafeDefault => {
                let outcome = self.session.reset_to_safe_default();
                self.publish_draft(outcome.dirty_flags, None);
                let strings = self.strings();
                self.set_notice(
                    ThemeEditorNoticeTone::Info,
                    strings.notice_reset_default.to_owned(),
                );
                true
            }
            ThemeEditorAction::Discard => {
                let outcome = self.session.discard();
                self.publish_draft(outcome.dirty_flags, None);
                self.close_confirm_open = false;
                let strings = self.strings();
                self.set_notice(
                    ThemeEditorNoticeTone::Info,
                    strings.notice_discarded.to_owned(),
                );
                true
            }
            ThemeEditorAction::Apply => {
                let commit = self.session.apply();
                self.publish_draft(ThemeDirtyFlags::ALL, Some(commit.committed));
                self.close_confirm_open = false;
                let strings = self.strings();
                self.set_notice(
                    ThemeEditorNoticeTone::Success,
                    strings.notice_applied.to_owned(),
                );
                true
            }
            ThemeEditorAction::RequestClose => {
                if self.session.has_uncommitted_changes() {
                    self.close_confirm_open = true;
                    true
                } else {
                    self.close_confirm_open = false;
                    false
                }
            }
            ThemeEditorAction::ConfirmApplyAndClose => {
                let commit = self.session.apply();
                self.publish_draft(ThemeDirtyFlags::ALL, Some(commit.committed));
                self.close_confirm_open = false;
                true
            }
            ThemeEditorAction::ConfirmDiscardAndClose => {
                let outcome = self.session.discard();
                self.publish_draft(outcome.dirty_flags, None);
                self.close_confirm_open = false;
                true
            }
            ThemeEditorAction::CancelClose => {
                if !self.close_confirm_open {
                    return false;
                }
                self.close_confirm_open = false;
                true
            }
            ThemeEditorAction::MinimizeWindow | ThemeEditorAction::StartWindowDrag => false,
        }
    }

    pub fn copy_share_json_to_clipboard(
        &mut self,
        write_clipboard: impl FnOnce(&str) -> Result<(), String>,
    ) -> bool {
        self.session.commit_continuous_edit();
        let strings = self.strings();
        match self.session.export_draft_json() {
            Ok(json) => {
                self.json_buffer = json.clone();
                match write_clipboard(&json) {
                    Ok(()) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Success,
                            strings.notice_share_copied.to_owned(),
                        );
                    }
                    Err(err) => {
                        self.set_notice(
                            ThemeEditorNoticeTone::Warning,
                            strings.notice_share_clipboard_fallback(&err),
                        );
                    }
                }
                true
            }
            Err(err) => {
                self.set_notice(
                    ThemeEditorNoticeTone::Error,
                    strings.notice_share_failed(&err.to_string()),
                );
                true
            }
        }
    }

    pub fn import_json(&mut self, json: &str) -> bool {
        self.session.commit_continuous_edit();
        let strings = self.strings();
        match self.session.import_json_str(json) {
            Ok(imported) => {
                self.publish_draft(imported.edit.dirty_flags, None);
                if let Ok(pretty) = self.session.export_draft_json() {
                    self.json_buffer = pretty;
                }
                let warn_count = self.warning_count();
                if warn_count > 0 {
                    self.set_notice(
                        ThemeEditorNoticeTone::Warning,
                        strings.notice_imported_with_warnings(warn_count),
                    );
                } else {
                    self.set_notice(
                        ThemeEditorNoticeTone::Success,
                        strings.notice_imported.to_owned(),
                    );
                }
                true
            }
            Err(ThemeImportError::InvalidJson(msg)) => {
                self.set_notice(
                    ThemeEditorNoticeTone::Error,
                    strings.notice_import_invalid_json(&msg),
                );
                false
            }
            Err(ThemeImportError::UnsupportedSchemaVersion {
                found,
                max_supported,
            }) => {
                self.set_notice(
                    ThemeEditorNoticeTone::Error,
                    strings.notice_import_unsupported_version(found, max_supported),
                );
                false
            }
        }
    }
}
