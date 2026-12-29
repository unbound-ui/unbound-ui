use unbound_i18n::Locale;
use unbound_theme::{
    FloatingSpacingPreset, FloatingTintPreset, SurfaceStyle, TabActiveStyle, ThemeKind,
    ThemeSafeFix, ThemeSafeFixAction,
};

use crate::theme_editor::model::{AccentColorPreset, PaletteOverrideSlot, ThemeEditorSection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemeEditorStrings {
    pub locale: Locale,
    pub window_title: &'static str,
    pub minimize_accessible_name: &'static str,
    pub close_accessible_name: &'static str,
    pub undo: &'static str,
    pub redo: &'static str,
    pub keep_host_active_on: &'static str,
    pub keep_host_active_off: &'static str,
    pub diagnostics_passed: &'static str,
    pub diagnostics_empty: &'static str,
    pub diagnostics_fix_all: &'static str,
    pub diagnostics_fix_single: &'static str,
    pub close_confirm_prompt: &'static str,
    pub close_confirm_save: &'static str,
    pub close_confirm_discard: &'static str,
    pub close_confirm_cancel: &'static str,
    pub slider_surface_opacity: &'static str,
    pub slider_blur_radius: &'static str,
    pub slider_saturation: &'static str,
    pub slider_panel_alpha_delta: &'static str,
    pub slider_luminosity_opacity: &'static str,
    pub slider_noise_opacity: &'static str,
    pub slider_border_opacity: &'static str,
    pub slider_border_width: &'static str,
    pub slider_shadow_scale: &'static str,
    pub slider_edge_inset: &'static str,
    pub slider_bar_pad: &'static str,
    pub slider_ctrl_height: &'static str,
    pub slider_panel_pad: &'static str,
    pub slider_section_gap: &'static str,
    pub slider_panel_width: &'static str,
    pub slider_dock_width: &'static str,
    pub slider_seg_height: &'static str,
    pub slider_btn_gap: &'static str,
    pub slider_cluster_gap: &'static str,
    pub accent_color_label: &'static str,
    pub palette_overrides_heading: &'static str,
    pub hex_color_placeholder: &'static str,
    pub btn_apply_color: &'static str,
    pub btn_reset_item: &'static str,
    pub btn_reset_all_palette: &'static str,
    pub color_status_custom: &'static str,
    pub color_status_default: &'static str,
    pub preview_tabs: [&'static str; 3],
    pub btn_export: &'static str,
    pub btn_copy_share: &'static str,
    pub btn_import: &'static str,
    pub json_input_placeholder: &'static str,
    pub btn_reset_default: &'static str,
    pub unsaved_changes_hint: &'static str,
    pub btn_discard: &'static str,
    pub btn_apply: &'static str,
    pub notice_safe_fix_applied: &'static str,
    pub notice_all_safe_fixes_applied: &'static str,
    pub notice_exported: &'static str,
    pub notice_share_copied: &'static str,
    pub notice_share_ready: &'static str,
    pub notice_reset_default: &'static str,
    pub notice_discarded: &'static str,
    pub notice_applied: &'static str,
    pub notice_imported: &'static str,
    pub notice_accent_reset: &'static str,
    pub notice_palette_overrides_cleared: &'static str,
    pub notice_color_out_of_range: &'static str,
    pub notice_palette_reserved_none: &'static str,
}

impl ThemeEditorStrings {
    pub const ZH_CN: Self = Self {
        locale: Locale::ZhCn,
        window_title: "主题编辑器",
        minimize_accessible_name: "最小化主题编辑器",
        close_accessible_name: "关闭主题编辑器",
        undo: "撤销",
        redo: "重做",
        keep_host_active_on: "保持主窗激活：开",
        keep_host_active_off: "保持主窗激活：关",
        diagnostics_passed: "检测通过",
        diagnostics_empty: "当前配置未检测到需要修复的可见性问题",
        diagnostics_fix_all: "一键修复全部",
        diagnostics_fix_single: "修复",
        close_confirm_prompt: "存在未保存的主题更改，关闭前请选择处理方式：",
        close_confirm_save: "保存并关闭",
        close_confirm_discard: "放弃更改并关闭",
        close_confirm_cancel: "继续编辑",
        slider_surface_opacity: "表面透明度",
        slider_blur_radius: "背景模糊半径",
        slider_saturation: "色彩饱和度",
        slider_panel_alpha_delta: "面板层次差",
        slider_luminosity_opacity: "亮度混合",
        slider_noise_opacity: "质感噪点",
        slider_border_opacity: "描边透明度",
        slider_border_width: "描边宽度",
        slider_shadow_scale: "阴影强度",
        slider_edge_inset: "外边距",
        slider_bar_pad: "工具栏内边距",
        slider_ctrl_height: "控件高度",
        slider_panel_pad: "面板内边距",
        slider_section_gap: "分区间距",
        slider_panel_width: "面板宽度",
        slider_dock_width: "停靠栏宽度",
        slider_seg_height: "分段控件高度",
        slider_btn_gap: "按钮间距",
        slider_cluster_gap: "控件组间距",
        accent_color_label: "强调色 (Accent)",
        palette_overrides_heading: "核心语义色板覆盖",
        hex_color_placeholder: "例如 #0078D4 或 #0078D4FF",
        btn_apply_color: "应用",
        btn_reset_item: "复位",
        btn_reset_all_palette: "重置全部色板覆盖",
        color_status_custom: "已自定义",
        color_status_default: "默认",
        preview_tabs: ["概览", "属性", "样式"],
        btn_export: "导出配置",
        btn_copy_share: "复制分享",
        btn_import: "导入应用",
        json_input_placeholder: "粘贴主题配置内容以导入，或点击导出生成",
        btn_reset_default: "恢复默认",
        unsaved_changes_hint: "有未保存更改",
        btn_discard: "放弃",
        btn_apply: "保存并应用",
        notice_safe_fix_applied: "已应用安全修复",
        notice_all_safe_fixes_applied: "已一键修复全部可见性告警",
        notice_exported: "已生成当前主题配置",
        notice_share_copied: "已复制分享配置到剪贴板",
        notice_share_ready: "分享文本已就绪，可直接复制",
        notice_reset_default: "已恢复安全默认（可撤销）",
        notice_discarded: "已放弃未保存更改",
        notice_applied: "主题更改已保存并应用",
        notice_imported: "已导入主题配置",
        notice_accent_reset: "已复位强调色为默认值",
        notice_palette_overrides_cleared: "已重置全部语义色板覆盖",
        notice_color_out_of_range: "颜色通道数值无效（需在 0.0..=1.0 有限范围内）",
        notice_palette_reserved_none: "NONE 为保留透明令牌，不可覆盖",
    };

    pub const EN_US: Self = Self {
        locale: Locale::EnUs,
        window_title: "Theme Editor",
        minimize_accessible_name: "Minimize Theme Editor",
        close_accessible_name: "Close Theme Editor",
        undo: "Undo",
        redo: "Redo",
        keep_host_active_on: "Keep Host Active: On",
        keep_host_active_off: "Keep Host Active: Off",
        diagnostics_passed: "Checks Passed",
        diagnostics_empty: "No visibility issues detected in current theme",
        diagnostics_fix_all: "Fix All",
        diagnostics_fix_single: "Fix",
        close_confirm_prompt: "You have unsaved theme changes. Choose an action before closing:",
        close_confirm_save: "Save & Close",
        close_confirm_discard: "Discard & Close",
        close_confirm_cancel: "Keep Editing",
        slider_surface_opacity: "Surface Opacity",
        slider_blur_radius: "Backdrop Blur Radius",
        slider_saturation: "Color Saturation",
        slider_panel_alpha_delta: "Panel Alpha Delta",
        slider_luminosity_opacity: "Luminosity Blend",
        slider_noise_opacity: "Texture Noise",
        slider_border_opacity: "Border Opacity",
        slider_border_width: "Border Width",
        slider_shadow_scale: "Shadow Intensity",
        slider_edge_inset: "Edge Inset",
        slider_bar_pad: "Toolbar Padding",
        slider_ctrl_height: "Control Height",
        slider_panel_pad: "Panel Padding",
        slider_section_gap: "Section Gap",
        slider_panel_width: "Panel Width",
        slider_dock_width: "Dock Width",
        slider_seg_height: "Segmented Height",
        slider_btn_gap: "Button Gap",
        slider_cluster_gap: "Cluster Gap",
        accent_color_label: "Accent Color",
        palette_overrides_heading: "Core Semantic Palette Overrides",
        hex_color_placeholder: "e.g. #0078D4 or #0078D4FF",
        btn_apply_color: "Apply",
        btn_reset_item: "Reset",
        btn_reset_all_palette: "Reset All Palette Overrides",
        color_status_custom: "Custom",
        color_status_default: "Default",
        preview_tabs: ["Overview", "Properties", "Style"],
        btn_export: "Export Config",
        btn_copy_share: "Copy Share",
        btn_import: "Import & Apply",
        json_input_placeholder: "Paste theme config JSON to import, or click Export",
        btn_reset_default: "Reset Default",
        unsaved_changes_hint: "Unsaved changes",
        btn_discard: "Discard",
        btn_apply: "Save & Apply",
        notice_safe_fix_applied: "Safe fix applied",
        notice_all_safe_fixes_applied: "Applied all visibility fixes",
        notice_exported: "Theme configuration exported",
        notice_share_copied: "Share config copied to clipboard",
        notice_share_ready: "Share text is ready to copy",
        notice_reset_default: "Reset to safe default (undoable)",
        notice_discarded: "Discarded unsaved changes",
        notice_applied: "Theme changes saved and applied",
        notice_imported: "Theme configuration imported",
        notice_accent_reset: "Accent color reset to default",
        notice_palette_overrides_cleared: "Cleared all palette overrides",
        notice_color_out_of_range: "Invalid color channels (expected finite values in 0.0..=1.0)",
        notice_palette_reserved_none: "NONE is a reserved transparent token and cannot be overridden",
    };

    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        if locale.is_zh() {
            Self::ZH_CN
        } else {
            Self::EN_US
        }
    }

    #[must_use]
    pub const fn section_title(&self, section: ThemeEditorSection) -> &'static str {
        section_title_for_locale(self.locale, section)
    }

    #[must_use]
    pub const fn host_theme_label(&self, kind: ThemeKind) -> &'static str {
        host_theme_label_for_locale(self.locale, kind)
    }

    #[must_use]
    pub const fn preset_label(&self, preset: FloatingTintPreset) -> &'static str {
        preset_label_for_locale(self.locale, preset)
    }

    #[must_use]
    pub const fn surface_style_label(&self, style: SurfaceStyle) -> &'static str {
        surface_style_label_for_locale(self.locale, style)
    }

    #[must_use]
    pub const fn spacing_preset_label(&self, preset: FloatingSpacingPreset) -> &'static str {
        spacing_preset_label_for_locale(self.locale, preset)
    }

    #[must_use]
    pub const fn tab_active_style_label(&self, style: TabActiveStyle) -> &'static str {
        tab_active_style_label_for_locale(self.locale, style)
    }

    #[must_use]
    pub const fn palette_slot_label(&self, slot: PaletteOverrideSlot) -> &'static str {
        palette_slot_label_for_locale(self.locale, slot)
    }

    #[must_use]
    pub const fn accent_preset_label(&self, preset: AccentColorPreset) -> &'static str {
        accent_preset_label_for_locale(self.locale, preset)
    }

    #[must_use]
    pub fn notice_accent_updated(&self, hex: &str) -> String {
        if self.locale.is_zh() {
            format!("已更新强调色：{hex}")
        } else {
            format!("Updated accent color: {hex}")
        }
    }

    #[must_use]
    pub fn notice_palette_override_updated(&self, slot: PaletteOverrideSlot, hex: &str) -> String {
        let label = self.palette_slot_label(slot);
        if self.locale.is_zh() {
            format!("已更新{label}颜色：{hex}")
        } else {
            format!("Updated {label} color: {hex}")
        }
    }

    #[must_use]
    pub fn notice_palette_override_updated_token(&self, token: &str, hex: &str) -> String {
        if self.locale.is_zh() {
            format!("已更新色板令牌 {token}：{hex}")
        } else {
            format!("Updated palette token {token}: {hex}")
        }
    }

    #[must_use]
    pub fn notice_palette_override_reset(&self, token: &str) -> String {
        if self.locale.is_zh() {
            format!("已复位色板覆盖：{token}")
        } else {
            format!("Reset palette override: {token}")
        }
    }

    #[must_use]
    pub fn notice_invalid_hex_color(&self, input: &str) -> String {
        if self.locale.is_zh() {
            format!("颜色格式无效（需为 #RGB/#RGBA/#RRGGBB/#RRGGBBAA）：{input}")
        } else {
            format!("Invalid hex color (expected #RGB/#RGBA/#RRGGBB/#RRGGBBAA): {input}")
        }
    }

    #[must_use]
    pub fn notice_unknown_palette_token(&self, token: &str) -> String {
        if self.locale.is_zh() {
            format!("未知的语义色板令牌：{token}")
        } else {
            format!("Unknown semantic palette token: {token}")
        }
    }

    #[must_use]
    pub fn diagnostics_badge_label(&self, warn_count: usize) -> String {
        if warn_count == 0 {
            self.diagnostics_passed.to_owned()
        } else if self.locale.is_zh() {
            format!("提示 {warn_count}")
        } else {
            format!("Warnings {warn_count}")
        }
    }

    #[must_use]
    pub fn notice_preset_switched(&self, preset: FloatingTintPreset) -> String {
        let label = self.preset_label(preset);
        if self.locale.is_zh() {
            format!("已切换预设：{label}")
        } else {
            format!("Switched preset: {label}")
        }
    }

    #[must_use]
    pub fn notice_export_failed(&self, err: &str) -> String {
        if self.locale.is_zh() {
            format!("导出失败：{err}")
        } else {
            format!("Export failed: {err}")
        }
    }

    #[must_use]
    pub fn notice_share_failed(&self, err: &str) -> String {
        if self.locale.is_zh() {
            format!("生成分享失败：{err}")
        } else {
            format!("Failed to generate share config: {err}")
        }
    }

    #[must_use]
    pub fn notice_share_clipboard_fallback(&self, err: &str) -> String {
        if self.locale.is_zh() {
            format!("剪贴板写入失败（{err}），分享文本已放入下方输入框")
        } else {
            format!("Clipboard write failed ({err}); share JSON is ready in the input box below")
        }
    }

    #[must_use]
    pub fn notice_imported_with_warnings(&self, warn_count: usize) -> String {
        if self.locale.is_zh() {
            format!("导入成功，检测到 {warn_count} 项对比度或可见性提示")
        } else {
            format!("Imported with {warn_count} contrast or visibility warnings")
        }
    }

    #[must_use]
    pub fn notice_import_invalid_json(&self, msg: &str) -> String {
        if self.locale.is_zh() {
            format!("配置格式无效：{msg}")
        } else {
            format!("Invalid configuration format: {msg}")
        }
    }

    #[must_use]
    pub fn notice_import_unsupported_version(&self, found: u32, max_supported: u32) -> String {
        if self.locale.is_zh() {
            format!("不支持的配置版本（当前 {found}，最高支持 {max_supported}）")
        } else {
            format!(
                "Unsupported configuration version (found {found}, max supported {max_supported})"
            )
        }
    }

    #[must_use]
    pub fn safe_fix_summary(&self, fix: &ThemeSafeFix) -> String {
        if !self.locale.is_zh() {
            return match fix.action {
                ThemeSafeFixAction::ClampL0OverlayValues => {
                    "Clamp out-of-range parameters to safe bounds".to_owned()
                }
                ThemeSafeFixAction::SetSurfaceOpacity { value } => {
                    format!("Raise surface opacity to {:.0}%", value * 100.0)
                }
                ThemeSafeFixAction::SetBlurRadius { value } => {
                    format!("Raise backdrop blur radius to {value:.0} px")
                }
                ThemeSafeFixAction::SetDarkAntiMuddy {
                    saturation,
                    surface_opacity,
                    luminosity_opacity,
                } => format!(
                    "Balance dark glass clarity (saturation {saturation:.2}x, opacity {:.0}%, luminosity {:.0}%)",
                    surface_opacity * 100.0,
                    luminosity_opacity * 100.0
                ),
                ThemeSafeFixAction::RestoreTextPrimaryContrast {
                    surface_opacity, ..
                } => format!(
                    "Restore primary text contrast (opacity {:.0}%)",
                    surface_opacity * 100.0
                ),
                ThemeSafeFixAction::RestoreTextSecondaryContrast {
                    surface_opacity, ..
                } => format!(
                    "Restore secondary text contrast (opacity {:.0}%)",
                    surface_opacity * 100.0
                ),
                ThemeSafeFixAction::ResetTabActiveStyleSafe => {
                    "Reset active tab style to adaptive monochrome".to_owned()
                }
                ThemeSafeFixAction::RepairPanelInnerWidth { panel_w, .. } => {
                    format!("Expand panel width to {panel_w:.0} px")
                }
                ThemeSafeFixAction::RepairDockInnerWidth { dock_w, .. } => {
                    format!("Expand dock width to {dock_w:.0} px")
                }
                ThemeSafeFixAction::ClearLayoutHeightOverrides => {
                    "Clear conflicting layout height overrides".to_owned()
                }
            };
        }

        match fix.action {
            ThemeSafeFixAction::ClampL0OverlayValues => "将越界参数收口至安全范围".to_owned(),
            ThemeSafeFixAction::SetSurfaceOpacity { value } => {
                format!("将表面透明度提升至 {:.0}%", value * 100.0)
            }
            ThemeSafeFixAction::SetBlurRadius { value } => {
                format!("将背景模糊半径提升至 {value:.0} px")
            }
            ThemeSafeFixAction::SetDarkAntiMuddy {
                saturation,
                surface_opacity,
                luminosity_opacity,
            } => format!(
                "优化深色玻璃通透度（饱和度 {saturation:.2}x、透明度 {:.0}%、亮度混合 {:.0}%）",
                surface_opacity * 100.0,
                luminosity_opacity * 100.0
            ),
            ThemeSafeFixAction::RestoreTextPrimaryContrast {
                surface_opacity, ..
            } => format!(
                "恢复主文本对比度（表面透明度 {:.0}%）",
                surface_opacity * 100.0
            ),
            ThemeSafeFixAction::RestoreTextSecondaryContrast {
                surface_opacity, ..
            } => format!(
                "恢复辅助文本对比度（表面透明度 {:.0}%）",
                surface_opacity * 100.0
            ),
            ThemeSafeFixAction::ResetTabActiveStyleSafe => {
                "将标签页选中样式恢复为自适应单色".to_owned()
            }
            ThemeSafeFixAction::RepairPanelInnerWidth { panel_w, .. } => {
                format!("将面板宽度调整为 {panel_w:.0} px")
            }
            ThemeSafeFixAction::RepairDockInnerWidth { dock_w, .. } => {
                format!("将停靠栏宽度调整为 {dock_w:.0} px")
            }
            ThemeSafeFixAction::ClearLayoutHeightOverrides => "清除冲突的布局高度覆盖".to_owned(),
        }
    }
}

