use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

use serde::{Deserialize, Serialize};

use crate::floating_metrics::FloatingMetrics;
use crate::floating_surface::ResolvedFloatingSurface;
use crate::surface::{ResolvedSurface, SurfaceRole};
use crate::theme_file::{
    ResolvedDensity, ResolvedSurfaces, ResolvedWidgetStylePatch, ResolvedWidgetStyles,
    ThemeWidgetKind,
};
use crate::{Palette, SwitchOutcome, ThemeKind};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(transparent)]
pub struct ThemeDirtyFlags(u8);

impl ThemeDirtyFlags {
    pub const NONE: Self = Self(0);
    pub const VISUAL_UNIFORM: Self = Self(1 << 0);
    pub const GEOMETRY_PAINT: Self = Self(1 << 1);
    pub const PIPELINE_MATERIAL: Self = Self(1 << 2);
    pub const LAYOUT_METRICS: Self = Self(1 << 3);
    pub const ALL: Self = Self(0b0000_1111);

    #[must_use]
    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & Self::ALL.0)
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    #[must_use]
    pub const fn needs_visual_uniform(self) -> bool {
        self.contains(Self::VISUAL_UNIFORM)
    }

    #[must_use]
    pub const fn needs_geometry_paint(self) -> bool {
        self.contains(Self::GEOMETRY_PAINT)
    }

    #[must_use]
    pub const fn needs_pipeline_material(self) -> bool {
        self.contains(Self::PIPELINE_MATERIAL)
    }

    #[must_use]
    pub const fn needs_layout_metrics(self) -> bool {
        self.contains(Self::LAYOUT_METRICS)
    }

    #[must_use]
    pub const fn from_switch_outcome(outcome: SwitchOutcome) -> Self {
        if !outcome.changed {
            return Self::NONE;
        }
        let mut bits = Self::VISUAL_UNIFORM.0;
        if outcome.instance_reupload_required {
            bits |= Self::GEOMETRY_PAINT.0;
        }
        if outcome.relayout_required {
            bits |= Self::LAYOUT_METRICS.0;
        }
        Self(bits)
    }
}

impl BitOr for ThemeDirtyFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for ThemeDirtyFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.insert(rhs);
    }
}

impl BitAnd for ThemeDirtyFlags {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        self.intersection(rhs)
    }
}

