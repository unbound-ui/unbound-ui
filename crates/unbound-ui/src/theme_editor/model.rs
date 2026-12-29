use unbound_app::theme_editor_window::{
    ThemeEditorBridge, ThemeEditorHostEnv, ThemeEditorHostUpdate,
};
use unbound_theme::{
    DiagnosticSeverity, FloatingMetrics, FloatingSpacingPreset, FloatingSurfaceRecipe,
    FloatingTintPreset, SurfaceStyle, TabActiveStyle, ThemeDirtyFlags, ThemeEditorSession,
    ThemeFile, ThemeImportError, ThemeKind, ThemeSafeFix, ThemeSet,
};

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
    pub const fn title(self) -> &'static str {
        match self {
            Self::SurfaceAndOpacity => "浮层材质与颜色透明度",
            Self::BorderAndShadow => "描边与阴影",
            Self::CornerAndMetrics => "圆角与语义尺寸",
            Self::TabActiveStyle => "标签页选中样式",
            Self::ImportExportShare => "导入、导出与分享",
        }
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

#[must_use]
pub const fn host_theme_label(kind: ThemeKind) -> &'static str {
    match kind {
        ThemeKind::Light => "浅色模式",
        ThemeKind::Dark => "深色模式",
        ThemeKind::HighContrast => "高对比度",
    }
}

#[must_use]
pub const fn preset_label(preset: FloatingTintPreset) -> &'static str {
    match preset {
        FloatingTintPreset::Obsidian => "曜石",
        FloatingTintPreset::DeepClear => "深透",
        FloatingTintPreset::UltraClear => "极透",
        FloatingTintPreset::HighContrastGlass => "高对比玻璃",
        FloatingTintPreset::CoolSlate => "冷灰",
        FloatingTintPreset::WarmPaper => "暖纸",
    }
}

#[must_use]
pub const fn surface_style_label(style: SurfaceStyle) -> &'static str {
    match style {
        SurfaceStyle::Acrylic => "亚克力",
        SurfaceStyle::Solid => "实色",
        SurfaceStyle::Translucent => "半透",
        SurfaceStyle::Flat => "纯色",
    }
}

#[must_use]
pub const fn spacing_preset_label(preset: FloatingSpacingPreset) -> &'static str {
    match preset {
        FloatingSpacingPreset::UltraCompact => "极紧凑",
        FloatingSpacingPreset::Compact => "紧凑",
        FloatingSpacingPreset::Standard => "标准",
        FloatingSpacingPreset::Relaxed => "舒展",
        FloatingSpacingPreset::Airy => "轻盈",
        FloatingSpacingPreset::Spacious => "宽松",
    }
}