#[must_use]
pub const fn section_title_for_locale(locale: Locale, section: ThemeEditorSection) -> &'static str {
    if locale.is_zh() {
        match section {
            ThemeEditorSection::SurfaceAndOpacity => "浮层材质与颜色透明度",
            ThemeEditorSection::BorderAndShadow => "描边与阴影",
            ThemeEditorSection::CornerAndMetrics => "圆角与语义尺寸",
            ThemeEditorSection::TabActiveStyle => "标签页选中样式",
            ThemeEditorSection::AccentAndPalette => "强调色与语义调色板",
            ThemeEditorSection::ImportExportShare => "导入、导出与分享",
        }
    } else {
        match section {
            ThemeEditorSection::SurfaceAndOpacity => "Surface Material & Opacity",
            ThemeEditorSection::BorderAndShadow => "Border & Shadow",
            ThemeEditorSection::CornerAndMetrics => "Corners & Semantic Metrics",
            ThemeEditorSection::TabActiveStyle => "Active Tab Style",
            ThemeEditorSection::AccentAndPalette => "Accent & Semantic Palette",
            ThemeEditorSection::ImportExportShare => "Import, Export & Share",
        }
    }
}

#[must_use]
pub const fn host_theme_label_for_locale(locale: Locale, kind: ThemeKind) -> &'static str {
    if locale.is_zh() {
        match kind {
            ThemeKind::Light => "浅色模式",
            ThemeKind::Dark => "深色模式",
            ThemeKind::HighContrast => "高对比度",
        }
    } else {
        match kind {
            ThemeKind::Light => "Light",
            ThemeKind::Dark => "Dark",
            ThemeKind::HighContrast => "High Contrast",
        }
    }
}