impl BitAndAssign for ThemeDirtyFlags {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedThemeSnapshot {
    pub theme_kind: ThemeKind,
    pub palette: Palette,
    pub surface: ResolvedFloatingSurface,
    pub surfaces: ResolvedSurfaces,
    pub widgets: ResolvedWidgetStyles,
    pub density: ResolvedDensity,
    pub metrics: FloatingMetrics,
}

fn f32_changed(a: f32, b: f32) -> bool {
    a.to_bits() != b.to_bits()
}

fn opt_f32_changed(a: Option<f32>, b: Option<f32>) -> bool {
    match (a, b) {
        (None, None) => false,
        (Some(x), Some(y)) => f32_changed(x, y),
        _ => true,
    }
}

fn f32_4_changed(a: [f32; 4], b: [f32; 4]) -> bool {
    f32_changed(a[0], b[0])
        || f32_changed(a[1], b[1])
        || f32_changed(a[2], b[2])
        || f32_changed(a[3], b[3])
}

fn opt_f32_4_changed(a: Option<[f32; 4]>, b: Option<[f32; 4]>) -> bool {
    match (a, b) {
        (None, None) => false,
        (Some(x), Some(y)) => f32_4_changed(x, y),
        _ => true,
    }
}

fn surface_visual_changed(old: &ResolvedSurface, new: &ResolvedSurface) -> bool {
    old.fill_token != new.fill_token
        || old.border_token != new.border_token
        || old.top_highlight_token != new.top_highlight_token
        || f32_changed(old.fill_opacity, new.fill_opacity)
        || opt_f32_4_changed(old.tint_srgb, new.tint_srgb)
        || f32_changed(old.border_opacity, new.border_opacity)
        || f32_changed(old.blur_radius, new.blur_radius)
        || f32_changed(old.saturation, new.saturation)
        || f32_changed(old.luminosity_opacity, new.luminosity_opacity)
        || f32_changed(old.noise_opacity, new.noise_opacity)
        || old.tab_active_style != new.tab_active_style
}

fn surface_geometry_changed(old: &ResolvedSurface, new: &ResolvedSurface) -> bool {
    f32_changed(old.border_width, new.border_width)
        || f32_changed(old.shadow_scale, new.shadow_scale)
}

fn surface_pipeline_changed(old: &ResolvedSurface, new: &ResolvedSurface) -> bool {
    let old_blur_active = old.blur_radius > 0.0;
    let new_blur_active = new.blur_radius > 0.0;
    old.effective_style != new.effective_style
        || old.acrylic_preset != new.acrylic_preset
        || old_blur_active != new_blur_active
}

fn widget_visual_changed(old: &ResolvedWidgetStylePatch, new: &ResolvedWidgetStylePatch) -> bool {
    old.bg != new.bg
        || old.bg_hover != new.bg_hover
        || old.bg_pressed != new.bg_pressed
        || old.bg_disabled != new.bg_disabled
        || old.bg_checked != new.bg_checked
        || old.fg != new.fg
        || old.fg_hover != new.fg_hover
        || old.fg_disabled != new.fg_disabled
        || old.border != new.border
        || old.border_hover != new.border_hover
        || old.border_disabled != new.border_disabled
        || old.border_selected != new.border_selected
        || old.accent != new.accent
        || old.track != new.track
        || old.thumb != new.thumb
        || old.thumb_on != new.thumb_on
        || old.thumb_disabled != new.thumb_disabled
        || old.focus_ring != new.focus_ring
}

fn widget_geometry_changed(old: &ResolvedWidgetStylePatch, new: &ResolvedWidgetStylePatch) -> bool {
    opt_f32_changed(old.radius, new.radius) || opt_f32_changed(old.border_width, new.border_width)
}

fn widget_layout_changed(old: &ResolvedWidgetStylePatch, new: &ResolvedWidgetStylePatch) -> bool {
    opt_f32_changed(old.padding_x, new.padding_x)
        || opt_f32_changed(old.padding_y, new.padding_y)
        || opt_f32_changed(old.height, new.height)
        || opt_f32_changed(old.size, new.size)
}

fn density_layout_changed(old: &ResolvedDensity, new: &ResolvedDensity) -> bool {
    old.preset != new.preset
        || old.spacing_preset != new.spacing_preset
        || old.section_density != new.section_density
        || f32_changed(old.control_height, new.control_height)
        || f32_changed(old.control_padding_x, new.control_padding_x)
        || f32_changed(old.item_gap, new.item_gap)
        || f32_changed(old.section_gap, new.section_gap)
        || f32_changed(old.card_padding, new.card_padding)
}

fn corner_geometry_changed(old: &FloatingMetrics, new: &FloatingMetrics) -> bool {
    f32_changed(old.corner_n, new.corner_n)
        || f32_changed(old.bar_outer_radius, new.bar_outer_radius)
        || f32_changed(old.cluster_radius, new.cluster_radius)
        || f32_changed(old.ctrl_radius, new.ctrl_radius)
        || f32_changed(old.panel_outer_radius, new.panel_outer_radius)
        || f32_changed(old.section_radius, new.section_radius)
        || f32_changed(old.seg_container_radius, new.seg_container_radius)
        || f32_changed(old.seg_item_radius, new.seg_item_radius)
        || f32_changed(old.dock_outer_radius, new.dock_outer_radius)
}

fn layout_metrics_changed(old: &FloatingMetrics, new: &FloatingMetrics) -> bool {
    f32_changed(old.dpi_scale, new.dpi_scale)
        || f32_changed(old.edge_inset, new.edge_inset)
        || f32_changed(old.bar_pad, new.bar_pad)
        || f32_changed(old.cluster_pad, new.cluster_pad)
        || f32_changed(old.cluster_gap, new.cluster_gap)
        || f32_changed(old.btn_gap, new.btn_gap)
        || f32_changed(old.ctrl_h, new.ctrl_h)
        || f32_changed(old.ctrl_hit_expansion_y, new.ctrl_hit_expansion_y)
        || f32_changed(old.btn_px, new.btn_px)
        || f32_changed(old.bar_h, new.bar_h)
        || f32_changed(old.cluster_h, new.cluster_h)
        || f32_changed(old.panel_w, new.panel_w)
        || f32_changed(old.panel_pad, new.panel_pad)
        || f32_changed(old.section_gap, new.section_gap)
        || f32_changed(old.section_pad, new.section_pad)
        || f32_changed(old.item_gap, new.item_gap)
        || f32_changed(old.seg_h, new.seg_h)
        || f32_changed(old.seg_hit_expansion_y, new.seg_hit_expansion_y)
        || f32_changed(old.seg_pad, new.seg_pad)
        || f32_changed(old.seg_gap, new.seg_gap)
        || f32_changed(old.seg_container_h, new.seg_container_h)
        || f32_changed(old.dock_w, new.dock_w)
        || f32_changed(old.dock_py, new.dock_py)
        || f32_changed(old.dock_px, new.dock_px)
}

#[must_use]
pub fn diff_resolved_theme(
    old: &ResolvedThemeSnapshot,
    new: &ResolvedThemeSnapshot,
) -> ThemeDirtyFlags {
    let mut flags = ThemeDirtyFlags::NONE;

    let mut visual_changed = old.theme_kind != new.theme_kind
        || old.palette != new.palette
        || f32_4_changed(old.surface.tint_srgb, new.surface.tint_srgb)
        || f32_4_changed(old.surface.panel_tint_srgb, new.surface.panel_tint_srgb)
        || f32_changed(old.surface.blur_radius, new.surface.blur_radius)
        || f32_changed(old.surface.saturation, new.surface.saturation)
        || f32_changed(
            old.surface.luminosity_opacity,
            new.surface.luminosity_opacity,
        )
        || f32_changed(old.surface.noise_opacity, new.surface.noise_opacity)
        || f32_changed(old.surface.border_opacity, new.surface.border_opacity)
        || old.surface.tab_active_style != new.surface.tab_active_style;

    let mut geometry_changed = f32_changed(old.surface.border_width, new.surface.border_width)
        || f32_changed(old.surface.shadow_scale, new.surface.shadow_scale)
        || corner_geometry_changed(&old.metrics, &new.metrics);

    let old_blur_active = old.surface.blur_radius > 0.0;
    let new_blur_active = new.surface.blur_radius > 0.0;
    let mut pipeline_changed = old.surface.effective_style != new.surface.effective_style
        || old_blur_active != new_blur_active;

    let mut layout_changed = layout_metrics_changed(&old.metrics, &new.metrics)
        || density_layout_changed(&old.density, &new.density);

    for role in SurfaceRole::ALL {
        let old_surface = old.surfaces.get(role);
        let new_surface = new.surfaces.get(role);
        if !visual_changed && surface_visual_changed(&old_surface, &new_surface) {
            visual_changed = true;
        }
        if !geometry_changed && surface_geometry_changed(&old_surface, &new_surface) {
            geometry_changed = true;
        }
        if !pipeline_changed && surface_pipeline_changed(&old_surface, &new_surface) {
            pipeline_changed = true;
        }
    }

    for kind in ThemeWidgetKind::ALL {
        let old_widget = old.widgets.get(kind);
        let new_widget = new.widgets.get(kind);
        if !visual_changed && widget_visual_changed(&old_widget, &new_widget) {
            visual_changed = true;
        }
        if !geometry_changed && widget_geometry_changed(&old_widget, &new_widget) {
            geometry_changed = true;
        }
        if !layout_changed && widget_layout_changed(&old_widget, &new_widget) {
            layout_changed = true;
        }
    }

    if visual_changed {
        flags.insert(ThemeDirtyFlags::VISUAL_UNIFORM);
    }
    if geometry_changed {
        flags.insert(ThemeDirtyFlags::GEOMETRY_PAINT);
    }
    if pipeline_changed {
        flags.insert(ThemeDirtyFlags::PIPELINE_MATERIAL);
    }
    if layout_changed {
        flags.insert(ThemeDirtyFlags::LAYOUT_METRICS);
    }

    flags
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_math::color::Color;

    use crate::corner::{CornerContext, CornerPreset, CornerSettings};
    use crate::floating_metrics::{FloatingMetricsInput, FloatingSpacingPreset};
    use crate::floating_surface::{FloatingTintPreset, TabActiveStyle};
    use crate::{SurfaceStyle, ThemeSet, Token};

    fn baseline_snapshot() -> ResolvedThemeSnapshot {
        let set = ThemeSet::default_set();
        let theme_kind = ThemeKind::Dark;
        let palette = set.palette(theme_kind).clone();
        let surface = FloatingTintPreset::Obsidian.recipe(theme_kind).resolve(
            FloatingTintPreset::Obsidian,
            theme_kind,
            SurfaceStyle::Acrylic,
            true,
        );
        let surfaces = ResolvedSurfaces {
            card: ResolvedSurface::resolve(
                theme_kind,
                SurfaceStyle::Acrylic,
                SurfaceRole::Card,
                true,
            ),
            panel: ResolvedSurface::from_floating(SurfaceRole::Panel, surface, theme_kind, true),
            overlay: ResolvedSurface::from_floating(
                SurfaceRole::Overlay,
                surface,
                theme_kind,
                true,
            ),
            dialog: ResolvedSurface::resolve(
                theme_kind,
                SurfaceStyle::Acrylic,
                SurfaceRole::Dialog,
                true,
            ),
        };
        let metrics = FloatingMetrics::resolve(
            FloatingMetricsInput::from_preset(FloatingSpacingPreset::Standard),
            CornerContext::default(),
            1.0,
        );
        ResolvedThemeSnapshot {
            theme_kind,
            palette,
            surface,
            surfaces,
            widgets: ResolvedWidgetStyles::EMPTY,
            density: ResolvedDensity::default(),
            metrics,
        }
    }

    #[test]
    fn four_dirty_bits_are_strictly_orthogonal() {
        let bits = [
            ThemeDirtyFlags::VISUAL_UNIFORM,
            ThemeDirtyFlags::GEOMETRY_PAINT,
            ThemeDirtyFlags::PIPELINE_MATERIAL,
            ThemeDirtyFlags::LAYOUT_METRICS,
        ];
        for (i, a) in bits.iter().enumerate() {
            assert_eq!(a.bits().count_ones(), 1);
            for (j, b) in bits.iter().enumerate() {
                if i != j {
                    assert!(!a.intersects(*b));
                }
            }
        }
        assert_eq!(
            ThemeDirtyFlags::VISUAL_UNIFORM
                | ThemeDirtyFlags::GEOMETRY_PAINT
                | ThemeDirtyFlags::PIPELINE_MATERIAL
                | ThemeDirtyFlags::LAYOUT_METRICS,
            ThemeDirtyFlags::ALL
        );
    }

    #[test]
    fn identical_snapshots_produce_empty_dirty_flags() {
        let snap = baseline_snapshot();
        assert_eq!(diff_resolved_theme(&snap, &snap), ThemeDirtyFlags::NONE);
    }

    #[test]
    fn color_opacity_blur_saturation_and_noise_changes_never_set_layout_metrics() {
        let old = baseline_snapshot();

        let mut color_changed = old.clone();
        color_changed
            .palette
            .set_color(Token::PRIMARY, Color::from_srgb8(255, 80, 120, 255));
        let color_flags = diff_resolved_theme(&old, &color_changed);
        assert_eq!(color_flags, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(!color_flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));

        let mut opacity_changed = old.clone();
        opacity_changed.surface.tint_srgb[3] = 0.62;
        opacity_changed.surface.panel_tint_srgb[3] = 0.66;
        let opacity_flags = diff_resolved_theme(&old, &opacity_changed);
        assert_eq!(opacity_flags, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(!opacity_flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));

        let mut blur_changed = old.clone();
        blur_changed.surface.blur_radius = 32.0;
        let blur_flags = diff_resolved_theme(&old, &blur_changed);
        assert_eq!(blur_flags, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(!blur_flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));

        let mut sat_changed = old.clone();
        sat_changed.surface.saturation = 1.80;
        let sat_flags = diff_resolved_theme(&old, &sat_changed);
        assert_eq!(sat_flags, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(!sat_flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));

        let mut noise_changed = old.clone();
        noise_changed.surface.noise_opacity = 0.04;
        let noise_flags = diff_resolved_theme(&old, &noise_changed);
        assert_eq!(noise_flags, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(!noise_flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));

        let mut border_op_changed = old.clone();
        border_op_changed.surface.border_opacity = 0.22;
        let border_op_flags = diff_resolved_theme(&old, &border_op_changed);
        assert_eq!(border_op_flags, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(!border_op_flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));

        let mut tab_style_changed = old.clone();
        tab_style_changed.surface.tab_active_style = TabActiveStyle::SolidAccent;
        let tab_flags = diff_resolved_theme(&old, &tab_style_changed);
        assert_eq!(tab_flags, ThemeDirtyFlags::VISUAL_UNIFORM);
        assert!(!tab_flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));
    }