#[must_use]
pub const fn tab_active_style_label(style: TabActiveStyle) -> &'static str {
    match style {
        TabActiveStyle::AdaptiveMonochrome => "自适应单色",
        TabActiveStyle::TranslucentAccentBorder => "半透强调描边",
        TabActiveStyle::SolidAccent => "实色强调",
    }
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

    pub fn handle_action(&mut self, action: ThemeEditorAction) -> bool {
        match action {
            ThemeEditorAction::SelectPreset(preset) => {
                let outcome = self.session.reset_to_preset(preset);
                self.publish_draft(outcome.dirty_flags, None);
                self.set_notice(
                    ThemeEditorNoticeTone::Info,
                    format!("已切换预设：{}", preset_label(preset)),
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
                    self.set_notice(ThemeEditorNoticeTone::Success, "已应用安全修复".to_owned());
                }
                outcome.changed
            }
            ThemeEditorAction::ApplyAllSafeFixes => {
                let outcome = self.session.apply_all_safe_fixes();
                if outcome.changed {
                    self.publish_draft(outcome.dirty_flags, None);
                    self.set_notice(
                        ThemeEditorNoticeTone::Success,
                        "已一键修复全部可见性告警".to_owned(),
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
                let outcome = self.session.edit_draft(|f| {
                    f.overlays.surface_opacity = Some(value.clamp(0.05, 1.0));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetBlurRadius(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.overlays.blur_radius = Some(value.clamp(0.0, 64.0));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetSaturation(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.overlays.saturation = Some(value.clamp(0.5, 2.5));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetPanelAlphaDelta(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.overlays.panel_alpha_delta = Some(value.clamp(-0.3, 0.3));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetLuminosityOpacity(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.overlays.luminosity_opacity = Some(value.clamp(0.0, 1.0));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetNoiseOpacity(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.overlays.noise_opacity = Some(value.clamp(0.0, 0.2));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetBorderOpacity(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.overlays.border_opacity = Some(value.clamp(0.0, 1.0));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetBorderWidth(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.overlays.border_width = Some(value.clamp(0.0, 4.0));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetShadowScale(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.overlays.shadow_scale = Some(value.clamp(0.0, 2.0));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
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
                let outcome = self.session.edit_draft(|f| {
                    f.metrics.edge_inset = Some(value.clamp(4.0, 32.0));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetBarPad(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.metrics.bar_pad = Some(value.clamp(2.0, 20.0));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetCtrlHeight(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.metrics.ctrl_h = Some(value.clamp(24.0, 48.0));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetPanelPad(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.metrics.panel_pad = Some(value.clamp(6.0, 32.0));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetSectionGap(value) => {
                let outcome = self.session.edit_draft(|f| {
                    f.metrics.section_gap = Some(value.clamp(4.0, 28.0));
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::SetTabActiveStyle(style) => {
                let outcome = self.session.edit_draft(|f| {
                    f.intents.tab_active_style = Some(style);
                    f.overlays.tab_active_style = Some(style);
                });
                self.publish_draft(outcome.dirty_flags, None);
                outcome.changed
            }
            ThemeEditorAction::ExportJson => match self.session.export_draft_json() {
                Ok(json) => {
                    self.json_buffer = json;
                    self.set_notice(
                        ThemeEditorNoticeTone::Success,
                        "已生成当前主题配置".to_owned(),
                    );
                    true
                }
                Err(err) => {
                    self.set_notice(ThemeEditorNoticeTone::Error, format!("导出失败：{err}"));
                    true
                }
            },
            ThemeEditorAction::CopyShareJson => match self.session.export_draft_json() {
                Ok(json) => {
                    self.json_buffer = json;
                    self.set_notice(
                        ThemeEditorNoticeTone::Success,
                        "分享文本已就绪，可直接复制".to_owned(),
                    );
                    true
                }
                Err(err) => {
                    self.set_notice(ThemeEditorNoticeTone::Error, format!("生成分享失败：{err}"));
                    true
                }
            },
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
                self.set_notice(
                    ThemeEditorNoticeTone::Info,
                    "已恢复安全默认（可撤销）".to_owned(),
                );
                true
            }
            ThemeEditorAction::Discard => {
                let outcome = self.session.discard();
                self.publish_draft(outcome.dirty_flags, None);
                self.close_confirm_open = false;
                self.set_notice(ThemeEditorNoticeTone::Info, "已放弃未保存更改".to_owned());
                true
            }
            ThemeEditorAction::Apply => {
                let commit = self.session.apply();
                self.publish_draft(ThemeDirtyFlags::ALL, Some(commit.committed));
                self.close_confirm_open = false;
                self.set_notice(
                    ThemeEditorNoticeTone::Success,
                    "主题更改已保存并应用".to_owned(),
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

    pub fn import_json(&mut self, json: &str) -> bool {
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
                        format!("导入成功，检测到 {warn_count} 项对比度或可见性提示"),
                    );
                } else {
                    self.set_notice(ThemeEditorNoticeTone::Success, "已导入主题配置".to_owned());
                }
                true
            }
            Err(ThemeImportError::InvalidJson(msg)) => {
                self.set_notice(ThemeEditorNoticeTone::Error, format!("配置格式无效：{msg}"));
                false
            }
            Err(ThemeImportError::UnsupportedSchemaVersion {
                found,
                max_supported,
            }) => {
                self.set_notice(
                    ThemeEditorNoticeTone::Error,
                    format!("不支持的配置版本（当前 {found}，最高支持 {max_supported}）"),
                );
                false
            }
        }
    }
}