#[must_use]
pub const fn preset_label_for_locale(locale: Locale, preset: FloatingTintPreset) -> &'static str {
    if locale.is_zh() {
        match preset {
            FloatingTintPreset::Obsidian => "曜石",
            FloatingTintPreset::DeepClear => "深透",
            FloatingTintPreset::UltraClear => "极透",
            FloatingTintPreset::HighContrastGlass => "高对比玻璃",
            FloatingTintPreset::CoolSlate => "冷灰",
            FloatingTintPreset::WarmPaper => "暖纸",
        }
    } else {
        match preset {
            FloatingTintPreset::Obsidian => "Obsidian",
            FloatingTintPreset::DeepClear => "Deep Clear",
            FloatingTintPreset::UltraClear => "Ultra Clear",
            FloatingTintPreset::HighContrastGlass => "High Contrast Glass",
            FloatingTintPreset::CoolSlate => "Cool Slate",
            FloatingTintPreset::WarmPaper => "Warm Paper",
        }
    }
}

#[must_use]
pub const fn surface_style_label_for_locale(locale: Locale, style: SurfaceStyle) -> &'static str {
    if locale.is_zh() {
        match style {
            SurfaceStyle::Acrylic => "亚克力",
            SurfaceStyle::Solid => "实色",
            SurfaceStyle::Translucent => "半透",
            SurfaceStyle::Flat => "纯色",
        }
    } else {
        match style {
            SurfaceStyle::Acrylic => "Acrylic",
            SurfaceStyle::Solid => "Solid",
            SurfaceStyle::Translucent => "Translucent",
            SurfaceStyle::Flat => "Flat",
        }
    }
}

