use unbound_backdrop::{
    BackdropInputs, BackdropPlan, BackdropSelection, BackdropSource, DEFAULT_ACRYLIC_TINT_ARGB,
    DEFAULT_BACKDROP_STRENGTH, FallbackReason, MaterialKind, PixelRect, sanitize_backdrop_strength,
};
use unbound_i18n::Locale;
use unbound_theme::ThemeKind;

use crate::appearance::{
    AppearanceCaps, AppearanceDiff, WindowAppearance, apply_appearance_diff_to_platform,
};
use crate::i18n::AppDialogStrings;
use crate::{MicaBackdrop, ViewBuilder};

#[must_use]
pub const fn material_name_zh(material: MaterialKind) -> &'static str {
    let copy = AppDialogStrings::for_locale(Locale::ZhCn);
    match material {
        MaterialKind::None => copy.backdrop_material_none,
        MaterialKind::FollowSystem => copy.backdrop_material_follow_system,
        MaterialKind::Mica => copy.backdrop_material_mica,
        MaterialKind::MicaAlt => copy.backdrop_material_mica_alt,
        MaterialKind::Acrylic => copy.backdrop_material_acrylic,
        MaterialKind::Immersive => copy.backdrop_material_immersive,
        MaterialKind::AcrylicTint => copy.backdrop_material_acrylic_tint,
    }
}

#[must_use]
pub fn fallback_reason_zh(reason: FallbackReason) -> String {
    let copy = AppDialogStrings::for_locale(Locale::ZhCn);
    match reason {
        FallbackReason::NativeUnavailable { material } => {
            copy.fmt_backdrop_fallback_native_unavailable(material_name_zh(material))
        }
        FallbackReason::NoSelfDrawnVariant { material } => {
            copy.fmt_backdrop_fallback_no_self_drawn(material_name_zh(material))
        }
    }
}

#[must_use]
pub fn plan_summary_zh(plan: &BackdropPlan) -> String {
    let copy = AppDialogStrings::for_locale(Locale::ZhCn);
    if plan.material_kind == MaterialKind::None {
        return copy.backdrop_plan_solid_no_texture.to_owned();
    }
    let source_str = match plan.source {
        BackdropSource::Native => copy.backdrop_source_native,
        BackdropSource::SelfDrawn => copy.backdrop_source_self_drawn,
        BackdropSource::Auto => copy.backdrop_source_auto,
    };
    let summary = format!("{} · {source_str}", material_name_zh(plan.material_kind));
    if let Some(reason) = plan.fallback {
        let reason_text = fallback_reason_zh(reason);
        copy.fmt_backdrop_plan_summary_with_fallback(&summary, &reason_text)
    } else {
        summary
    }
}

#[derive(Debug)]
pub struct WindowBackdropController {
    caps: AppearanceCaps,
    appearance: WindowAppearance,
    mica: MicaBackdrop,
    plan: BackdropPlan,
    dark: bool,
    accent_tint_argb: u32,
    strength: f32,
    window_active: bool,
}

impl Default for WindowBackdropController {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowBackdropController {
    #[must_use]
    pub fn new() -> Self {
        Self::with_caps(AppearanceCaps::detect(false))
    }

    #[must_use]
    pub fn with_caps(caps: AppearanceCaps) -> Self {
        Self {
            caps,
            appearance: WindowAppearance::new(),
            mica: MicaBackdrop::new(),
            plan: BackdropPlan::default(),
            dark: false,
            accent_tint_argb: DEFAULT_ACRYLIC_TINT_ARGB,
            strength: DEFAULT_BACKDROP_STRENGTH,
            window_active: true,
        }
    }

    pub fn set_premultiplied_alpha(&mut self, supported: bool) {
        self.caps.premultiplied_alpha_supported = supported;
    }

    #[must_use]
    pub const fn caps(&self) -> AppearanceCaps {
        self.caps
    }

    pub fn set_accent_tint_argb(&mut self, argb: u32) {
        self.accent_tint_argb = argb;
    }

