use rustc_hash::FxHashMap;
use unbound_anim::{MotionCategory, MotionPolicy};
use unbound_asset::AssetId;
use unbound_math::Vec2;

use crate::ExternalTextureHandle;
use crate::canvas_camera::{apply_ortho_view_inverse, apply_ortho_view_matrix};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ViewportFitMode {
    #[default]
    Contain,
    Cover,
    Free,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PanConstraint {
    #[default]
    None,
    HorizontalOnly,
    VerticalOnly,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewportSnapshot {
    pub scale: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub rotation_deg: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub fit_mode: bool,
    pub fit_state: ViewportFitMode,
    pub pan_constraint: PanConstraint,
    pub locked_pan_coord: f32,
    pub constraint_min_pan: f32,
    pub constraint_max_pan: f32,
    pub source_key: Option<String>,
}

impl Default for ViewportSnapshot {
    fn default() -> Self {
        Self {
            scale: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            rotation_deg: 0.0,
            flip_x: false,
            flip_y: false,
            fit_mode: true,
            fit_state: ViewportFitMode::Contain,
            pan_constraint: PanConstraint::None,
            locked_pan_coord: 0.0,
            constraint_min_pan: 0.0,
            constraint_max_pan: 0.0,
            source_key: None,
        }
    }
}

impl ViewportSnapshot {
    #[must_use]
    pub fn basic(scale: f32, pan_x: f32, pan_y: f32, rotation_deg: f32, fit_mode: bool) -> Self {
        Self {
            scale,
            pan_x,
            pan_y,
            rotation_deg,
            flip_x: false,
            flip_y: false,
            fit_mode,
            fit_state: if fit_mode {
                ViewportFitMode::Contain
            } else {
                ViewportFitMode::Free
            },
            pan_constraint: PanConstraint::None,
            locked_pan_coord: 0.0,
            constraint_min_pan: 0.0,
            constraint_max_pan: 0.0,
            source_key: None,
        }
    }

    #[must_use]
    pub fn with_flips(mut self, flip_x: bool, flip_y: bool) -> Self {
        self.flip_x = flip_x;
        self.flip_y = flip_y;
        self
    }

    #[must_use]
    pub fn with_source_key(mut self, key: Option<String>) -> Self {
        self.source_key = key;
        self
    }

    #[must_use]
    pub fn with_fit_constraint(
        mut self,
        fit_state: ViewportFitMode,
        pan_constraint: PanConstraint,
        locked_pan_coord: f32,
        constraint_min_pan: f32,
        constraint_max_pan: f32,
    ) -> Self {
        self.fit_state = fit_state;
        self.pan_constraint = pan_constraint;
        self.locked_pan_coord = locked_pan_coord;
        self.constraint_min_pan = constraint_min_pan;
        self.constraint_max_pan = constraint_max_pan;
        self
    }

    #[must_use]
    pub fn is_different_source(&self, other: &Self) -> bool {
        matches!(
            (&self.source_key, &other.source_key),
            (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() && a != b
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PixelZoomToggleState {
    saved_snapshot: Option<ViewportSnapshot>,
    last_transition_instant: bool,
}

impl PixelZoomToggleState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            saved_snapshot: None,
            last_transition_instant: false,
        }
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.saved_snapshot.is_some()
    }

    #[must_use]
    pub const fn saved_snapshot(&self) -> Option<&ViewportSnapshot> {
        self.saved_snapshot.as_ref()
    }

    #[must_use]
    pub const fn last_transition_instant(&self) -> bool {
        self.last_transition_instant
    }

    #[must_use]
    pub fn compute_target_100_scale(item_scale: Option<f32>) -> f32 {
        match item_scale {
            Some(s) if s.is_finite() && s.abs() > 1e-6 => (1.0_f64 / f64::from(s.abs())) as f32,
            _ => 1.0,
        }
    }

    #[must_use]
    pub fn normalize_cursor(cursor: (f32, f32), viewport_size: (f32, f32)) -> (f32, f32) {
        let w = if viewport_size.0.is_finite() && viewport_size.0 > 0.0 {
            viewport_size.0
        } else {
            0.0
        };
        let h = if viewport_size.1.is_finite() && viewport_size.1 > 0.0 {
            viewport_size.1
        } else {
            0.0
        };
        let x = if cursor.0.is_finite() {
            cursor.0.clamp(0.0, w)
        } else {
            w * 0.5
        };
        let y = if cursor.1.is_finite() {
            cursor.1.clamp(0.0, h)
        } else {
            h * 0.5
        };
        (x, y)
    }

    #[must_use]
    pub fn cancel_and_restore(&mut self) -> Option<ViewportSnapshot> {
        self.saved_snapshot.take()
    }

    #[must_use]
    pub fn trigger(
        &mut self,
        current: ViewportSnapshot,
        cursor_in_viewport: (f32, f32),
        viewport_size: (f32, f32),
        item_scale: Option<f32>,
        policy: MotionPolicy,
    ) -> ViewportSnapshot {
        self.last_transition_instant = policy.should_snap_for(MotionCategory::Movement, false);

        if let Some(restored) = self.saved_snapshot.take()
            && !restored.is_different_source(&current)
        {
            return restored;
        }

        let target_scale_f32 = Self::compute_target_100_scale(item_scale);
        let target_scale = f64::from(target_scale_f32);
        let norm_cursor = Self::normalize_cursor(cursor_in_viewport, viewport_size);

        let current_scale = if current.scale.is_finite() && current.scale.abs() > 1e-6 {
            f64::from(current.scale)
        } else {
            1.0_f64
        };

        let center_x = viewport_size.0 * 0.5;
        let center_y = viewport_size.1 * 0.5;
        let anchor = Vec2::new(norm_cursor.0 - center_x, norm_cursor.1 - center_y);
        let rel_before = Vec2::new(
            ((f64::from(anchor.x) - f64::from(current.pan_x)) / current_scale) as f32,
            ((f64::from(anchor.y) - f64::from(current.pan_y)) / current_scale) as f32,
        );
        let content_pt = apply_ortho_view_inverse(
            rel_before,
            current.rotation_deg,
            current.flip_x,
            current.flip_y,
        );
        let mapped_after = apply_ortho_view_matrix(
            content_pt,
            current.rotation_deg,
            current.flip_x,
            current.flip_y,
        );
        let new_pan_x = f64::from(anchor.x) - f64::from(mapped_after.x) * target_scale;
        let new_pan_y = f64::from(anchor.y) - f64::from(mapped_after.y) * target_scale;

        let rotation_deg = current.rotation_deg;
        let flip_x = current.flip_x;
        let flip_y = current.flip_y;
        let source_key = current.source_key.clone();
        self.saved_snapshot = Some(current);

        ViewportSnapshot {
            scale: target_scale_f32,
            pan_x: new_pan_x as f32,
            pan_y: new_pan_y as f32,
            rotation_deg,
            flip_x,
            flip_y,
            fit_mode: false,
            fit_state: ViewportFitMode::Free,
            pan_constraint: PanConstraint::None,
            locked_pan_coord: 0.0,
            constraint_min_pan: 0.0,
            constraint_max_pan: 0.0,
            source_key,
        }
    }

    pub fn on_user_viewport_changed(&mut self) {
        self.saved_snapshot = None;
    }

    pub fn on_source_switched(&mut self) {
        self.saved_snapshot = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureSource {
    Bc7 {
        asset: AssetId,
        width: u32,
        height: u32,
        pre_rotated_cw90: bool,
    },
    External(ExternalTextureHandle),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextureQualityTier {
    LowThumbnail = 0,
    HighThumbnail = 1,
    Original = 2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureTransitionEntry {
    pub current_source: TextureSource,
    pub current_tier: TextureQualityTier,
    pub base_source: Option<TextureSource>,
    pub elapsed_ms: f32,
    pub duration_ms: f32,
}

impl TextureTransitionEntry {
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.base_source.is_some()
            && self.duration_ms.is_finite()
            && self.duration_ms > 0.0
            && self.elapsed_ms < self.duration_ms
    }

    #[must_use]
    pub fn incoming_alpha(&self) -> f32 {
        if !self.is_active() {
            return 1.0;
        }
        (self.elapsed_ms / self.duration_ms).clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressiveTextureResolve {
    pub base_low_source: Option<TextureSource>,
    pub primary_source: TextureSource,
    pub primary_opacity: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProgressiveTextureTransition {
    entries: FxHashMap<String, TextureTransitionEntry>,
}

impl ProgressiveTextureTransition {
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: FxHashMap::default(),
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn remove_slot(&mut self, slot_key: &str) -> bool {
        self.entries.remove(slot_key).is_some()
    }

    pub fn remove_prefix(&mut self, prefix: &str) {
        self.entries.retain(|key, _| !key.starts_with(prefix));
    }

    pub fn observe_and_resolve(
        &mut self,
        slot_key: &str,
        new_source: TextureSource,
        new_tier: TextureQualityTier,
        enabled: bool,
        duration_ms: u16,
        policy: MotionPolicy,
    ) -> ProgressiveTextureResolve {
        let speed = policy.effective_speed_for(MotionCategory::SurfaceFade);
        let clamped_duration = if speed > 0.0 {
            ((f32::from(duration_ms.min(600)) / speed).round() as u16).max(1)
        } else {
            0
        };
        let can_transition = enabled
            && !policy.should_snap_for(MotionCategory::SurfaceFade, false)
            && clamped_duration > 0;

        if let Some(entry) = self.entries.get_mut(slot_key) {
            if entry.current_source == new_source {
                if entry.is_active() {
                    let alpha = entry.incoming_alpha();
                    return ProgressiveTextureResolve {
                        base_low_source: entry.base_source,
                        primary_source: new_source,
                        primary_opacity: alpha,
                    };
                }
                entry.base_source = None;
                return ProgressiveTextureResolve {
                    base_low_source: None,
                    primary_source: new_source,
                    primary_opacity: 1.0,
                };
            }

            if can_transition && new_tier > entry.current_tier {
                let prev_source = entry.current_source;
                entry.base_source = Some(prev_source);
                entry.current_source = new_source;
                entry.current_tier = new_tier;
                entry.elapsed_ms = 0.0;
                entry.duration_ms = f32::from(clamped_duration);
                return ProgressiveTextureResolve {
                    base_low_source: Some(prev_source),
                    primary_source: new_source,
                    primary_opacity: 0.0,
                };
            }

            entry.current_source = new_source;
            entry.current_tier = new_tier;
            entry.base_source = None;
            entry.elapsed_ms = 0.0;
            entry.duration_ms = 0.0;
            return ProgressiveTextureResolve {
                base_low_source: None,
                primary_source: new_source,
                primary_opacity: 1.0,
            };
        }

        self.entries.insert(
            slot_key.to_owned(),
            TextureTransitionEntry {
                current_source: new_source,
                current_tier: new_tier,
                base_source: None,
                elapsed_ms: 0.0,
                duration_ms: 0.0,
            },
        );
        ProgressiveTextureResolve {
            base_low_source: None,
            primary_source: new_source,
            primary_opacity: 1.0,
        }
    }

    pub fn step(&mut self, dt_ms: f32) -> bool {
        let mut any_progressed = false;
        for entry in self.entries.values_mut() {
            if !entry.is_active() {
                continue;
            }
            any_progressed = true;
            if dt_ms.is_finite() && dt_ms > 0.0 {
                entry.elapsed_ms += dt_ms;
            }
            if entry.elapsed_ms >= entry.duration_ms {
                entry.base_source = None;
                entry.elapsed_ms = 0.0;
                entry.duration_ms = 0.0;
            }
        }
        any_progressed
    }

    #[must_use]
    pub fn has_active(&self) -> bool {
        self.entries.values().any(TextureTransitionEntry::is_active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_anim::MotionPolicy;

    #[test]
    fn pixel_zoom_toggle_preserves_cursor_anchor_across_rotations_and_flips() {
        let viewport = (1280.0, 800.0);
        let cursor = (812.0, 265.0);
        for &deg in &[0.0_f32, 45.0, 135.0, 225.0, 315.0] {
            for &fx in &[false, true] {
                for &fy in &[false, true] {
                    let mut toggle = PixelZoomToggleState::new();
                    let initial = ViewportSnapshot::basic(0.45, -28.0, 42.0, deg, true)
                        .with_flips(fx, fy)
                        .with_source_key(Some("item://a.png".to_owned()));
                    let anchor =
                        Vec2::new(cursor.0 - viewport.0 * 0.5, cursor.1 - viewport.1 * 0.5);
                    let before_pt = apply_ortho_view_inverse(
                        Vec2::new(
                            (anchor.x - initial.pan_x) / initial.scale,
                            (anchor.y - initial.pan_y) / initial.scale,
                        ),
                        initial.rotation_deg,
                        initial.flip_x,
                        initial.flip_y,
                    );
                    let zoomed = toggle.trigger(
                        initial.clone(),
                        cursor,
                        viewport,
                        None,
                        MotionPolicy::normal(),
                    );
                    assert!(toggle.is_active());
                    assert!((zoomed.scale - 1.0).abs() < 1e-5);
                    let after_pt = apply_ortho_view_inverse(
                        Vec2::new(
                            (anchor.x - zoomed.pan_x) / zoomed.scale,
                            (anchor.y - zoomed.pan_y) / zoomed.scale,
                        ),
                        zoomed.rotation_deg,
                        zoomed.flip_x,
                        zoomed.flip_y,
                    );
                    assert!((before_pt.x - after_pt.x).abs() < 1e-2);
                    assert!((before_pt.y - after_pt.y).abs() < 1e-2);

                    let restored =
                        toggle.trigger(zoomed, cursor, viewport, None, MotionPolicy::normal());
                    assert!(!toggle.is_active());
                    assert_eq!(restored, initial);
                }
            }
        }
    }

    #[test]
    fn pixel_zoom_toggle_respects_source_guard_and_invalidation_whitelist() {
        let mut toggle = PixelZoomToggleState::new();
        let a = ViewportSnapshot::basic(0.5, 10.0, -5.0, 0.0, true)
            .with_source_key(Some("source_a".to_owned()));
        let _ = toggle.trigger(
            a,
            (400.0, 300.0),
            (800.0, 600.0),
            None,
            MotionPolicy::normal(),
        );
        assert!(toggle.is_active());

        let b = ViewportSnapshot::basic(0.6, 0.0, 0.0, 0.0, true)
            .with_source_key(Some("source_b".to_owned()));
        let reentered = toggle.trigger(
            b.clone(),
            (400.0, 300.0),
            (800.0, 600.0),
            None,
            MotionPolicy::normal(),
        );
        assert!(toggle.is_active());
        assert_eq!(reentered.source_key.as_deref(), Some("source_b"));
        assert_eq!(toggle.saved_snapshot(), Some(&b));

        toggle.on_user_viewport_changed();
        assert!(!toggle.is_active());
    }

    #[test]
    fn progressive_texture_transition_fades_in_over_opaque_base_and_respects_reduced_motion() {
        let mut state = ProgressiveTextureTransition::new();
        let low = TextureSource::Bc7 {
            asset: AssetId(10),
            width: 256,
            height: 256,
            pre_rotated_cw90: false,
        };
        let high = TextureSource::External(ExternalTextureHandle(200));

        let r0 = state.observe_and_resolve(
            "stage:/a",
            low,
            TextureQualityTier::LowThumbnail,
            true,
            150,
            MotionPolicy::normal(),
        );
        assert!(r0.base_low_source.is_none());
        assert!((r0.primary_opacity - 1.0).abs() < 1e-6);

        let r1 = state.observe_and_resolve(
            "stage:/a",
            high,
            TextureQualityTier::Original,
            true,
            150,
            MotionPolicy::normal(),
        );
        assert_eq!(r1.base_low_source, Some(low));
        assert_eq!(r1.primary_source, high);
        assert!((r1.primary_opacity - 0.0).abs() < 1e-6);
        assert!(state.has_active());

        assert!(state.step(75.0));
        let r2 = state.observe_and_resolve(
            "stage:/a",
            high,
            TextureQualityTier::Original,
            true,
            150,
            MotionPolicy::normal(),
        );
        assert_eq!(r2.base_low_source, Some(low));
        assert!((r2.primary_opacity - 0.5).abs() < 1e-4);

        assert!(state.step(80.0));
        assert!(!state.has_active());
        let r3 = state.observe_and_resolve(
            "stage:/a",
            high,
            TextureQualityTier::Original,
            true,
            150,
            MotionPolicy::normal(),
        );
        assert!(r3.base_low_source.is_none());
        assert!((r3.primary_opacity - 1.0).abs() < 1e-6);

        let low2 = TextureSource::External(ExternalTextureHandle(11));
        let high2 = TextureSource::External(ExternalTextureHandle(22));
        let _ = state.observe_and_resolve(
            "stage:/b",
            low2,
            TextureQualityTier::HighThumbnail,
            true,
            150,
            MotionPolicy::reduced(),
        );
        let r_inst = state.observe_and_resolve(
            "stage:/b",
            high2,
            TextureQualityTier::Original,
            true,
            150,
            MotionPolicy::reduced(),
        );
        assert!(r_inst.base_low_source.is_none());
        assert!((r_inst.primary_opacity - 1.0).abs() < 1e-6);
    }
}