    #[test]
    fn geometry_and_corner_changes_set_geometry_paint_without_layout_metrics() {
        let old = baseline_snapshot();

        let mut border_w_changed = old.clone();
        border_w_changed.surface.border_width = 1.5;
        assert_eq!(
            diff_resolved_theme(&old, &border_w_changed),
            ThemeDirtyFlags::GEOMETRY_PAINT
        );

        let mut shadow_changed = old.clone();
        shadow_changed.surface.shadow_scale = 0.0;
        assert_eq!(
            diff_resolved_theme(&old, &shadow_changed),
            ThemeDirtyFlags::GEOMETRY_PAINT
        );

        let mut sharp_corners = old.clone();
        sharp_corners.metrics = FloatingMetrics::resolve(
            FloatingMetricsInput::from_preset(FloatingSpacingPreset::Standard),
            CornerContext::new(CornerSettings {
                preset: CornerPreset::Sharp,
                ..CornerSettings::default()
            }),
            1.0,
        );
        let corner_flags = diff_resolved_theme(&old, &sharp_corners);
        assert_eq!(corner_flags, ThemeDirtyFlags::GEOMETRY_PAINT);
        assert!(!corner_flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));
    }

    #[test]
    fn style_switch_and_blur_zero_toggle_set_pipeline_material_without_layout_metrics() {
        let old = baseline_snapshot();

        let mut to_solid = old.clone();
        to_solid.surface.effective_style = SurfaceStyle::Solid;
        to_solid.surface.blur_radius = 0.0;
        let flags = diff_resolved_theme(&old, &to_solid);
        assert!(flags.contains(ThemeDirtyFlags::PIPELINE_MATERIAL));
        assert!(flags.contains(ThemeDirtyFlags::VISUAL_UNIFORM));
        assert!(!flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));

        let mut blur_zero = old.clone();
        blur_zero.surface.blur_radius = 0.0;
        let blur_zero_flags = diff_resolved_theme(&old, &blur_zero);
        assert!(blur_zero_flags.contains(ThemeDirtyFlags::PIPELINE_MATERIAL));
        assert!(!blur_zero_flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));
    }

    #[test]
    fn spacing_or_control_dimension_changes_set_layout_metrics() {
        let old = baseline_snapshot();
        let mut airy = old.clone();
        airy.metrics = FloatingMetrics::resolve(
            FloatingMetricsInput::from_preset(FloatingSpacingPreset::Airy),
            CornerContext::default(),
            1.0,
        );
        let flags = diff_resolved_theme(&old, &airy);
        assert!(flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));
    }

    #[test]
    fn switch_outcome_maps_to_expected_dirty_flags() {
        let unchanged = SwitchOutcome {
            bytes_uploaded: 0,
            relayout_required: false,
            instance_reupload_required: false,
            changed: false,
        };
        assert_eq!(
            ThemeDirtyFlags::from_switch_outcome(unchanged),
            ThemeDirtyFlags::NONE
        );

        let lut_only = SwitchOutcome {
            bytes_uploaded: 4096,
            relayout_required: false,
            instance_reupload_required: false,
            changed: true,
        };
        assert_eq!(
            ThemeDirtyFlags::from_switch_outcome(lut_only),
            ThemeDirtyFlags::VISUAL_UNIFORM
        );
    }

    #[test]
    fn all_four_surface_roles_map_visual_geometry_and_pipeline_without_layout_dirty() {
        let old = baseline_snapshot();

        for role in SurfaceRole::ALL {
            let mut visual = old.clone();
            let target = match role {
                SurfaceRole::Card => &mut visual.surfaces.card,
                SurfaceRole::Panel => &mut visual.surfaces.panel,
                SurfaceRole::Overlay => &mut visual.surfaces.overlay,
                SurfaceRole::Dialog => &mut visual.surfaces.dialog,
            };
            target.fill_token = Token::SURFACE_SUNKEN;
            let visual_flags = diff_resolved_theme(&old, &visual);
            assert_eq!(
                visual_flags,
                ThemeDirtyFlags::VISUAL_UNIFORM,
                "{role:?} fill_token change must only set VISUAL_UNIFORM"
            );

            let mut geom = old.clone();
            let target = match role {
                SurfaceRole::Card => &mut geom.surfaces.card,
                SurfaceRole::Panel => &mut geom.surfaces.panel,
                SurfaceRole::Overlay => &mut geom.surfaces.overlay,
                SurfaceRole::Dialog => &mut geom.surfaces.dialog,
            };
            target.border_width = 2.0;
            let geom_flags = diff_resolved_theme(&old, &geom);
            assert_eq!(
                geom_flags,
                ThemeDirtyFlags::GEOMETRY_PAINT,
                "{role:?} border_width change must only set GEOMETRY_PAINT"
            );

            let mut pipe = old.clone();
            let target = match role {
                SurfaceRole::Card => &mut pipe.surfaces.card,
                SurfaceRole::Panel => &mut pipe.surfaces.panel,
                SurfaceRole::Overlay => &mut pipe.surfaces.overlay,
                SurfaceRole::Dialog => &mut pipe.surfaces.dialog,
            };
            target.effective_style = SurfaceStyle::Flat;
            let pipe_flags = diff_resolved_theme(&old, &pipe);
            assert_eq!(
                pipe_flags,
                ThemeDirtyFlags::PIPELINE_MATERIAL,
                "{role:?} style switch must only set PIPELINE_MATERIAL"
            );
            assert!(!pipe_flags.contains(ThemeDirtyFlags::LAYOUT_METRICS));
        }
    }

    #[test]
    fn native_widget_style_changes_map_precisely_to_visual_geometry_and_layout_bits() {
        let old = baseline_snapshot();

        for kind in ThemeWidgetKind::ALL {
            let mut color_changed = old.clone();
            let mut patch = ResolvedWidgetStylePatch::EMPTY;
            patch.bg = Some(Token::PRIMARY);
            patch.fg = Some(Token::ON_PRIMARY);
            patch.focus_ring = Some(Token::FOCUS_RING);
            color_changed.widgets.set(kind, patch);
            assert_eq!(
                diff_resolved_theme(&old, &color_changed),
                ThemeDirtyFlags::VISUAL_UNIFORM,
                "{kind:?} token color change must only set VISUAL_UNIFORM"
            );

            let mut radius_changed = old.clone();
            let mut geom_patch = ResolvedWidgetStylePatch::EMPTY;
            geom_patch.radius = Some(10.0);
            geom_patch.border_width = Some(1.5);
            radius_changed.widgets.set(kind, geom_patch);
            assert_eq!(
                diff_resolved_theme(&old, &radius_changed),
                ThemeDirtyFlags::GEOMETRY_PAINT,
                "{kind:?} radius/border_width change must only set GEOMETRY_PAINT"
            );

            let mut size_changed = old.clone();
            let mut layout_patch = ResolvedWidgetStylePatch::EMPTY;
            layout_patch.height = Some(36.0);
            size_changed.widgets.set(kind, layout_patch);
            assert_eq!(
                diff_resolved_theme(&old, &size_changed),
                ThemeDirtyFlags::LAYOUT_METRICS,
                "{kind:?} height change must only set LAYOUT_METRICS"
            );

            let mut pad_changed = old.clone();
            let mut pad_patch = ResolvedWidgetStylePatch::EMPTY;
            pad_patch.padding_x = Some(14.0);
            pad_changed.widgets.set(kind, pad_patch);
            assert_eq!(
                diff_resolved_theme(&old, &pad_changed),
                ThemeDirtyFlags::LAYOUT_METRICS,
                "{kind:?} padding_x change must only set LAYOUT_METRICS"
            );
        }
    }

    #[test]
    fn density_changes_set_only_layout_metrics() {
        let old = baseline_snapshot();

        let mut preset_changed = old.clone();
        preset_changed.density = crate::theme_file::ThemeDensityPreset::Compact.baseline();
        assert_eq!(
            diff_resolved_theme(&old, &preset_changed),
            ThemeDirtyFlags::LAYOUT_METRICS
        );

        let mut gap_changed = old.clone();
        gap_changed.density.section_gap = 20.0;
        assert_eq!(
            diff_resolved_theme(&old, &gap_changed),
            ThemeDirtyFlags::LAYOUT_METRICS
        );
    }
}