    #[must_use]
    pub const fn accent_tint_argb(&self) -> u32 {
        self.accent_tint_argb
    }

    pub fn set_strength(&mut self, strength: f32) {
        let sanitized = sanitize_backdrop_strength(strength);
        self.strength = sanitized;
        self.appearance.set_backdrop_strength(sanitized);
    }

    #[must_use]
    pub const fn strength(&self) -> f32 {
        self.strength
    }

    pub fn set_window_active(&mut self, active: bool) {
        self.window_active = active;
        self.appearance.set_window_active(active);
    }

    #[must_use]
    pub const fn window_active(&self) -> bool {
        self.window_active
    }

    #[must_use]
    pub fn derive_plan(
        &self,
        selection: BackdropSelection,
        dark: bool,
        window_rect: Option<PixelRect>,
        self_drawn_ready: bool,
    ) -> BackdropPlan {
        BackdropPlan::derive(BackdropInputs {
            selection,
            windows_build: self.caps.windows_build,
            premultiplied_alpha_supported: self.caps.premultiplied_alpha_supported,
            accent_policy_export: self.caps.accent_policy_export,
            accent_tint_argb: self.accent_tint_argb,
            window_screen_rect: window_rect,
            primary_screen_rect: unbound_backdrop::primary_screen_rect(),
            primary_screen_scale: unbound_backdrop::primary_screen_scale(),
            dark,
            self_drawn_ready,
            strength: self.strength,
            window_active: self.window_active,
        })
    }

    pub fn update_plan(
        &mut self,
        selection: BackdropSelection,
        dark: bool,
        window_rect: Option<PixelRect>,
    ) -> bool {
        self.dark = dark;
        let next_plan = self.derive_plan(selection, dark, window_rect, self.mica.visible());
        let changed = next_plan != self.plan;
        self.plan = next_plan;
        changed
    }

    #[must_use]
    pub const fn dark(&self) -> bool {
        self.dark
    }

    pub fn update_plan_for_material(
        &mut self,
        material: MaterialKind,
        dark: bool,
        window_rect: Option<PixelRect>,
    ) -> bool {
        self.update_plan(
            BackdropSelection::new(material, BackdropSource::Auto),
            dark,
            window_rect,
        )
    }

    #[must_use]
    pub const fn plan(&self) -> &BackdropPlan {
        &self.plan
    }

    #[must_use]
    pub fn needs_self_drawn(&self) -> bool {
        self.plan.material_kind != MaterialKind::None
            && self.plan.source == BackdropSource::SelfDrawn
    }

    #[must_use]
    pub const fn mica(&self) -> &MicaBackdrop {
        &self.mica
    }

    pub fn mica_mut(&mut self) -> &mut MicaBackdrop {
        &mut self.mica
    }

    pub fn notify_wallpaper_invalidated(&mut self) {
        self.mica.notify_wallpaper_invalidated();
    }

    #[must_use]
    pub fn needs_frame(&self) -> bool {
        self.mica.needs_frame()
    }

    pub fn apply_to_window(&mut self, hwnd: isize, dark: bool) -> AppearanceDiff {
        if hwnd == 0 {
            return AppearanceDiff {
                channel: None,
                dark_mode: None,
                clear_alpha: None,
            };
        }
        let theme = if dark {
            ThemeKind::Dark
        } else {
            ThemeKind::Light
        };
        let diff = self.appearance.set_plan(&self.plan, self.caps, theme);
        apply_appearance_diff_to_platform(&diff, hwnd);
        diff
    }

    pub fn apply_material(
        &mut self,
        hwnd: isize,
        selection: BackdropSelection,
        dark: bool,
    ) -> AppearanceDiff {
        self.update_plan(selection, dark, None);
        self.apply_to_window(hwnd, dark)
    }

