use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_math::color::Color;

use crate::{MAX_TOKENS, Palette, ThemeKind, ThemeLut, Token};

pub const DEFAULT_THEME_TRANSITION_DURATION_SECS: f32 = 0.24;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ThemeTransitionConfig {
    pub duration_secs: f32,
    pub enabled: bool,
}

impl Default for ThemeTransitionConfig {
    fn default() -> Self {
        Self {
            duration_secs: DEFAULT_THEME_TRANSITION_DURATION_SECS,
            enabled: true,
        }
    }
}

impl ThemeTransitionConfig {
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            duration_secs: 0.0,
            enabled: false,
        }
    }

    #[must_use]
    pub fn from_millis(ms: u32) -> Self {
        if ms == 0 {
            Self::disabled()
        } else {
            Self {
                duration_secs: ms as f32 / 1000.0,
                enabled: true,
            }
        }
    }

    #[must_use]
    pub fn effective_duration_for_policy(&self, policy: MotionPolicy) -> f32 {
        if !self.enabled || !self.duration_secs.is_finite() || self.duration_secs <= 0.0 {
            return 0.0;
        }
        let speed = policy.effective_speed_for(MotionCategory::SurfaceFade);
        if speed <= 0.0 {
            0.0
        } else {
            self.duration_secs / speed
        }
    }
}

#[must_use]
pub fn ease_out_cubic_bezier(t: f32) -> f32 {
    if !t.is_finite() {
        return 0.0;
    }
    let u = t.clamp(0.0, 1.0);
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    const X1: f32 = 0.0;
    const Y1: f32 = 0.0;
    const X2: f32 = 0.58;
    const Y2: f32 = 1.0;

    fn bezier(s: f32, p1: f32, p2: f32) -> f32 {
        let inv = 1.0 - s;
        3.0 * inv * inv * s * p1 + 3.0 * inv * s * s * p2 + s * s * s
    }

    fn bezier_deriv(s: f32, p1: f32, p2: f32) -> f32 {
        let inv = 1.0 - s;
        3.0 * inv * inv * p1 + 6.0 * inv * s * (p2 - p1) + 3.0 * s * s * (1.0 - p2)
    }

    let mut guess = u;
    for _ in 0..8 {
        let x = bezier(guess, X1, X2) - u;
        let dx = bezier_deriv(guess, X1, X2);
        if dx.abs() < 1e-6 {
            break;
        }
        guess = (guess - x / dx).clamp(0.0, 1.0);
    }
    bezier(guess, Y1, Y2).clamp(0.0, 1.0)
}

#[inline]
fn sanitize_interp_color(c: Color) -> Color {
    crate::sanitize_token_color(c)
}

#[must_use]
pub fn interpolate_color_oklab(from: Color, to: Color, t: f32) -> Color {
    let from = sanitize_interp_color(from);
    let to = sanitize_interp_color(to);
    if !t.is_finite() {
        return from;
    }
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return from;
    }
    if t >= 1.0 {
        return to;
    }
    const ALPHA_EPS: f32 = 1e-6;
    let from_transparent = from.a <= ALPHA_EPS;
    let to_transparent = to.a <= ALPHA_EPS;
    if from_transparent && to_transparent {
        return Color::TRANSPARENT;
    }
    if from_transparent {
        return Color::new(to.r, to.g, to.b, to.a * t);
    }
    if to_transparent {
        return Color::new(from.r, from.g, from.b, from.a * (1.0 - t));
    }
    let rgb = from.lerp_oklab(to, t);
    let alpha = (from.a + (to.a - from.a) * t).clamp(0.0, 1.0);
    Color::new(rgb.r, rgb.g, rgb.b, alpha)
}

fn pack_lut(colors: &[Color; MAX_TOKENS]) -> ThemeLut {
    let mut entries = Vec::with_capacity(MAX_TOKENS);
    let mut bytes = Vec::with_capacity(crate::LUT_BYTES);
    for (idx, color) in colors.iter().enumerate() {
        let c = if idx == Token::NONE.index() {
            Color::TRANSPARENT
        } else {
            crate::sanitize_token_color(*color)
        };
        let packed = c.to_rgba16f();
        entries.push(packed);
        for ch in packed {
            bytes.extend_from_slice(&ch.to_le_bytes());
        }
    }
    ThemeLut::from_raw(entries, bytes)
}