#[must_use]
pub const fn spacing_preset_label_for_locale(
    locale: Locale,
    preset: FloatingSpacingPreset,
) -> &'static str {
    if locale.is_zh() {
        match preset {
            FloatingSpacingPreset::UltraCompact => "极紧凑",
            FloatingSpacingPreset::Compact => "紧凑",
            FloatingSpacingPreset::Standard => "标准",
            FloatingSpacingPreset::Relaxed => "舒展",
            FloatingSpacingPreset::Airy => "轻盈",
            FloatingSpacingPreset::Spacious => "宽松",
        }
    } else {
        match preset {
            FloatingSpacingPreset::UltraCompact => "Ultra Compact",
            FloatingSpacingPreset::Compact => "Compact",
            FloatingSpacingPreset::Standard => "Standard",
            FloatingSpacingPreset::Relaxed => "Relaxed",
            FloatingSpacingPreset::Airy => "Airy",
            FloatingSpacingPreset::Spacious => "Spacious",
        }
    }
}

#[must_use]
pub const fn tab_active_style_label_for_locale(
    locale: Locale,
    style: TabActiveStyle,
) -> &'static str {
    if locale.is_zh() {
        match style {
            TabActiveStyle::AdaptiveMonochrome => "自适应单色",
            TabActiveStyle::TranslucentAccentBorder => "半透强调描边",
            TabActiveStyle::SolidAccent => "实色强调",
        }
    } else {
        match style {
            TabActiveStyle::AdaptiveMonochrome => "Adaptive Monochrome",
            TabActiveStyle::TranslucentAccentBorder => "Translucent Accent Border",
            TabActiveStyle::SolidAccent => "Solid Accent",
        }
    }
}

