use serde::{Deserialize, Serialize};
use unbound_math::corner::{
    CORNER_N_IOS_SQUIRCLE, CORNER_N_ROUND, CORNER_N_XIAOMI, canonicalize_corner_n,
    corner_n_to_css_k,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CornerPreset {
    Sharp,
    #[default]
    CssRound,
    XiaomiAlive,
    IosSquircle,
    Custom,
}

impl CornerPreset {
    pub const ALL: [Self; 5] = [
        Self::Sharp,
        Self::CssRound,
        Self::XiaomiAlive,
        Self::IosSquircle,
        Self::Custom,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sharp => "sharp",
            Self::CssRound => "css_round",
            Self::XiaomiAlive => "xiaomi_alive",
            Self::IosSquircle => "ios_squircle",
            Self::Custom => "custom",
        }
    }

    #[must_use]
    pub const fn n_hint(self) -> Option<f32> {
        match self {
            Self::Sharp | Self::Custom => None,
            Self::CssRound => Some(CORNER_N_ROUND),
            Self::XiaomiAlive => Some(CORNER_N_XIAOMI),
            Self::IosSquircle => Some(CORNER_N_IOS_SQUIRCLE),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CornerRadiusScale {
    None,
    Compact,
    #[default]
    Standard,
    Generous,
}

impl CornerRadiusScale {
    pub const ALL: [Self; 4] = [Self::None, Self::Compact, Self::Standard, Self::Generous];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Generous => "generous",
        }
    }

    #[must_use]
    pub const fn multiplier(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Compact => 0.75,
            Self::Standard => 1.0,
            Self::Generous => 1.5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum WindowCornerTier {
    DoNotRound,
    RoundSmall,
    #[default]
    Round,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CornerSettings {
    pub preset: CornerPreset,
    pub radius_scale: CornerRadiusScale,
    pub custom_n: f32,
}

impl Default for CornerSettings {
    fn default() -> Self {
        Self {
            preset: CornerPreset::CssRound,
            radius_scale: CornerRadiusScale::Standard,
            custom_n: CORNER_N_XIAOMI,
        }
    }
}

impl CornerSettings {
    #[must_use]
    pub const fn is_sharp(self) -> bool {
        matches!(self.preset, CornerPreset::Sharp)
            || matches!(self.radius_scale, CornerRadiusScale::None)
    }

    #[must_use]
    pub fn effective_n(self) -> f32 {
        let raw = match self.preset {
            CornerPreset::Sharp | CornerPreset::CssRound => CORNER_N_ROUND,
            CornerPreset::XiaomiAlive => CORNER_N_XIAOMI,
            CornerPreset::IosSquircle => CORNER_N_IOS_SQUIRCLE,
            CornerPreset::Custom => self.custom_n,
        };
        canonicalize_corner_n(raw)
    }

    #[must_use]
    pub const fn effective_radius_scale(self) -> f32 {
        if self.is_sharp() {
            0.0
        } else {
            self.radius_scale.multiplier()
        }
    }

    #[must_use]
    pub fn css_k(self) -> f32 {
        corner_n_to_css_k(self.effective_n())
    }

    #[must_use]
    pub const fn window_corner_tier(self) -> WindowCornerTier {
        if self.is_sharp() {
            WindowCornerTier::DoNotRound
        } else {
            match self.radius_scale {
                CornerRadiusScale::None => WindowCornerTier::DoNotRound,
                CornerRadiusScale::Compact => WindowCornerTier::RoundSmall,
                CornerRadiusScale::Standard | CornerRadiusScale::Generous => {
                    WindowCornerTier::Round
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CornerRole {
    #[default]
    Control,
    Card,
    Nav,
    Capsule,
    ItemSelected,
    Overlay,
    Dialog,
    Badge,
    Tooltip,
    Pill,
}

impl CornerRole {
    pub const ALL: [Self; 10] = [
        Self::Control,
        Self::Card,
        Self::Nav,
        Self::Capsule,
        Self::ItemSelected,
        Self::Overlay,
        Self::Dialog,
        Self::Badge,
        Self::Tooltip,
        Self::Pill,
    ];

    #[must_use]
    pub const fn base_radius(self) -> f32 {
        match self {
            Self::Control
            | Self::Card
            | Self::Nav
            | Self::ItemSelected
            | Self::Badge
            | Self::Tooltip => 4.0,
            Self::Capsule | Self::Overlay | Self::Dialog => 8.0,
            Self::Pill => 9999.0,
        }
    }

    #[must_use]
    pub const fn is_exempt(self) -> bool {
        matches!(self, Self::Pill)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum CornerOverride {
    #[default]
    Inherit,
    Exempt,
    Role(CornerRole),
    Custom {
        radii: [f32; 4],
        corner_n: Option<f32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedCorner {
    pub radii: [f32; 4],
    pub corner_n: f32,
    pub exempt: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CornerContext {
    pub settings: CornerSettings,
}

impl CornerContext {
    #[must_use]
    pub const fn new(settings: CornerSettings) -> Self {
        Self { settings }
    }

    #[must_use]
    pub fn resolve_role(self, role: CornerRole) -> ResolvedCorner {
        self.resolve_radii([role.base_radius(); 4], role.is_exempt())
    }

    #[must_use]
    pub fn resolve_override(
        self,
        base_role: CornerRole,
        override_spec: CornerOverride,
    ) -> ResolvedCorner {
        match override_spec {
            CornerOverride::Inherit => self.resolve_role(base_role),
            CornerOverride::Exempt => self.resolve_radii([base_role.base_radius(); 4], true),
            CornerOverride::Role(role) => self.resolve_role(role),
            CornerOverride::Custom { radii, corner_n } => ResolvedCorner {
                radii: [
                    sanitize_radius(radii[0]),
                    sanitize_radius(radii[1]),
                    sanitize_radius(radii[2]),
                    sanitize_radius(radii[3]),
                ],
                corner_n: corner_n
                    .map_or_else(|| self.settings.effective_n(), canonicalize_corner_n),
                exempt: true,
            },
        }
    }

    #[must_use]
    pub fn resolve_radius(self, radius: f32, exempt: bool) -> f32 {
        let safe = sanitize_radius(radius);
        if exempt {
            safe
        } else {
            let scaled = safe * self.settings.effective_radius_scale();
            if scaled.is_finite() { scaled } else { f32::MAX }
        }
    }

    #[must_use]
    pub fn apply_to_radii(self, radii: [f32; 4], exempt: bool) -> [f32; 4] {
        [
            self.resolve_radius(radii[0], exempt),
            self.resolve_radius(radii[1], exempt),
            self.resolve_radius(radii[2], exempt),
            self.resolve_radius(radii[3], exempt),
        ]
    }

    #[must_use]
    pub fn resolve_radii(self, base_radii: [f32; 4], exempt: bool) -> ResolvedCorner {
        let radii = self.apply_to_radii(base_radii, exempt);
        let corner_n = if exempt {
            CORNER_N_ROUND
        } else {
            self.settings.effective_n()
        };
        ResolvedCorner {
            radii,
            corner_n,
            exempt,
        }
    }
    #[must_use]
    pub fn resolve_concentric_inner_radii(
        self,
        outer_rect: [f32; 4],
        outer_base_radii: [f32; 4],
        child_rect: [f32; 4],
        fallback_base_radii: [f32; 4],
    ) -> ResolvedCorner {
        if self.settings.is_sharp() {
            return ResolvedCorner {
                radii: [0.0; 4],
                corner_n: self.settings.effective_n(),
                exempt: false,
            };
        }
        let outer_scaled = self.apply_to_radii(outer_base_radii, false);
        self.resolve_concentric_inner_from_scaled(
            outer_rect,
            outer_scaled,
            child_rect,
            fallback_base_radii,
        )
    }

    #[must_use]
    pub fn resolve_concentric_inner_from_scaled(
        self,
        outer_rect: [f32; 4],
        outer_scaled_radii: [f32; 4],
        child_rect: [f32; 4],
        fallback_base_radii: [f32; 4],
    ) -> ResolvedCorner {
        if self.settings.is_sharp() {
            return ResolvedCorner {
                radii: [0.0; 4],
                corner_n: self.settings.effective_n(),
                exempt: false,
            };
        }
        let fallback_scaled = self.apply_to_radii(fallback_base_radii, false);
        let radii =
            concentric_inner_radii(outer_rect, outer_scaled_radii, child_rect, fallback_scaled);
        ResolvedCorner {
            radii,
            corner_n: self.settings.effective_n(),
            exempt: false,
        }
    }
}

#[must_use]
pub fn concentric_inner_radius(outer_radius: f32, total_inset: f32) -> f32 {
    if !outer_radius.is_finite() || outer_radius <= 0.0 || !total_inset.is_finite() {
        return 0.0;
    }
    let inset = total_inset.max(0.0);
    (outer_radius - inset).max(0.0)
}

#[must_use]
pub fn concentric_inner_radius_from_gap(outer_radius: f32, gap_h: f32, gap_v: f32) -> f32 {
    if !outer_radius.is_finite() || outer_radius <= 0.0 || !gap_h.is_finite() || !gap_v.is_finite()
    {
        return 0.0;
    }
    let gap = gap_h.max(0.0).max(gap_v.max(0.0));
    (outer_radius - gap).max(0.0)
}

#[must_use]
pub fn concentric_inner_radii(
    outer_rect: [f32; 4],
    outer_radii: [f32; 4],
    child_rect: [f32; 4],
    fallback: [f32; 4],
) -> [f32; 4] {
    let safe_fallback = [
        sanitize_radius(fallback[0]),
        sanitize_radius(fallback[1]),
        sanitize_radius(fallback[2]),
        sanitize_radius(fallback[3]),
    ];
    let [ox, oy, ow, oh] = outer_rect;
    let [cx, cy, cw, ch] = child_rect;
    if !ox.is_finite()
        || !oy.is_finite()
        || !ow.is_finite()
        || !oh.is_finite()
        || !cx.is_finite()
        || !cy.is_finite()
        || !cw.is_finite()
        || !ch.is_finite()
        || ow <= 0.0
        || oh <= 0.0
        || cw <= 0.0
        || ch <= 0.0
    {
        return safe_fallback;
    }

    let gap_left = cx - ox;
    let gap_top = cy - oy;
    let gap_right = (ox + ow) - (cx + cw);
    let gap_bottom = (oy + oh) - (cy + ch);
    let corner_gaps = [
        (gap_left, gap_top),
        (gap_right, gap_top),
        (gap_right, gap_bottom),
        (gap_left, gap_bottom),
    ];

    let mut result = [0.0; 4];
    for i in 0..4 {
        let r_out = sanitize_radius(outer_radii[i]);
        let (gap_h, gap_v) = corner_gaps[i];
        if r_out > 0.0
            && gap_h.is_finite()
            && gap_v.is_finite()
            && gap_h >= 0.0
            && gap_v >= 0.0
            && gap_h < r_out
            && gap_v < r_out
        {
            result[i] = (r_out - gap_h.max(gap_v)).max(0.0);
        } else {
            result[i] = safe_fallback[i];
        }
    }
    result
}

#[inline]
fn sanitize_radius(radius: f32) -> f32 {
    if radius.is_finite() && radius > 0.0 {
        radius
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::corner::{
        CORNER_N_IOS_SQUIRCLE, CORNER_N_ROUND, CORNER_N_XIAOMI, canonicalize_corner_n,
    };

    use super::{
        CornerContext, CornerOverride, CornerPreset, CornerRadiusScale, CornerRole, CornerSettings,
        WindowCornerTier, concentric_inner_radii, concentric_inner_radius,
        concentric_inner_radius_from_gap,
    };

    #[test]
    fn serde_default_deserializes_empty_and_partial_objects() {
        let empty: CornerSettings =
            serde_json::from_str("{}").expect("empty json must deserialize");
        assert_eq!(empty, CornerSettings::default());
        assert_eq!(empty.preset, CornerPreset::CssRound);
        assert_eq!(empty.radius_scale, CornerRadiusScale::Standard);
        assert!((empty.custom_n - CORNER_N_XIAOMI).abs() < f32::EPSILON);

        let partial: CornerSettings = serde_json::from_str(r#"{"preset":"IosSquircle"}"#)
            .expect("partial json must deserialize");
        assert_eq!(partial.preset, CornerPreset::IosSquircle);
        assert_eq!(partial.radius_scale, CornerRadiusScale::Standard);
        assert!((partial.custom_n - CORNER_N_XIAOMI).abs() < f32::EPSILON);

        let roundtrip_json = serde_json::to_string(&partial).expect("must serialize");
        let roundtrip: CornerSettings =
            serde_json::from_str(&roundtrip_json).expect("must deserialize roundtrip");
        assert_eq!(roundtrip, partial);
    }

    #[test]
    fn preset_and_scale_resolve_radii_and_exponents() {
        let default_ctx = CornerContext::default();
        let card = default_ctx.resolve_role(CornerRole::Card);
        assert_eq!(card.radii, [4.0; 4]);
        assert!((card.corner_n - CORNER_N_ROUND).abs() < 1e-6);
        assert!(!card.exempt);

        let xiaomi_ctx = CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Generous,
            custom_n: 3.0,
        });
        let overlay = xiaomi_ctx.resolve_role(CornerRole::Overlay);
        assert_eq!(overlay.radii, [12.0; 4]);
        assert!((overlay.corner_n - CORNER_N_XIAOMI).abs() < 1e-6);
        assert!(!overlay.exempt);

        let pill = xiaomi_ctx.resolve_role(CornerRole::Pill);
        assert_eq!(pill.radii, [9999.0; 4]);
        assert!((pill.corner_n - CORNER_N_ROUND).abs() < 1e-6);
        assert!(pill.exempt);

        let sharp_ctx = CornerContext::new(CornerSettings {
            preset: CornerPreset::Sharp,
            radius_scale: CornerRadiusScale::Generous,
            custom_n: 4.5,
        });
        assert!(sharp_ctx.settings.is_sharp());
        assert_eq!(sharp_ctx.settings.effective_radius_scale(), 0.0);
        assert_eq!(sharp_ctx.resolve_role(CornerRole::Control).radii, [0.0; 4]);
        assert_eq!(sharp_ctx.resolve_role(CornerRole::Pill).radii, [9999.0; 4]);

        let custom_settings = CornerSettings {
            preset: CornerPreset::Custom,
            radius_scale: CornerRadiusScale::Compact,
            custom_n: 5.2,
        };
        assert!((custom_settings.effective_n() - canonicalize_corner_n(5.2)).abs() < 1e-6);
        let custom_ctx = CornerContext::new(custom_settings);
        assert_eq!(custom_ctx.resolve_role(CornerRole::Dialog).radii, [6.0; 4]);
        assert!((custom_settings.css_k() - custom_settings.effective_n().log2()).abs() < 1e-5);
    }

    #[test]
    fn window_corner_tier_maps_all_presets_and_scales() {
        for scale in CornerRadiusScale::ALL {
            let settings = CornerSettings {
                preset: CornerPreset::Sharp,
                radius_scale: scale,
                custom_n: 3.0,
            };
            assert_eq!(settings.window_corner_tier(), WindowCornerTier::DoNotRound);
        }

        for preset in [
            CornerPreset::CssRound,
            CornerPreset::XiaomiAlive,
            CornerPreset::IosSquircle,
            CornerPreset::Custom,
        ] {
            let cases = [
                (CornerRadiusScale::None, WindowCornerTier::DoNotRound),
                (CornerRadiusScale::Compact, WindowCornerTier::RoundSmall),
                (CornerRadiusScale::Standard, WindowCornerTier::Round),
                (CornerRadiusScale::Generous, WindowCornerTier::Round),
            ];
            for (scale, expected) in cases {
                let settings = CornerSettings {
                    preset,
                    radius_scale: scale,
                    custom_n: 3.5,
                };
                assert_eq!(
                    settings.window_corner_tier(),
                    expected,
                    "preset={preset:?}, scale={scale:?} must map to {expected:?}"
                );
            }
        }
    }

    #[test]
    fn corner_override_and_preset_hints_work_as_expected() {
        assert_eq!(CornerPreset::Sharp.n_hint(), None);
        assert_eq!(CornerPreset::CssRound.n_hint(), Some(CORNER_N_ROUND));
        assert_eq!(CornerPreset::XiaomiAlive.n_hint(), Some(CORNER_N_XIAOMI));
        assert_eq!(
            CornerPreset::IosSquircle.n_hint(),
            Some(CORNER_N_IOS_SQUIRCLE)
        );
        assert_eq!(CornerPreset::Custom.n_hint(), None);

        let ctx = CornerContext::new(CornerSettings {
            preset: CornerPreset::IosSquircle,
            radius_scale: CornerRadiusScale::Compact,
            custom_n: 3.0,
        });

        let inherited = ctx.resolve_override(CornerRole::Card, CornerOverride::Inherit);
        assert_eq!(inherited.radii, [3.0; 4]);
        assert!((inherited.corner_n - CORNER_N_IOS_SQUIRCLE).abs() < 1e-6);

        let exempt = ctx.resolve_override(CornerRole::Card, CornerOverride::Exempt);
        assert_eq!(exempt.radii, [4.0; 4]);
        assert!((exempt.corner_n - CORNER_N_ROUND).abs() < 1e-6);
        assert!(exempt.exempt);

        let role_override =
            ctx.resolve_override(CornerRole::Card, CornerOverride::Role(CornerRole::Overlay));
        assert_eq!(role_override.radii, [6.0; 4]);

        let custom_override = ctx.resolve_override(
            CornerRole::Card,
            CornerOverride::Custom {
                radii: [10.0, 0.0, -2.0, f32::NAN],
                corner_n: Some(CORNER_N_XIAOMI),
            },
        );
        assert_eq!(custom_override.radii, [10.0, 0.0, 0.0, 0.0]);
        assert!((custom_override.corner_n - CORNER_N_XIAOMI).abs() < 1e-6);
        assert!(custom_override.exempt);
    }

    #[test]
    fn concentric_scalar_helpers_clamp_and_avoid_double_stroke_subtraction() {
        assert_eq!(concentric_inner_radius(8.0, 4.0), 4.0);
        assert_eq!(concentric_inner_radius(8.0, 10.0), 0.0);
        assert_eq!(concentric_inner_radius(8.0, -3.0), 8.0);
        assert_eq!(concentric_inner_radius(-4.0, 1.0), 0.0);
        assert_eq!(concentric_inner_radius(f32::NAN, 2.0), 0.0);
        assert_eq!(concentric_inner_radius(8.0, f32::NAN), 0.0);
        assert_eq!(concentric_inner_radius(8.0, f32::INFINITY), 0.0);
        assert_eq!(concentric_inner_radius(f32::INFINITY, 2.0), 0.0);

        assert_eq!(concentric_inner_radius_from_gap(8.0, 4.0, 4.0), 4.0);
        assert_eq!(concentric_inner_radius_from_gap(8.0, 2.0, 5.0), 3.0);
        assert_eq!(concentric_inner_radius_from_gap(8.0, 10.0, 3.0), 0.0);
        assert_eq!(concentric_inner_radius_from_gap(8.0, -1.0, 3.0), 5.0);
        assert_eq!(concentric_inner_radius_from_gap(8.0, f32::NAN, 2.0), 0.0);
        assert_eq!(
            concentric_inner_radius_from_gap(8.0, 2.0, f32::NEG_INFINITY),
            0.0
        );
    }

    #[test]
    fn concentric_inner_radii_evaluates_each_corner_quadrant_independently() {
        let outer = [0.0, 0.0, 200.0, 120.0];
        let outer_r = [8.0; 4];
        let fallback = [4.0; 4];

        let first_item = [4.0, 4.0, 192.0, 28.0];
        assert_eq!(
            concentric_inner_radii(outer, outer_r, first_item, fallback),
            [4.0, 4.0, 4.0, 4.0]
        );
        let first_item_tight = [3.0, 3.0, 194.0, 28.0];
        assert_eq!(
            concentric_inner_radii(outer, outer_r, first_item_tight, fallback),
            [5.0, 5.0, 4.0, 4.0]
        );

        let middle_item = [4.0, 40.0, 192.0, 32.0];
        assert_eq!(
            concentric_inner_radii(outer, outer_r, middle_item, [2.0; 4]),
            [2.0; 4]
        );

        let dialog_child = [24.0, 24.0, 152.0, 72.0];
        assert_eq!(
            concentric_inner_radii(outer, outer_r, dialog_child, [3.0; 4]),
            [3.0; 4]
        );

        let asym_child = [2.0, 5.0, 192.0, 113.0];
        assert_eq!(
            concentric_inner_radii(outer, outer_r, asym_child, fallback),
            [3.0, 2.0, 2.0, 6.0]
        );

        let overflow_child = [-2.0, 2.0, 200.0, 30.0];
        assert_eq!(
            concentric_inner_radii(outer, outer_r, overflow_child, [1.5; 4]),
            [1.5, 6.0, 1.5, 1.5]
        );
        assert_eq!(
            concentric_inner_radii(outer, outer_r, [f32::NAN, 0.0, 10.0, 10.0], [1.0; 4]),
            [1.0; 4]
        );
    }

    #[test]
    fn corner_context_concentric_resolution_covers_all_scales_and_preserves_curvature() {
        let outer = [0.0, 0.0, 200.0, 100.0];
        let child = [3.0, 3.0, 194.0, 28.0];
        let outer_base = [8.0; 4];
        let fallback_base = [4.0; 4];

        for (preset, scale) in [
            (CornerPreset::Sharp, CornerRadiusScale::Generous),
            (CornerPreset::XiaomiAlive, CornerRadiusScale::None),
        ] {
            let ctx = CornerContext::new(CornerSettings {
                preset,
                radius_scale: scale,
                custom_n: 3.0,
            });
            let resolved =
                ctx.resolve_concentric_inner_radii(outer, outer_base, child, fallback_base);
            assert_eq!(resolved.radii, [0.0; 4]);
            assert!(!resolved.exempt);
        }

        let compact = CornerContext::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Compact,
            custom_n: 3.0,
        });
        let r_compact =
            compact.resolve_concentric_inner_radii(outer, outer_base, child, fallback_base);
        assert_eq!(r_compact.radii, [3.0, 3.0, 3.0, 3.0]);
        assert!((r_compact.corner_n - CORNER_N_XIAOMI).abs() < 1e-6);

        let standard = CornerContext::new(CornerSettings {
            preset: CornerPreset::CssRound,
            radius_scale: CornerRadiusScale::Standard,
            custom_n: 3.0,
        });
        let r_std =
            standard.resolve_concentric_inner_radii(outer, outer_base, child, fallback_base);
        assert_eq!(r_std.radii, [5.0, 5.0, 4.0, 4.0]);
        assert!((r_std.corner_n - CORNER_N_ROUND).abs() < 1e-6);

        let generous = CornerContext::new(CornerSettings {
            preset: CornerPreset::IosSquircle,
            radius_scale: CornerRadiusScale::Generous,
            custom_n: 3.0,
        });
        let r_gen =
            generous.resolve_concentric_inner_radii(outer, outer_base, child, fallback_base);
        assert_eq!(r_gen.radii, [9.0, 9.0, 6.0, 6.0]);
        assert!((r_gen.corner_n - CORNER_N_IOS_SQUIRCLE).abs() < 1e-6);
        assert!(!r_gen.exempt);

        let r_from_scaled =
            generous.resolve_concentric_inner_from_scaled(outer, [12.0; 4], child, fallback_base);
        assert_eq!(r_from_scaled.radii, [9.0, 9.0, 6.0, 6.0]);
        assert!((r_from_scaled.corner_n - CORNER_N_IOS_SQUIRCLE).abs() < 1e-6);

        let overflow_radius = generous.resolve_radius(f32::MAX, false);
        assert!(overflow_radius.is_finite() && overflow_radius > 0.0);
    }
}