    pub fn sync_dark_mode(&mut self, hwnd: isize, dark: bool) {
        if hwnd == 0 {
            return;
        }
        let theme = if dark {
            ThemeKind::Dark
        } else {
            ThemeKind::Light
        };
        let diff = self.appearance.set_plan(&self.plan, self.caps, theme);
        if let Some(target_dark) = diff.dark_mode {
            unbound_platform::set_window_dark_mode(hwnd, target_dark);
        }
    }

    pub fn view_frame(
        &mut self,
        view: &mut ViewBuilder<'_>,
        key: u64,
        hwnd: isize,
        selection: BackdropSelection,
        dark: bool,
        window_rect: Option<PixelRect>,
    ) -> (bool, bool) {
        let plan_changed = self.update_plan(selection, dark, window_rect);
        if hwnd != 0 {
            self.apply_to_window(hwnd, dark);
        }
        let self_drawn = self.needs_self_drawn();
        self.mica.set_enabled(self_drawn);
        self.mica.set_strength(self.plan.self_drawn_opacity);
        if self_drawn {
            let _ = self
                .mica
                .sync(self.plan.texture, self.plan.uv, view.event_sender());
        }
        let visible = self.mica.draw(view, key);
        (visible, plan_changed)
    }

    #[must_use]
    pub fn summary_zh(&self) -> String {
        plan_summary_zh(&self.plan)
    }

    #[must_use]
    pub fn destination_summary(&self, selection: BackdropSelection, dark: bool) -> String {
        let plan = self.derive_plan(selection, dark, None, false);
        plan_summary_zh(&plan)
    }

    #[must_use]
    pub fn explain_destination(
        selection: BackdropSelection,
        caps: AppearanceCaps,
        dark: bool,
    ) -> String {
        let plan = BackdropPlan::derive(BackdropInputs {
            selection,
            windows_build: caps.windows_build,
            premultiplied_alpha_supported: caps.premultiplied_alpha_supported,
            accent_policy_export: caps.accent_policy_export,
            accent_tint_argb: DEFAULT_ACRYLIC_TINT_ARGB,
            window_screen_rect: None,
            primary_screen_rect: unbound_backdrop::primary_screen_rect(),
            primary_screen_scale: unbound_backdrop::primary_screen_scale(),
            dark,
            self_drawn_ready: false,
            strength: DEFAULT_BACKDROP_STRENGTH,
            window_active: true,
        });
        plan_summary_zh(&plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_initialization_and_plan_derivation() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let mut ctrl = WindowBackdropController::with_caps(caps);
        assert_eq!(ctrl.caps().windows_build, Some(22631));
        assert!(ctrl.caps().premultiplied_alpha_supported);

        let selection = BackdropSelection::new(MaterialKind::Mica, BackdropSource::Auto);
        assert!(ctrl.update_plan(selection, true, None));
        assert_eq!(ctrl.plan().material_kind, MaterialKind::Mica);
        assert_eq!(ctrl.plan().source, BackdropSource::Native);
        assert!(!ctrl.needs_self_drawn());
        assert_eq!(ctrl.plan().clear_alpha, 0.0);
    }

    #[test]
    fn controller_fallback_to_self_drawn_when_not_premultiplied() {
        let caps = AppearanceCaps::new(Some(22631), false, true);
        let mut ctrl = WindowBackdropController::with_caps(caps);
        let selection = BackdropSelection::new(MaterialKind::Mica, BackdropSource::Auto);
        assert!(ctrl.update_plan(selection, false, None));
        assert_eq!(ctrl.plan().material_kind, MaterialKind::Mica);
        assert_eq!(ctrl.plan().source, BackdropSource::SelfDrawn);
        assert!(ctrl.needs_self_drawn());
        assert_eq!(ctrl.plan().clear_alpha, 1.0);
    }

    #[test]
    fn controller_idempotent_plan_updates() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let mut ctrl = WindowBackdropController::with_caps(caps);
        let selection = BackdropSelection::new(MaterialKind::MicaAlt, BackdropSource::Auto);
        assert!(ctrl.update_plan(selection, true, None));
        assert!(!ctrl.update_plan(selection, true, None));
    }