fn alloc_color_table() -> Box<[Color; MAX_TOKENS]> {
    let boxed_slice: Box<[Color]> = vec![Color::TRANSPARENT; MAX_TOKENS].into_boxed_slice();
    match boxed_slice.try_into() {
        Ok(arr) => arr,
        Err(_) => unreachable!("vec initialized with exact MAX_TOKENS length"),
    }
}

fn clone_color_table(src: &[Color; MAX_TOKENS]) -> Box<[Color; MAX_TOKENS]> {
    let mut dst = alloc_color_table();
    dst.copy_from_slice(src.as_slice());
    dst
}

fn write_palette_to_table(dst: &mut [Color; MAX_TOKENS], palette: &Palette) {
    dst.fill(Color::TRANSPARENT);
    for (slot, src) in dst.iter_mut().zip(palette.entries().iter()) {
        *slot = *src;
    }
    dst[Token::NONE.index()] = Color::TRANSPARENT;
}

fn palette_to_boxed_array(palette: &Palette) -> Box<[Color; MAX_TOKENS]> {
    let mut arr = alloc_color_table();
    write_palette_to_table(&mut arr, palette);
    arr
}

#[inline]
fn color_approx_eq(x: Color, y: Color) -> bool {
    const EPS: f32 = 1e-5;
    (x.r - y.r).abs() <= EPS
        && (x.g - y.g).abs() <= EPS
        && (x.b - y.b).abs() <= EPS
        && (x.a - y.a).abs() <= EPS
}

fn colors_approx_eq_palette(table: &[Color; MAX_TOKENS], palette: &Palette) -> bool {
    let entries = palette.entries();
    for (idx, slot) in table.iter().enumerate() {
        let target = if idx == Token::NONE.index() {
            Color::TRANSPARENT
        } else {
            entries.get(idx).copied().unwrap_or(Color::TRANSPARENT)
        };
        if !color_approx_eq(*slot, target) {
            return false;
        }
    }
    true
}

#[derive(Clone, Debug)]
struct ActiveTransition {
    from_colors: Box<[Color; MAX_TOKENS]>,
    from_kind: ThemeKind,
    origin_colors: Box<[Color; MAX_TOKENS]>,
    start_time_secs: f64,
    duration_secs: f32,
    raw_progress: f32,
}

#[derive(Clone, Debug)]
pub struct ThemeTransition {
    current_colors: Box<[Color; MAX_TOKENS]>,
    target_colors: Box<[Color; MAX_TOKENS]>,
    target_kind: ThemeKind,
    active: Option<Box<ActiveTransition>>,
    lut: ThemeLut,
}

impl ThemeTransition {
    #[must_use]
    pub fn new(initial: &Palette) -> Self {
        let current_colors = palette_to_boxed_array(initial);
        let target_colors = clone_color_table(&current_colors);
        let lut = pack_lut(&current_colors);
        Self {
            current_colors,
            target_colors,
            target_kind: initial.kind(),
            active: None,
            lut,
        }
    }

    pub fn snap_to(&mut self, target: &Palette) {
        write_palette_to_table(&mut self.current_colors, target);
        self.target_colors
            .copy_from_slice(self.current_colors.as_slice());
        self.target_kind = target.kind();
        self.active = None;
        self.lut.update_from_colors(&self.current_colors);
    }

    pub fn begin(&mut self, target: &Palette, now_secs: f64, duration_secs: f32) -> bool {
        let next_kind = target.kind();

        if self.active.is_none()
            && self.target_kind == next_kind
            && colors_approx_eq_palette(&self.target_colors, target)
        {
            return false;
        }

        if !duration_secs.is_finite() || duration_secs <= 0.0 || !now_secs.is_finite() {
            self.snap_to(target);
            return true;
        }

        let (from_kind, scaled_duration) = if self.active.is_some() {
            let _ = self.advance_inner(now_secs);
            if let Some(prev) = &self.active {
                let is_reversal = colors_approx_eq_palette(&prev.origin_colors, target)
                    || (next_kind == prev.from_kind && next_kind != self.target_kind);
                let dur = if is_reversal {
                    (duration_secs * prev.raw_progress.clamp(0.05, 1.0)).max(0.016)
                } else {
                    duration_secs
                };
                let eff_from_kind = if prev.raw_progress < 0.5 {
                    prev.from_kind
                } else {
                    self.target_kind
                };
                (eff_from_kind, dur)
            } else {
                (self.target_kind, duration_secs)
            }
        } else {
            (self.target_kind, duration_secs)
        };

        let origin_colors = clone_color_table(&self.current_colors);
        let from_colors = clone_color_table(&self.current_colors);
        self.active = Some(Box::new(ActiveTransition {
            from_colors,
            from_kind,
            origin_colors,
            start_time_secs: now_secs,
            duration_secs: scaled_duration,
            raw_progress: 0.0,
        }));
        write_palette_to_table(&mut self.target_colors, target);
        self.target_kind = next_kind;
        true
    }