#[must_use]
pub const fn palette_slot_label_for_locale(
    locale: Locale,
    slot: PaletteOverrideSlot,
) -> &'static str {
    if locale.is_zh() {
        match slot {
            PaletteOverrideSlot::TextPrimary => "主文本",
            PaletteOverrideSlot::TextSecondary => "辅助文本",
            PaletteOverrideSlot::Surface => "主表面",
            PaletteOverrideSlot::SurfaceRaised => "抬升表面",
            PaletteOverrideSlot::CanvasBackdrop => "画布背景",
            PaletteOverrideSlot::FloatingGlassTint => "浮层玻璃底色",
            PaletteOverrideSlot::Outline => "轮廓描边",
        }
    } else {
        match slot {
            PaletteOverrideSlot::TextPrimary => "Primary Text",
            PaletteOverrideSlot::TextSecondary => "Secondary Text",
            PaletteOverrideSlot::Surface => "Surface",
            PaletteOverrideSlot::SurfaceRaised => "Raised Surface",
            PaletteOverrideSlot::CanvasBackdrop => "Canvas Backdrop",
            PaletteOverrideSlot::FloatingGlassTint => "Floating Glass Tint",
            PaletteOverrideSlot::Outline => "Outline Border",
        }
    }
}

#[must_use]
pub const fn accent_preset_label_for_locale(
    locale: Locale,
    preset: AccentColorPreset,
) -> &'static str {
    if locale.is_zh() {
        match preset {
            AccentColorPreset::FluentBlue => "流光蓝",
            AccentColorPreset::Emerald => "翠绿",
            AccentColorPreset::Amber => "琥珀",
            AccentColorPreset::Crimson => "绯红",
            AccentColorPreset::Violet => "紫罗兰",
        }
    } else {
        match preset {
            AccentColorPreset::FluentBlue => "Fluent Blue",
            AccentColorPreset::Emerald => "Emerald",
            AccentColorPreset::Amber => "Amber",
            AccentColorPreset::Crimson => "Crimson",
            AccentColorPreset::Violet => "Violet",
        }
    }
}