    #[test]
    fn controller_destination_summary_zh() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let ctrl = WindowBackdropController::with_caps(caps);
        let summary = ctrl.destination_summary(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::Auto),
            true,
        );
        assert!(summary.contains("云母")); // lang-ok: zh-CN backdrop test assertion
        assert!(summary.contains("系统原生")); // lang-ok: zh-CN backdrop test assertion

        let none_summary = ctrl.destination_summary(
            BackdropSelection::new(MaterialKind::None, BackdropSource::Auto),
            true,
        );
        assert!(none_summary.contains("纯色")); // lang-ok: zh-CN backdrop test assertion
    }

    #[test]
    fn controller_explain_destination_static_helper() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let summary = WindowBackdropController::explain_destination(
            BackdropSelection::new(MaterialKind::Acrylic, BackdropSource::Auto),
            caps,
            false,
        );
        assert!(summary.contains("亚克力")); // lang-ok: zh-CN backdrop test assertion
        assert!(summary.contains("系统原生")); // lang-ok: zh-CN backdrop test assertion
    }

    #[test]
    fn controller_strength_updates_native_clear_alpha_and_self_drawn_opacity() {
        let native_caps = AppearanceCaps::new(Some(22631), true, true);
        let mut native_ctrl = WindowBackdropController::with_caps(native_caps);
        let selection = BackdropSelection::new(MaterialKind::Mica, BackdropSource::Auto);

        native_ctrl.set_strength(0.5);
        assert!((native_ctrl.strength() - 0.5).abs() < 1e-6);
        assert!(native_ctrl.update_plan(selection, true, None));
        assert!((native_ctrl.plan().clear_alpha - 0.5).abs() < 1e-6);
        assert_eq!(native_ctrl.plan().self_drawn_opacity, 0.0);

        native_ctrl.set_strength(0.0);
        assert!(native_ctrl.update_plan(selection, true, None));
        assert_eq!(native_ctrl.plan().clear_alpha, 1.0);
        assert_eq!(
            native_ctrl.plan().material,
            unbound_backdrop::DwmMaterial::Mica
        );
        assert!(!native_ctrl.plan().root_background_transparent);

        let self_caps = AppearanceCaps::new(None, false, false);
        let mut self_ctrl = WindowBackdropController::with_caps(self_caps);
        self_ctrl.set_strength(0.3);
        assert!(self_ctrl.update_plan(selection, false, None));
        assert_eq!(self_ctrl.plan().clear_alpha, 1.0);
        assert!((self_ctrl.plan().self_drawn_opacity - 0.3).abs() < 1e-6);
    }

    #[test]
    fn controller_window_active_degrades_self_drawn_and_accent_tint() {
        let caps = AppearanceCaps::new(Some(22631), true, true);
        let mut ctrl = WindowBackdropController::with_caps(caps);
        assert!(ctrl.window_active());

        let self_sel = BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn);
        ctrl.set_strength(0.7);
        assert!(ctrl.update_plan(self_sel, true, None));
        assert!((ctrl.plan().self_drawn_opacity - 0.7).abs() < 1e-6);

        ctrl.set_window_active(false);
        assert!(!ctrl.window_active());
        assert!(ctrl.update_plan(self_sel, true, None));
        assert_eq!(ctrl.plan().self_drawn_opacity, 0.0);
        assert!(!ctrl.plan().root_background_transparent);

        let accent_sel = BackdropSelection::new(MaterialKind::AcrylicTint, BackdropSource::Native);
        assert!(ctrl.update_plan(accent_sel, true, None));
        assert_eq!(ctrl.plan().accent_tint, Some(DEFAULT_ACRYLIC_TINT_ARGB));
        assert_eq!(ctrl.plan().clear_alpha, 1.0);

        ctrl.set_window_active(true);
        assert!(ctrl.update_plan(accent_sel, true, None));
        assert!((ctrl.plan().clear_alpha - 0.3).abs() < 1e-6);
    }
}