    pub fn begin_with_policy(
        &mut self,
        target: &Palette,
        now_secs: f64,
        config: ThemeTransitionConfig,
        policy: MotionPolicy,
    ) -> bool {
        let duration_secs = config.effective_duration_for_policy(policy);
        self.begin(target, now_secs, duration_secs)
    }

    pub fn retarget_without_reset(&mut self, target: &Palette) -> bool {
        if self.active.is_none() || target.kind() != self.target_kind {
            return false;
        }
        if colors_approx_eq_palette(&self.target_colors, target) {
            return false;
        }
        write_palette_to_table(&mut self.target_colors, target);
        true
    }

    fn advance_inner(&mut self, now_secs: f64) -> bool {
        let Some(active) = self.active.as_mut() else {
            return false;
        };
        let elapsed = (now_secs - active.start_time_secs).max(0.0) as f32;
        let raw = if active.duration_secs <= 0.0 {
            1.0
        } else {
            (elapsed / active.duration_secs).clamp(0.0, 1.0)
        };
        active.raw_progress = raw;

        if raw >= 1.0 {
            self.current_colors
                .copy_from_slice(self.target_colors.as_slice());
            self.active = None;
            self.lut.update_from_colors(&self.current_colors);
            return false;
        }

        let eased = ease_out_cubic_bezier(raw);
        self.current_colors[Token::NONE.index()] = Color::TRANSPARENT;
        for i in 1..MAX_TOKENS {
            self.current_colors[i] =
                interpolate_color_oklab(active.from_colors[i], self.target_colors[i], eased);
        }
        self.lut.update_from_colors(&self.current_colors);
        true
    }

    pub fn advance_with_policy(&mut self, now_secs: f64, policy: MotionPolicy) -> bool {
        if self.active.is_some() && policy.should_snap_for(MotionCategory::SurfaceFade, false) {
            self.current_colors
                .copy_from_slice(self.target_colors.as_slice());
            self.active = None;
            self.lut.update_from_colors(&self.current_colors);
            return false;
        }
        self.advance_inner(now_secs)
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active.is_some()
    }

    #[must_use]
    pub fn progress(&self) -> f32 {
        self.active.as_ref().map_or(1.0, |a| a.raw_progress)
    }

    #[must_use]
    pub fn eased_progress(&self) -> f32 {
        self.active
            .as_ref()
            .map_or(1.0, |a| ease_out_cubic_bezier(a.raw_progress))
    }

    #[must_use]
    pub fn remaining_secs(&self, now_secs: f64) -> f32 {
        let Some(active) = &self.active else {
            return 0.0;
        };
        let elapsed = (now_secs - active.start_time_secs).max(0.0) as f32;
        (active.duration_secs - elapsed).max(0.0)
    }

    #[must_use]
    pub const fn target_kind(&self) -> ThemeKind {
        self.target_kind
    }

    #[must_use]
    pub const fn effective_backdrop_theme(&self) -> ThemeKind {
        self.target_kind
    }

    #[must_use]
    pub const fn lut(&self) -> &ThemeLut {
        &self.lut
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ThemeSet;

    #[test]
    fn default_config_is_240ms_and_respects_reduced_motion() {
        let cfg = ThemeTransitionConfig::default();
        assert!((cfg.duration_secs - 0.24).abs() < 1e-6);
        assert!((cfg.effective_duration_for_policy(MotionPolicy::normal()) - 0.24).abs() < 1e-6);
        assert_eq!(
            cfg.effective_duration_for_policy(MotionPolicy::reduced()),
            0.0
        );
        assert_eq!(
            ThemeTransitionConfig::from_millis(0)
                .effective_duration_for_policy(MotionPolicy::normal()),
            0.0
        );
        assert!(
            (ThemeTransitionConfig::from_millis(300)
                .effective_duration_for_policy(MotionPolicy::normal())
                - 0.3)
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn oklab_interpolation_keeps_none_transparent_and_avoids_dark_fringe() {
        let transparent_black = Color::new(0.0, 0.0, 0.0, 0.0);
        let white = Color::new(1.0, 1.0, 1.0, 1.0);
        let mid = interpolate_color_oklab(transparent_black, white, 0.5);
        assert!((mid.r - 1.0).abs() < 1e-5);
        assert!((mid.g - 1.0).abs() < 1e-5);
        assert!((mid.b - 1.0).abs() < 1e-5);
        assert!((mid.a - 0.5).abs() < 1e-5);

        let mid_rev = interpolate_color_oklab(white, transparent_black, 0.5);
        assert!((mid_rev.r - 1.0).abs() < 1e-5);
        assert!((mid_rev.a - 0.5).abs() < 1e-5);
    }

    #[test]
    fn transition_converges_monotonically_and_flips_backdrop_at_midpoint() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);

        let mut tr = ThemeTransition::new(light);
        assert!(!tr.is_active());
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Light);

        assert!(!tr.begin(light, 1.0, 0.24));
        assert!(!tr.is_active());

        assert!(tr.begin(dark, 1.0, 0.24));
        assert!(tr.is_active());

        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Dark);
        assert!(tr.advance_with_policy(1.06, MotionPolicy::normal()));
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Dark);
        assert_eq!(tr.lut().color(Token::NONE), Color::TRANSPARENT);
        let mid_surface = tr.lut().color(Token::SURFACE);
        let light_surface = light.color(Token::SURFACE);
        let dark_surface = dark.color(Token::SURFACE);
        assert!(mid_surface.r < light_surface.r && mid_surface.r > dark_surface.r);

        assert!(tr.advance_with_policy(1.12, MotionPolicy::normal()));
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Dark);

        assert!(!tr.advance_with_policy(1.24, MotionPolicy::normal()));
        assert!(!tr.is_active());
        assert_eq!(tr.progress(), 1.0);
        let end_surface = tr.lut().color(Token::SURFACE);
        assert!((end_surface.r - dark_surface.r).abs() < 1e-2);
    }

    #[test]
    fn mid_transition_reversal_scales_duration_and_preserves_continuity() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);

        let mut tr = ThemeTransition::new(light);
        assert!(tr.begin(dark, 10.0, 0.24));
        assert!(tr.advance_with_policy(10.096, MotionPolicy::normal()));
        let visual_at_reversal = tr.lut().color(Token::SURFACE);

        assert!(tr.begin(light, 10.096, 0.24));
        let rem = tr.remaining_secs(10.096);
        assert!(
            rem < 0.12 && rem > 0.08,
            "reversed duration should scale with elapsed progress, got {rem}"
        );
        assert!(tr.advance_with_policy(10.096, MotionPolicy::normal()));
        let visual_after_reversal = tr.lut().color(Token::SURFACE);
        assert!((visual_after_reversal.r - visual_at_reversal.r).abs() < 1e-2);
        assert!(!tr.advance_with_policy(10.096 + rem as f64 + 0.005, MotionPolicy::normal()));
        assert!(!tr.is_active());
    }

    #[test]
    fn zero_duration_snaps_immediately() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);

        let mut tr = ThemeTransition::new(light);
        assert!(tr.begin(dark, 1.0, 0.0));
        assert!(!tr.is_active());
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Dark);
        let end = tr.lut().color(Token::SURFACE);
        let expected = dark.color(Token::SURFACE);
        assert!((end.r - expected.r).abs() < 1e-2);

        assert!(tr.begin(light, f64::NAN, 0.24));
        assert!(!tr.is_active());
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Light);

        assert!(tr.begin(dark, f64::INFINITY, 0.24));
        assert!(!tr.is_active());
        assert_eq!(tr.effective_backdrop_theme(), ThemeKind::Dark);
    }
    #[test]
    fn theme_transition_stack_footprint_stays_compact() {
        let size = std::mem::size_of::<ThemeTransition>();
        assert!(
            size <= 256,
            "ThemeTransition must keep its color tables on the heap (expected <= 256 bytes, got {size} bytes)"
        );
    }

    #[test]
    fn boxed_theme_transition_midpoint_endpoint_snap_and_clone_isolation() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let light_surface = light.color(Token::SURFACE);
        let dark_surface = dark.color(Token::SURFACE);

        let mut tr = ThemeTransition::new(light);
        assert!(!tr.is_active());
        assert_eq!(tr.target_kind(), ThemeKind::Light);
        assert_eq!(tr.lut().color(Token::NONE), Color::TRANSPARENT);
        let init_surface = tr.lut().color(Token::SURFACE);
        assert!((init_surface.r - light_surface.r).abs() < 1e-2);
        assert!((init_surface.g - light_surface.g).abs() < 1e-2);
        assert!((init_surface.b - light_surface.b).abs() < 1e-2);
        assert!((init_surface.a - light_surface.a).abs() < 1e-2);

        assert!(tr.begin(dark, 2.0, 0.24));
        assert!(tr.is_active());
        assert!(tr.advance_with_policy(2.12, MotionPolicy::normal()));
        assert!(tr.is_active());
        assert_eq!(tr.lut().color(Token::NONE), Color::TRANSPARENT);

        let expected_mid =
            interpolate_color_oklab(light_surface, dark_surface, ease_out_cubic_bezier(0.5));
        let mid_surface = tr.lut().color(Token::SURFACE);
        assert!((mid_surface.r - expected_mid.r).abs() < 1e-2);
        assert!((mid_surface.g - expected_mid.g).abs() < 1e-2);
        assert!((mid_surface.b - expected_mid.b).abs() < 1e-2);
        assert!((mid_surface.a - expected_mid.a).abs() < 1e-2);

        let mut cloned = tr.clone();
        cloned.snap_to(light);
        assert!(!cloned.is_active());
        assert_eq!(cloned.target_kind(), ThemeKind::Light);
        let cloned_snapped = cloned.lut().color(Token::SURFACE);
        assert!((cloned_snapped.r - light_surface.r).abs() < 1e-2);
        assert!((cloned_snapped.g - light_surface.g).abs() < 1e-2);
        assert!((cloned_snapped.b - light_surface.b).abs() < 1e-2);

        assert!(tr.is_active());
        assert_eq!(tr.target_kind(), ThemeKind::Dark);
        let orig_still_mid = tr.lut().color(Token::SURFACE);
        assert!((orig_still_mid.r - mid_surface.r).abs() < 1e-5);
        assert!((orig_still_mid.g - mid_surface.g).abs() < 1e-5);
        assert!((orig_still_mid.b - mid_surface.b).abs() < 1e-5);

        assert!(!tr.advance_with_policy(2.24, MotionPolicy::normal()));
        assert!(!tr.is_active());
        assert!((tr.progress() - 1.0).abs() < 1e-6);
        let end_surface = tr.lut().color(Token::SURFACE);
        assert!((end_surface.r - dark_surface.r).abs() < 1e-2);
        assert!((end_surface.g - dark_surface.g).abs() < 1e-2);
        assert!((end_surface.b - dark_surface.b).abs() < 1e-2);
        assert!((end_surface.a - dark_surface.a).abs() < 1e-2);
        let cloned_after_orig_end = cloned.lut().color(Token::SURFACE);
        assert!((cloned_after_orig_end.r - light_surface.r).abs() < 1e-2);

        assert!(tr.begin(light, 5.0, 0.24));
        assert!(tr.advance_with_policy(5.06, MotionPolicy::normal()));
        assert!(tr.is_active());
        tr.snap_to(dark);
        assert!(!tr.is_active());
        assert_eq!(tr.target_kind(), ThemeKind::Dark);
        let snapped_dark = tr.lut().color(Token::SURFACE);
        assert!((snapped_dark.r - dark_surface.r).abs() < 1e-2);
        assert!((snapped_dark.g - dark_surface.g).abs() < 1e-2);
        assert!((snapped_dark.b - dark_surface.b).abs() < 1e-2);
    }

    #[test]
    fn retarget_without_reset_updates_target_in_place_without_resetting_clock() {
        let base_set = ThemeSet::default_set();
        let calibrated_set = base_set.with_transparent_mica_calibration(true);
        let high_contrast = base_set.palette(ThemeKind::HighContrast);
        let dark_opaque = base_set.palette(ThemeKind::Dark);
        let dark_calibrated = calibrated_set.palette(ThemeKind::Dark);
        let light = base_set.palette(ThemeKind::Light);

        let mut tr = ThemeTransition::new(high_contrast);
        assert!(!tr.retarget_without_reset(dark_calibrated));
        assert!(!tr.is_active());

        assert!(tr.begin(dark_opaque, 5.0, 0.24));
        assert!(tr.advance_with_policy(5.08, MotionPolicy::normal()));
        let progress_before = tr.progress();
        let rem_before = tr.remaining_secs(5.08);
        assert!(
            (progress_before - (0.08 / 0.24)).abs() < 1e-4,
            "expected progress around 1/3, got {progress_before}"
        );

        assert!(!tr.retarget_without_reset(light));
        assert_eq!(tr.target_kind(), ThemeKind::Dark);

        assert!(!tr.retarget_without_reset(dark_opaque));

        assert!(tr.retarget_without_reset(dark_calibrated));
        assert!(tr.is_active());
        assert!((tr.progress() - progress_before).abs() < 1e-6);
        assert!((tr.remaining_secs(5.08) - rem_before).abs() < 1e-6);

        assert!(!tr.advance_with_policy(5.24, MotionPolicy::normal()));
        assert!(!tr.is_active());
        let end_card = tr.lut().color(Token::CARD_BG);
        let expected_card = dark_calibrated.color(Token::CARD_BG);
        let opaque_card = dark_opaque.color(Token::CARD_BG);
        assert!(
            (end_card.a - expected_card.a).abs() < 1e-3,
            "expected calibrated card alpha {}, got {}",
            expected_card.a,
            end_card.a
        );
        assert!(
            (end_card.a - opaque_card.a).abs() > 1e-3,
            "retargeted transition must not stay at uncalibrated alpha {}",
            opaque_card.a
        );
    }

    #[test]
    fn retarget_without_reset_is_noop_when_calibration_leaves_palette_unchanged() {
        let base_set = ThemeSet::default_set();
        let calibrated_set = base_set.with_transparent_mica_calibration(true);
        let light_opaque = base_set.palette(ThemeKind::Light);
        let light_calibrated = calibrated_set.palette(ThemeKind::Light);
        let hc_opaque = base_set.palette(ThemeKind::HighContrast);
        let hc_calibrated = calibrated_set.palette(ThemeKind::HighContrast);

        let mut tr_hc = ThemeTransition::new(light_opaque);
        assert!(tr_hc.begin(hc_opaque, 2.0, 0.24));
        assert!(tr_hc.advance_with_policy(2.06, MotionPolicy::normal()));
        let hc_progress = tr_hc.progress();
        assert!(!tr_hc.retarget_without_reset(hc_calibrated));
        assert!(tr_hc.is_active());
        assert!((tr_hc.progress() - hc_progress).abs() < 1e-6);

        let mut tr_light = ThemeTransition::new(hc_opaque);
        assert!(tr_light.begin(light_opaque, 2.0, 0.24));
        assert!(tr_light.advance_with_policy(2.06, MotionPolicy::normal()));
        let light_progress = tr_light.progress();
        assert!(tr_light.retarget_without_reset(light_calibrated));
        assert!(tr_light.is_active());
        assert!((tr_light.progress() - light_progress).abs() < 1e-6);
    }

    #[test]
    fn high_contrast_bidirectional_transitions_converge_smoothly() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let hc = set.palette(ThemeKind::HighContrast);

        let pairs = [
            (light, hc, ThemeKind::HighContrast),
            (hc, light, ThemeKind::Light),
            (dark, hc, ThemeKind::HighContrast),
            (hc, dark, ThemeKind::Dark),
        ];

        for (from, to, expected_kind) in pairs {
            let mut tr = ThemeTransition::new(from);
            assert!(tr.begin(to, 1.0, DEFAULT_THEME_TRANSITION_DURATION_SECS));
            assert!(tr.is_active());
            assert_eq!(tr.target_kind(), expected_kind);
            assert_eq!(tr.effective_backdrop_theme(), expected_kind);

            assert!(tr.advance_with_policy(1.06, MotionPolicy::normal()));
            assert_eq!(tr.lut().color(Token::NONE), Color::TRANSPARENT);
            let early_surface = tr.lut().color(Token::SURFACE);
            assert!(tr.advance_with_policy(1.12, MotionPolicy::normal()));
            let mid_surface = tr.lut().color(Token::SURFACE);

            let from_surface = from.color(Token::SURFACE);
            let to_surface = to.color(Token::SURFACE);
            if from_surface.r > to_surface.r {
                assert!(from_surface.r > early_surface.r);
                assert!(early_surface.r > mid_surface.r);
                assert!(mid_surface.r > to_surface.r);
            } else {
                assert!(from_surface.r < early_surface.r);
                assert!(early_surface.r < mid_surface.r);
                assert!(mid_surface.r < to_surface.r);
            }

            assert!(!tr.advance_with_policy(1.24, MotionPolicy::normal()));
            assert!(!tr.is_active());
            assert_eq!(tr.progress(), 1.0);
            let end_surface = tr.lut().color(Token::SURFACE);
            let end_text = tr.lut().color(Token::TEXT_PRIMARY);
            let expected_text = to.color(Token::TEXT_PRIMARY);
            assert!((end_surface.r - to_surface.r).abs() < 1e-2);
            assert!((end_text.r - expected_text.r).abs() < 1e-2);
        }
    }

    #[test]
    fn high_contrast_mid_transition_reversal_preserves_continuity_and_scales_duration() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let hc = set.palette(ThemeKind::HighContrast);

        for start in [light, dark] {
            let mut tr = ThemeTransition::new(start);
            assert!(tr.begin(hc, 20.0, DEFAULT_THEME_TRANSITION_DURATION_SECS));
            assert!(tr.advance_with_policy(20.096, MotionPolicy::normal()));
            let visual_at_reversal = tr.lut().color(Token::SURFACE);

            assert!(tr.begin(start, 20.096, DEFAULT_THEME_TRANSITION_DURATION_SECS));
            let rem = tr.remaining_secs(20.096);
            assert!(
                rem < 0.12 && rem > 0.08,
                "reversed high-contrast duration should scale with elapsed progress, got {rem}"
            );

            assert!(tr.advance_with_policy(20.096, MotionPolicy::normal()));
            let visual_after_reversal = tr.lut().color(Token::SURFACE);
            assert!((visual_after_reversal.r - visual_at_reversal.r).abs() < 1e-2);

            assert!(!tr.advance_with_policy(20.096 + rem as f64 + 0.005, MotionPolicy::normal()));
            assert!(!tr.is_active());
            assert_eq!(tr.target_kind(), start.kind());
            let end_surface = tr.lut().color(Token::SURFACE);
            assert!((end_surface.r - start.color(Token::SURFACE).r).abs() < 1e-2);
        }
    }

    #[test]
    fn high_contrast_snaps_immediately_for_zero_duration_and_reduced_motion() {
        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let hc = set.palette(ThemeKind::HighContrast);

        let reduced_duration =
            ThemeTransitionConfig::default().effective_duration_for_policy(MotionPolicy::reduced());
        assert_eq!(reduced_duration, 0.0);

        for (from, to, duration) in [
            (light, hc, 0.0),
            (hc, light, reduced_duration),
            (dark, hc, reduced_duration),
            (hc, dark, 0.0),
        ] {
            let mut tr = ThemeTransition::new(from);
            assert!(tr.begin(to, 3.0, duration));
            assert!(!tr.is_active());
            assert_eq!(tr.target_kind(), to.kind());
            assert_eq!(tr.effective_backdrop_theme(), to.kind());
            let end_surface = tr.lut().color(Token::SURFACE);
            assert!((end_surface.r - to.color(Token::SURFACE).r).abs() < 1e-2);
        }
    }

    #[test]
    fn theme_transition_consumes_surface_fade_motion_policy() {
        use unbound_anim::CategoryMotionPolicy;

        let set = ThemeSet::default_set();
        let light = set.palette(ThemeKind::Light);
        let dark = set.palette(ThemeKind::Dark);
        let cfg = ThemeTransitionConfig::default();

        let fast_fade = MotionPolicy::normal()
            .with_category(
                MotionCategory::Movement,
                CategoryMotionPolicy::new(false, 1.0),
            )
            .with_category(
                MotionCategory::SurfaceFade,
                CategoryMotionPolicy::new(true, 2.0),
            );
        assert!((cfg.effective_duration_for_policy(fast_fade) - 0.12).abs() < 1e-6);

        let mut tr = ThemeTransition::new(light);
        assert!(tr.begin_with_policy(dark, 1.0, cfg, fast_fade));
        assert!(tr.is_active());
        assert!(tr.advance_with_policy(1.06, fast_fade));
        assert!(!tr.advance_with_policy(1.12, fast_fade));
        assert!(!tr.is_active());

        let fade_off = MotionPolicy::normal().with_category(
            MotionCategory::SurfaceFade,
            CategoryMotionPolicy::new(false, 1.0),
        );
        assert_eq!(cfg.effective_duration_for_policy(fade_off), 0.0);
        let mut tr_snap = ThemeTransition::new(light);
        assert!(tr_snap.begin_with_policy(dark, 2.0, cfg, fade_off));
        assert!(!tr_snap.is_active());
        assert_eq!(tr_snap.target_kind(), ThemeKind::Dark);

        let mut tr_mid = ThemeTransition::new(light);
        assert!(tr_mid.begin_with_policy(dark, 3.0, cfg, MotionPolicy::normal()));
        assert!(tr_mid.advance_with_policy(3.06, MotionPolicy::normal()));
        assert!(tr_mid.is_active());
        assert!(!tr_mid.advance_with_policy(3.08, MotionPolicy::disabled()));
        assert!(!tr_mid.is_active());
        let end = tr_mid.lut().color(Token::SURFACE);
        let expected = dark.color(Token::SURFACE);
        assert!((end.r - expected.r).abs() < 1e-2);
    }

    #[test]
    fn easing_and_oklab_interpolation_guard_nan_inf_and_alpha_bounds() {
        for t in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -5.0, 5.0] {
            let e = ease_out_cubic_bezier(t);
            assert!(
                e.is_finite() && (0.0..=1.0).contains(&e),
                "ease_out_cubic_bezier({t}) must be finite in [0, 1], got {e}"
            );
        }

        let clean = Color::from_srgb8(0x00, 0x67, 0xC0, 255);
        let dirty_from = Color::new(f32::NAN, 0.5, f32::INFINITY, 2.5);
        let dirty_to = Color::new(0.2, f32::NEG_INFINITY, 0.8, -0.5);
        for t in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, 0.5, 1.0] {
            for (a, b) in [
                (dirty_from, dirty_to),
                (dirty_from, clean),
                (clean, dirty_to),
            ] {
                let c = interpolate_color_oklab(a, b, t);
                assert!(
                    c.r.is_finite()
                        && c.g.is_finite()
                        && c.b.is_finite()
                        && c.a.is_finite()
                        && (0.0..=1.0).contains(&c.a),
                    "interpolate_color_oklab({a:?}, {b:?}, {t}) produced invalid color {c:?}"
                );
            }
        }
    }

    #[test]
    fn transition_advance_and_snap_reuse_lut_buffers_in_place() {
        let light = crate::win11::light();
        let dark = crate::win11::dark();
        let mut tr = ThemeTransition::new(&light);
        let bytes_ptr = tr.lut().bytes().as_ptr();
        let entries_ptr = tr.lut().entries().as_ptr();

        assert!(tr.begin(&dark, 1.0, 0.24));
        assert!(tr.advance_with_policy(1.12, MotionPolicy::normal()));
        assert_eq!(tr.lut().bytes().as_ptr(), bytes_ptr);
        assert_eq!(tr.lut().entries().as_ptr(), entries_ptr);

        assert!(!tr.advance_with_policy(1.30, MotionPolicy::normal()));
        assert_eq!(tr.lut().bytes().as_ptr(), bytes_ptr);
        assert_eq!(tr.lut().entries().as_ptr(), entries_ptr);
        assert_eq!(tr.lut().bytes(), ThemeLut::from_palette(&dark).bytes());

        tr.snap_to(&light);
        assert_eq!(tr.lut().bytes().as_ptr(), bytes_ptr);
        assert_eq!(tr.lut().bytes(), ThemeLut::from_palette(&light).bytes());
    }
}
