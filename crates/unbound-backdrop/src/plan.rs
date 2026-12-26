use crate::mica::{DEFAULT_MAX_WIDTH, DEFAULT_SIGMA};
use crate::selection::{
    BackdropCapabilities, BackdropSelection, BackdropSource, FallbackReason, MaterialKind,
    UnavailableReason, resolve_combination,
};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    #[must_use]
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    #[must_use]
    pub const fn right(&self) -> i32 {
        let sum = (self.x as i64) + (self.width as i64);
        if sum > i32::MAX as i64 {
            i32::MAX
        } else {
            sum as i32
        }
    }

    #[must_use]
    pub const fn bottom(&self) -> i32 {
        let sum = (self.y as i64) + (self.height as i64);
        if sum > i32::MAX as i64 {
            i32::MAX
        } else {
            sum as i32
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UvRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl UvRect {
    pub const FULL: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };

    #[must_use]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl Default for UvRect {
    fn default() -> Self {
        Self::FULL
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum BackdropCompositeAlpha {
    #[default]
    Opaque,
    PreMultiplied,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum DwmMaterial {
    #[default]
    None,
    System,
    Mica,
    MicaAlt,
    Acrylic,
    Immersive,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum MaterialChannel {
    #[default]
    None,
    Dwm(DwmMaterial),
    AccentPolicy,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct MaterialRequest {
    pub kind: MaterialKind,
    pub channel: MaterialChannel,
}

pub const MATERIAL_REQUEST_TABLE: [MaterialRequest; MaterialKind::ALL.len()] = [
    MaterialRequest {
        kind: MaterialKind::None,
        channel: MaterialChannel::None,
    },
    MaterialRequest {
        kind: MaterialKind::FollowSystem,
        channel: MaterialChannel::Dwm(DwmMaterial::System),
    },
    MaterialRequest {
        kind: MaterialKind::Mica,
        channel: MaterialChannel::Dwm(DwmMaterial::Mica),
    },
    MaterialRequest {
        kind: MaterialKind::MicaAlt,
        channel: MaterialChannel::Dwm(DwmMaterial::MicaAlt),
    },
    MaterialRequest {
        kind: MaterialKind::Acrylic,
        channel: MaterialChannel::Dwm(DwmMaterial::Acrylic),
    },
    MaterialRequest {
        kind: MaterialKind::Immersive,
        channel: MaterialChannel::None,
    },
    MaterialRequest {
        kind: MaterialKind::AcrylicTint,
        channel: MaterialChannel::AccentPolicy,
    },
];

#[must_use]
pub fn material_channel(material: MaterialKind) -> MaterialChannel {
    let idx = material.index();
    if let Some(row) = MATERIAL_REQUEST_TABLE.get(idx) {
        if row.kind == material {
            return row.channel;
        }
    }
    MATERIAL_REQUEST_TABLE
        .iter()
        .find(|row| row.kind == material)
        .map_or(MaterialChannel::None, |row| row.channel)
}

#[must_use]
pub fn system_material_request(material: MaterialKind) -> Option<DwmMaterial> {
    match material_channel(material) {
        MaterialChannel::Dwm(material) => Some(material),
        MaterialChannel::None | MaterialChannel::AccentPolicy => None,
    }
}

pub const DEFAULT_ACRYLIC_TINT_ARGB: u32 = 0xCC1F1F1F;

pub const DEFAULT_BACKDROP_STRENGTH: f32 = 1.0;

#[must_use]
pub fn sanitize_backdrop_strength(strength: f32) -> f32 {
    if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        DEFAULT_BACKDROP_STRENGTH
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AcrylicTintPreset {
    pub name: &'static str,
    pub argb: u32,
}

pub const ACRYLIC_TINT_PRESETS: [AcrylicTintPreset; 3] = [
    AcrylicTintPreset {
        name: "Neutral",
        argb: DEFAULT_ACRYLIC_TINT_ARGB,
    },
    AcrylicTintPreset {
        name: "Light",
        argb: 0xCCF0F0F0,
    },
    AcrylicTintPreset {
        name: "Accent",
        argb: 0xD0D77800,
    },
];

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct WallpaperTexture {
    pub width: u32,
    pub height: u32,
    pub screen_width: u32,
    pub screen_height: u32,
    pub dpi_scale: f32,
    pub max_width: u32,
    pub sigma: f32,
    pub dark: bool,
    pub material: MaterialKind,
}

impl WallpaperTexture {
    #[must_use]
    pub const fn effective_max_width(&self) -> u32 {
        if self.max_width == 0 {
            DEFAULT_MAX_WIDTH
        } else {
            self.max_width
        }
    }

    #[must_use]
    pub fn effective_sigma(&self) -> f32 {
        if self.sigma.is_finite() && self.sigma > 0.0 {
            self.sigma
        } else {
            0.0
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct BackdropInputs {
    pub selection: BackdropSelection,
    pub windows_build: Option<u32>,
    pub premultiplied_alpha_supported: bool,
    pub accent_policy_export: bool,
    pub accent_tint_argb: u32,
    pub window_screen_rect: Option<PixelRect>,
    pub primary_screen_rect: Option<PixelRect>,
    pub primary_screen_scale: f32,
    pub dark: bool,
    pub self_drawn_ready: bool,
    pub strength: f32,
    pub window_active: bool,
}

impl Default for BackdropInputs {
    fn default() -> Self {
        Self {
            selection: BackdropSelection::new(MaterialKind::None, BackdropSource::Auto),
            windows_build: None,
            premultiplied_alpha_supported: false,
            accent_policy_export: false,
            accent_tint_argb: DEFAULT_ACRYLIC_TINT_ARGB,
            window_screen_rect: None,
            primary_screen_rect: None,
            primary_screen_scale: 1.0,
            dark: false,
            self_drawn_ready: false,
            strength: DEFAULT_BACKDROP_STRENGTH,
            window_active: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BackdropPlan {
    pub material_kind: MaterialKind,
    pub source: BackdropSource,
    pub fallback: Option<FallbackReason>,
    pub unavailable: Option<UnavailableReason>,
    pub composition: BackdropCompositeAlpha,
    pub clear_alpha: f32,
    pub self_drawn_opacity: f32,
    pub root_background_transparent: bool,
    pub material: DwmMaterial,
    pub accent_tint: Option<u32>,
    pub texture: Option<WallpaperTexture>,
    pub uv: UvRect,
}

impl Default for BackdropPlan {
    fn default() -> Self {
        Self {
            material_kind: MaterialKind::None,
            source: BackdropSource::Auto,
            fallback: None,
            unavailable: None,
            composition: BackdropCompositeAlpha::Opaque,
            clear_alpha: 1.0,
            self_drawn_opacity: 0.0,
            root_background_transparent: false,
            material: DwmMaterial::None,
            accent_tint: None,
            texture: None,
            uv: UvRect::FULL,
        }
    }
}

impl BackdropPlan {
    #[must_use]
    pub const fn transparent(premultiplied_alpha_supported: bool) -> Self {
        let (composition, clear_alpha) = if premultiplied_alpha_supported {
            (BackdropCompositeAlpha::PreMultiplied, 0.0)
        } else {
            (BackdropCompositeAlpha::Opaque, 1.0)
        };
        Self {
            material_kind: MaterialKind::None,
            source: BackdropSource::Native,
            fallback: None,
            unavailable: None,
            composition,
            clear_alpha,
            self_drawn_opacity: 0.0,
            root_background_transparent: premultiplied_alpha_supported,
            material: DwmMaterial::None,
            accent_tint: None,
            texture: None,
            uv: UvRect::FULL,
        }
    }

    #[must_use]
    pub fn derive(inputs: BackdropInputs) -> Self {
        let caps = BackdropCapabilities {
            windows_build: inputs.windows_build,
            premultiplied_alpha_supported: inputs.premultiplied_alpha_supported,
            accent_policy_export: inputs.accent_policy_export,
        };
        let combination = resolve_combination(inputs.selection, &caps);
        let has_backdrop = combination.material != MaterialKind::None;
        let native = has_backdrop && combination.source == BackdropSource::Native;
        let self_drawn = has_backdrop && combination.source == BackdropSource::SelfDrawn;
        let composition = if caps.baseline_native_available() {
            BackdropCompositeAlpha::PreMultiplied
        } else {
            BackdropCompositeAlpha::Opaque
        };
        let texture = if self_drawn {
            wallpaper_texture(inputs, combination.material)
        } else {
            None
        };
        let channel = if native {
            material_channel(combination.material)
        } else {
            MaterialChannel::None
        };
        let request = match channel {
            MaterialChannel::Dwm(material) => Some(material),
            MaterialChannel::None | MaterialChannel::AccentPolicy => None,
        };
        let has_system_request = matches!(
            channel,
            MaterialChannel::Dwm(_) | MaterialChannel::AccentPolicy
        );
        let material = request.unwrap_or(DwmMaterial::None);
        let accent_tint = if channel == MaterialChannel::AccentPolicy {
            Some(inputs.accent_tint_argb)
        } else {
            None
        };
        let strength = sanitize_backdrop_strength(inputs.strength);
        let clear_alpha = if !has_system_request
            || (channel == MaterialChannel::AccentPolicy && !inputs.window_active)
        {
            1.0
        } else {
            (1.0 - strength).clamp(0.0, 1.0)
        };
        let self_drawn_opacity = if self_drawn && inputs.window_active {
            strength
        } else {
            0.0
        };
        Self {
            material_kind: combination.material,
            source: combination.source,
            fallback: combination.fallback,
            unavailable: combination.unavailable,
            composition,
            clear_alpha,
            self_drawn_opacity,
            root_background_transparent: clear_alpha < 0.999
                || (self_drawn && inputs.self_drawn_ready && self_drawn_opacity > 0.001),
            material,
            accent_tint,
            texture,
            uv: sample_uv(inputs.window_screen_rect, inputs.primary_screen_rect),
        }
    }
}

fn wallpaper_texture(inputs: BackdropInputs, material: MaterialKind) -> Option<WallpaperTexture> {
    let window = inputs.window_screen_rect?;
    let screen = inputs.primary_screen_rect?;
    if window.is_empty() || screen.is_empty() {
        return None;
    }
    Some(WallpaperTexture {
        width: screen.width.max(1),
        height: screen.height.max(1),
        screen_width: screen.width.max(1),
        screen_height: screen.height.max(1),
        dpi_scale: if inputs.primary_screen_scale.is_finite() && inputs.primary_screen_scale > 0.0 {
            inputs.primary_screen_scale
        } else {
            1.0
        },
        max_width: DEFAULT_MAX_WIDTH,
        sigma: DEFAULT_SIGMA,
        dark: inputs.dark,
        material,
    })
}

#[must_use]
pub fn sample_uv(window: Option<PixelRect>, screen: Option<PixelRect>) -> UvRect {
    let (Some(window), Some(screen)) = (window, screen) else {
        return UvRect::FULL;
    };
    if window.is_empty() || screen.is_empty() {
        return UvRect::FULL;
    }
    let win_left = i64::from(window.x);
    let win_top = i64::from(window.y);
    let win_right = win_left + i64::from(window.width);
    let win_bottom = win_top + i64::from(window.height);

    let scr_left = i64::from(screen.x);
    let scr_top = i64::from(screen.y);
    let scr_right = scr_left + i64::from(screen.width);
    let scr_bottom = scr_top + i64::from(screen.height);

    let left = win_left.max(scr_left);
    let top = win_top.max(scr_top);
    let right = win_right.min(scr_right);
    let bottom = win_bottom.min(scr_bottom);
    if right <= left || bottom <= top {
        return UvRect::FULL;
    }
    let inv_w = 1.0 / f64::from(screen.width);
    let inv_h = 1.0 / f64::from(screen.height);
    let u = (((left - scr_left) as f64) * inv_w).clamp(0.0, 1.0) as f32;
    let v = (((top - scr_top) as f64) * inv_h).clamp(0.0, 1.0) as f32;
    let w = (((right - left) as f64) * inv_w).clamp(0.0, 1.0) as f32;
    let h = (((bottom - top) as f64) * inv_h).clamp(0.0, 1.0) as f32;
    if u.is_finite() && v.is_finite() && w.is_finite() && h.is_finite() {
        UvRect::new(u, v, w, h)
    } else {
        UvRect::FULL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: PixelRect = PixelRect::new(0, 0, 1920, 1080);

    const CAPABILITIES: [(Option<u32>, bool); 10] = [
        (None, true),
        (None, false),
        (Some(22620), true),
        (Some(22620), false),
        (Some(22621), true),
        (Some(22621), false),
        (Some(26100), true),
        (Some(26100), false),
        (Some(26101), true),
        (Some(26101), false),
    ];

    fn inputs(
        selection: BackdropSelection,
        build: Option<u32>,
        premultiplied: bool,
    ) -> BackdropInputs {
        BackdropInputs {
            selection,
            windows_build: build,
            premultiplied_alpha_supported: premultiplied,
            accent_policy_export: true,
            accent_tint_argb: DEFAULT_ACRYLIC_TINT_ARGB,
            window_screen_rect: Some(PixelRect::new(480, 270, 960, 540)),
            primary_screen_rect: Some(SCREEN),
            primary_screen_scale: 1.5,
            dark: false,
            self_drawn_ready: false,
            strength: DEFAULT_BACKDROP_STRENGTH,
            window_active: true,
        }
    }

    fn native_baseline(build: Option<u32>, premultiplied: bool) -> bool {
        BackdropCapabilities {
            windows_build: build,
            premultiplied_alpha_supported: premultiplied,
            accent_policy_export: false,
        }
        .baseline_native_available()
    }

    fn expected_system_request(material: MaterialKind) -> Option<DwmMaterial> {
        match material {
            MaterialKind::None => None,
            MaterialKind::FollowSystem => Some(DwmMaterial::System),
            MaterialKind::Mica => Some(DwmMaterial::Mica),
            MaterialKind::MicaAlt => Some(DwmMaterial::MicaAlt),
            MaterialKind::Acrylic => Some(DwmMaterial::Acrylic),
            MaterialKind::Immersive => None,
            MaterialKind::AcrylicTint => None,
        }
    }

    #[test]
    fn the_default_choice_keeps_its_original_effects() {
        let native = BackdropPlan::derive(inputs(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::Auto),
            Some(26100),
            true,
        ));
        assert_eq!(native.material_kind, MaterialKind::Mica);
        assert_eq!(native.source, BackdropSource::Native);
        assert_eq!(native.clear_alpha, 0.0);
        assert_eq!(native.material, DwmMaterial::Mica);
        assert!(native.root_background_transparent);
        assert!(native.texture.is_none());
        assert_eq!(native.fallback, None);
        assert_eq!(native.unavailable, None);

        let fallback = BackdropPlan::derive(inputs(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::Native),
            Some(19045),
            true,
        ));
        assert_eq!(fallback.material_kind, MaterialKind::Mica);
        assert_eq!(fallback.source, BackdropSource::SelfDrawn);
        assert_eq!(fallback.clear_alpha, 1.0);
        assert_eq!(fallback.material, DwmMaterial::None);
        assert!(!fallback.root_background_transparent);
        assert!(fallback.texture.is_some());
        assert_eq!(fallback.fallback, None);
        assert_eq!(
            fallback.unavailable,
            Some(UnavailableReason::BuildTooLow { required: 22621 }),
            "an explicit native choice must report the capability shortfall"
        );

        let self_drawn = BackdropPlan::derive(inputs(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            Some(26100),
            true,
        ));
        assert_eq!(self_drawn.source, BackdropSource::SelfDrawn);
        assert_eq!(self_drawn.clear_alpha, 1.0);
        assert_eq!(self_drawn.material, DwmMaterial::None);
        assert!(self_drawn.texture.is_some());
        assert_eq!(self_drawn.fallback, None);
        assert_eq!(self_drawn.unavailable, None);

        let off = BackdropPlan::derive(inputs(
            BackdropSelection::new(MaterialKind::None, BackdropSource::Auto),
            Some(26100),
            true,
        ));
        assert_eq!(off.material_kind, MaterialKind::None);
        assert_eq!(off.clear_alpha, 1.0);
        assert_eq!(off.material, DwmMaterial::None);
        assert!(!off.root_background_transparent);
        assert!(off.texture.is_none());
    }

    #[test]
    fn every_combination_produces_a_complete_plan() {
        let mut checked = 0usize;
        for material in MaterialKind::ALL {
            for source in BackdropSource::ALL {
                for (build, premultiplied) in CAPABILITIES {
                    let selection = BackdropSelection::new(material, source);
                    let mut input = inputs(selection, build, premultiplied);
                    let plan = BackdropPlan::derive(input);
                    let combination = resolve_combination(
                        selection,
                        &BackdropCapabilities {
                            windows_build: build,
                            premultiplied_alpha_supported: premultiplied,
                            accent_policy_export: true,
                        },
                    );
                    assert_eq!(
                        plan.material_kind, combination.material,
                        "material {material:?} source {source:?} must keep the effective material"
                    );
                    assert_eq!(
                        plan.source, combination.source,
                        "material {material:?} source {source:?} must keep the effective source"
                    );
                    assert_eq!(
                        plan.fallback, combination.fallback,
                        "material {material:?} source {source:?} must keep the fallback reason"
                    );
                    assert_eq!(
                        plan.unavailable, combination.unavailable,
                        "material {material:?} source {source:?} must keep the unavailable reason"
                    );
                    let native = combination.material != MaterialKind::None
                        && combination.source == BackdropSource::Native;
                    let self_drawn = combination.material != MaterialKind::None
                        && combination.source == BackdropSource::SelfDrawn;
                    let request = if native {
                        expected_system_request(combination.material)
                    } else {
                        None
                    };
                    let accent_tint = if native && combination.material == MaterialKind::AcrylicTint
                    {
                        Some(DEFAULT_ACRYLIC_TINT_ARGB)
                    } else {
                        None
                    };
                    let has_system_request = request.is_some() || accent_tint.is_some();
                    assert_eq!(
                        plan.clear_alpha,
                        if has_system_request { 0.0 } else { 1.0 },
                        "material {material:?} source {source:?} must set the clear alpha"
                    );
                    assert_eq!(
                        plan.self_drawn_opacity,
                        if self_drawn { 1.0 } else { 0.0 },
                        "material {material:?} source {source:?} must set the self-drawn opacity"
                    );
                    assert_eq!(
                        plan.material,
                        request.unwrap_or(DwmMaterial::None),
                        "material {material:?} source {source:?} must request the mapped system material"
                    );
                    assert_eq!(
                        plan.accent_tint, accent_tint,
                        "material {material:?} source {source:?} must only tint the accent channel"
                    );
                    assert!(
                        !(plan.material != DwmMaterial::None && plan.accent_tint.is_some()),
                        "material {material:?} source {source:?} must never use both channels at once"
                    );
                    assert_eq!(
                        plan.texture.is_some(),
                        self_drawn,
                        "material {material:?} source {source:?} must only produce a texture when self-drawn"
                    );
                    assert_eq!(
                        plan.root_background_transparent, has_system_request,
                        "material {material:?} source {source:?} must stay opaque until the texture is ready"
                    );
                    input.self_drawn_ready = true;
                    let ready = BackdropPlan::derive(input);
                    assert_eq!(
                        ready.root_background_transparent,
                        has_system_request || self_drawn,
                        "material {material:?} source {source:?} must follow the texture readiness"
                    );
                    assert_eq!(
                        plan.composition,
                        if native_baseline(build, premultiplied) {
                            BackdropCompositeAlpha::PreMultiplied
                        } else {
                            BackdropCompositeAlpha::Opaque
                        },
                        "material {material:?} source {source:?} must keep the platform baseline composition"
                    );
                    checked += 1;
                }
            }
        }
        assert_eq!(
            checked, 210,
            "the plan must be pinned for every material, source and capability case"
        );
    }

    #[test]
    fn the_material_request_table_covers_every_material_kind() {
        assert_eq!(
            MATERIAL_REQUEST_TABLE.len(),
            MaterialKind::ALL.len(),
            "the request table must have one row per material kind"
        );
        for material in MaterialKind::ALL {
            let row = MATERIAL_REQUEST_TABLE
                .iter()
                .find(|row| row.kind == material)
                .expect("every material kind must have a request row");
            assert_eq!(
                row.channel,
                match expected_system_request(material) {
                    Some(request) => MaterialChannel::Dwm(request),
                    None if material == MaterialKind::AcrylicTint => {
                        MaterialChannel::AccentPolicy
                    }
                    None => MaterialChannel::None,
                },
                "{material:?} must map to its own system channel row"
            );
            assert_eq!(
                system_material_request(material),
                expected_system_request(material),
                "{material:?} must be resolved through the request table"
            );
        }
    }

    #[test]
    fn an_unconfirmed_system_channel_keeps_the_root_opaque() {
        let plan = BackdropPlan::derive(inputs(
            BackdropSelection::new(MaterialKind::Immersive, BackdropSource::Native),
            Some(26100),
            true,
        ));
        assert_eq!(plan.material_kind, MaterialKind::None);
        assert_eq!(plan.source, BackdropSource::Native);
        assert_eq!(plan.material, DwmMaterial::None);
        assert_eq!(plan.clear_alpha, 1.0);
        assert!(!plan.root_background_transparent);
        assert_eq!(
            plan.unavailable,
            Some(UnavailableReason::SystemChannelUnconfirmed),
            "the plan must surface the unconfirmed system channel"
        );
        assert_eq!(
            plan.composition,
            BackdropCompositeAlpha::PreMultiplied,
            "the surface composition must still follow the platform baseline"
        );
    }

    #[test]
    fn the_accent_tint_tier_takes_its_own_channel() {
        let plan = BackdropPlan::derive(inputs(
            BackdropSelection::new(MaterialKind::AcrylicTint, BackdropSource::Native),
            Some(26100),
            true,
        ));
        assert_eq!(plan.material_kind, MaterialKind::AcrylicTint);
        assert_eq!(plan.source, BackdropSource::Native);
        assert_eq!(plan.material, DwmMaterial::None);
        assert_eq!(plan.accent_tint, Some(DEFAULT_ACRYLIC_TINT_ARGB));
        assert_eq!(
            plan.clear_alpha, 0.0,
            "the system compositor draws the material, so the clear must be fully transparent"
        );
        assert!(plan.root_background_transparent);
        assert!(plan.texture.is_none());

        let mica = BackdropPlan::derive(inputs(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::Native),
            Some(26100),
            true,
        ));
        assert_eq!(mica.material, DwmMaterial::Mica);
        assert_eq!(
            mica.accent_tint, None,
            "the accent channel must never leak into the system material channel"
        );

        let mut missing = inputs(
            BackdropSelection::new(MaterialKind::AcrylicTint, BackdropSource::Native),
            Some(26100),
            true,
        );
        missing.accent_policy_export = false;
        let degraded = BackdropPlan::derive(missing);
        assert_eq!(degraded.accent_tint, None);
        assert!(degraded.unavailable.is_some());
    }

    #[test]
    fn root_transparency_follows_texture_readiness_on_the_self_drawn_path() {
        let mut input = inputs(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            Some(26100),
            true,
        );
        assert!(!BackdropPlan::derive(input).root_background_transparent);
        input.self_drawn_ready = true;
        assert!(BackdropPlan::derive(input).root_background_transparent);
    }

    #[test]
    fn composition_only_depends_on_the_platform_baseline() {
        for material in MaterialKind::ALL {
            for source in BackdropSource::ALL {
                let supported = BackdropPlan::derive(inputs(
                    BackdropSelection::new(material, source),
                    Some(26100),
                    true,
                ));
                assert_eq!(
                    supported.composition,
                    BackdropCompositeAlpha::PreMultiplied,
                    "{material:?} {source:?} must keep a premultiplied surface when the platform supports it"
                );
                let unsupported = BackdropPlan::derive(inputs(
                    BackdropSelection::new(material, source),
                    Some(19045),
                    true,
                ));
                assert_eq!(
                    unsupported.composition,
                    BackdropCompositeAlpha::Opaque,
                    "{material:?} {source:?} must stay opaque without native capability"
                );
            }
        }
    }

    #[test]
    fn switching_material_or_source_never_changes_the_composition() {
        for (build, premultiplied) in CAPABILITIES {
            let expected = if native_baseline(build, premultiplied) {
                BackdropCompositeAlpha::PreMultiplied
            } else {
                BackdropCompositeAlpha::Opaque
            };
            for material in MaterialKind::ALL {
                for source in BackdropSource::ALL {
                    let plan = BackdropPlan::derive(inputs(
                        BackdropSelection::new(material, source),
                        build,
                        premultiplied,
                    ));
                    assert_eq!(
                        plan.composition, expected,
                        "material {material:?} source {source:?} must not reconfigure the surface"
                    );
                }
            }
        }
    }

    #[test]
    fn composition_survives_a_full_selection_round_trip() {
        let sequence = [
            (MaterialKind::Mica, BackdropSource::Auto),
            (MaterialKind::Mica, BackdropSource::SelfDrawn),
            (MaterialKind::None, BackdropSource::Auto),
            (MaterialKind::Mica, BackdropSource::Native),
            (MaterialKind::Acrylic, BackdropSource::Auto),
        ];
        let expected = BackdropPlan::derive(inputs(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::Auto),
            Some(26100),
            true,
        ))
        .composition;
        for (material, source) in sequence {
            let plan = BackdropPlan::derive(inputs(
                BackdropSelection::new(material, source),
                Some(26100),
                true,
            ));
            assert_eq!(
                plan.composition, expected,
                "switching to {material:?} {source:?} must not reconfigure the surface"
            );
        }
    }

    #[test]
    fn texture_covers_the_primary_screen_and_samples_the_window_rect() {
        let plan = BackdropPlan::derive(inputs(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            Some(26100),
            true,
        ));
        let texture = plan.texture.expect("self-drawn path needs a texture");
        assert_eq!((texture.width, texture.height), (1920, 1080));
        assert_eq!((texture.screen_width, texture.screen_height), (1920, 1080));
        assert_eq!(texture.dpi_scale, 1.5);
        assert_eq!(texture.material, MaterialKind::Mica);
        assert_eq!(plan.uv, UvRect::new(0.25, 0.25, 0.5, 0.5));
    }

    #[test]
    fn the_texture_carries_the_effective_material_not_the_requested_one() {
        let variant = BackdropPlan::derive(inputs(
            BackdropSelection::new(MaterialKind::MicaAlt, BackdropSource::SelfDrawn),
            Some(26100),
            true,
        ));
        assert_eq!(
            variant
                .texture
                .expect("the variant must draw a texture")
                .material,
            MaterialKind::MicaAlt
        );

        let fallback = BackdropPlan::derive(inputs(
            BackdropSelection::new(MaterialKind::Acrylic, BackdropSource::SelfDrawn),
            Some(19045),
            true,
        ));
        assert_eq!(fallback.material_kind, MaterialKind::Mica);
        assert_eq!(
            fallback
                .texture
                .expect("the fallback must draw a texture")
                .material,
            MaterialKind::Mica,
            "a fallback texture must not keep the unavailable material"
        );
    }

    #[test]
    fn deep_and_light_themes_only_change_the_texture_tint() {
        let mut light_input = inputs(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            Some(26100),
            true,
        );
        light_input.dark = false;
        let mut dark_input = light_input;
        dark_input.dark = true;
        let light = BackdropPlan::derive(light_input);
        let dark = BackdropPlan::derive(dark_input);
        assert_eq!(light.source, dark.source);
        assert_eq!(light.clear_alpha, dark.clear_alpha);
        assert_eq!(light.uv, dark.uv);
        assert_ne!(
            light.texture.map(|texture| texture.dark),
            dark.texture.map(|texture| texture.dark)
        );
    }

    #[test]
    fn uv_follows_several_window_positions_and_sizes() {
        let cases = [
            (
                PixelRect::new(0, 0, 960, 540),
                UvRect::new(0.0, 0.0, 0.5, 0.5),
            ),
            (
                PixelRect::new(960, 540, 960, 540),
                UvRect::new(0.5, 0.5, 0.5, 0.5),
            ),
            (
                PixelRect::new(100, 50, 400, 300),
                UvRect::new(
                    100.0 / 1920.0,
                    50.0 / 1080.0,
                    400.0 / 1920.0,
                    300.0 / 1080.0,
                ),
            ),
        ];
        for (window, expected) in cases {
            assert_eq!(sample_uv(Some(window), Some(SCREEN)), expected);
        }
        let offset_screen = PixelRect::new(100, 50, 1920, 1080);
        assert_eq!(
            sample_uv(
                Some(PixelRect::new(580, 320, 960, 540)),
                Some(offset_screen)
            ),
            UvRect::new(0.25, 0.25, 0.5, 0.5)
        );
    }

    #[test]
    fn missing_geometry_skips_the_texture_but_keeps_the_path() {
        let mut input = inputs(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
            Some(26100),
            true,
        );
        input.window_screen_rect = None;
        let plan = BackdropPlan::derive(input);
        assert_eq!(plan.source, BackdropSource::SelfDrawn);
        assert!(plan.texture.is_none());
        assert_eq!(plan.uv, UvRect::FULL);
    }

    #[test]
    fn uv_maps_a_window_inside_the_primary_screen() {
        let uv = sample_uv(Some(PixelRect::new(480, 270, 960, 540)), Some(SCREEN));
        assert_eq!(uv, UvRect::new(0.25, 0.25, 0.5, 0.5));
    }

    #[test]
    fn uv_clamps_a_partially_offscreen_window() {
        let uv = sample_uv(Some(PixelRect::new(-100, -50, 300, 200)), Some(SCREEN));
        assert_eq!(uv, UvRect::new(0.0, 0.0, 200.0 / 1920.0, 150.0 / 1080.0));
    }

    #[test]
    fn uv_falls_back_to_the_whole_texture_without_overlap() {
        assert_eq!(
            sample_uv(Some(PixelRect::new(4000, 3000, 800, 600)), Some(SCREEN)),
            UvRect::FULL
        );
        assert_eq!(sample_uv(None, Some(SCREEN)), UvRect::FULL);
        assert_eq!(sample_uv(Some(SCREEN), None), UvRect::FULL);
    }

    #[test]
    fn a_window_larger_than_the_screen_is_clamped_to_the_full_texture() {
        assert_eq!(
            sample_uv(Some(PixelRect::new(-500, -400, 4000, 3000)), Some(SCREEN)),
            UvRect::FULL
        );
    }

    #[test]
    fn transparent_plan_uses_premultiplied_zero_clear_alpha_and_no_dwm_material() {
        let supported = BackdropPlan::transparent(true);
        assert_eq!(supported.composition, BackdropCompositeAlpha::PreMultiplied);
        assert_eq!(supported.clear_alpha, 0.0);
        assert!(supported.root_background_transparent);
        assert_eq!(supported.material, DwmMaterial::None);
        assert_eq!(supported.accent_tint, None);
        assert!(supported.texture.is_none());

        let unsupported = BackdropPlan::transparent(false);
        assert_eq!(unsupported.composition, BackdropCompositeAlpha::Opaque);
        assert_eq!(unsupported.clear_alpha, 1.0);
        assert!(!unsupported.root_background_transparent);
        assert_eq!(unsupported.material, DwmMaterial::None);
    }

    #[test]
    fn strength_sanitization_and_isomorphic_dual_path_outputs() {
        let cases = [
            (0.0_f32, 0.0_f32),
            (0.25, 0.25),
            (0.5, 0.5),
            (1.0, 1.0),
            (f32::NAN, 1.0),
            (f32::INFINITY, 1.0),
            (f32::NEG_INFINITY, 1.0),
            (-0.5, 0.0),
            (1.5, 1.0),
        ];

        for (raw, expected) in cases {
            assert_eq!(sanitize_backdrop_strength(raw), expected);

            let mut native_input = inputs(
                BackdropSelection::new(MaterialKind::Mica, BackdropSource::Native),
                Some(26100),
                true,
            );
            native_input.strength = raw;
            let native_plan = BackdropPlan::derive(native_input);
            assert!((native_plan.clear_alpha - (1.0 - expected)).abs() < 1e-6);
            assert_eq!(native_plan.self_drawn_opacity, 0.0);
            assert_eq!(native_plan.material, DwmMaterial::Mica);
            assert_eq!(
                native_plan.root_background_transparent,
                (1.0 - expected) < 0.999
            );

            let mut accent_input = inputs(
                BackdropSelection::new(MaterialKind::AcrylicTint, BackdropSource::Native),
                Some(26100),
                true,
            );
            accent_input.strength = raw;
            let accent_plan = BackdropPlan::derive(accent_input);
            assert!((accent_plan.clear_alpha - (1.0 - expected)).abs() < 1e-6);
            assert_eq!(accent_plan.self_drawn_opacity, 0.0);
            assert_eq!(accent_plan.accent_tint, Some(DEFAULT_ACRYLIC_TINT_ARGB));
            assert_eq!(
                accent_plan.root_background_transparent,
                (1.0 - expected) < 0.999
            );

            let mut self_input = inputs(
                BackdropSelection::new(MaterialKind::Mica, BackdropSource::SelfDrawn),
                Some(26100),
                true,
            );
            self_input.strength = raw;
            self_input.self_drawn_ready = false;
            let self_not_ready = BackdropPlan::derive(self_input);
            assert_eq!(self_not_ready.clear_alpha, 1.0);
            assert!((self_not_ready.self_drawn_opacity - expected).abs() < 1e-6);
            assert!(!self_not_ready.root_background_transparent);

            self_input.self_drawn_ready = true;
            let self_ready = BackdropPlan::derive(self_input);
            assert_eq!(self_ready.clear_alpha, 1.0);
            assert!((self_ready.self_drawn_opacity - expected).abs() < 1e-6);
            assert_eq!(self_ready.root_background_transparent, expected > 0.001);

            let mut none_input = inputs(
                BackdropSelection::new(MaterialKind::None, BackdropSource::Auto),
                Some(26100),
                true,
            );
            none_input.strength = raw;
            none_input.self_drawn_ready = true;
            let none_plan = BackdropPlan::derive(none_input);
            assert_eq!(none_plan.clear_alpha, 1.0);
            assert_eq!(none_plan.self_drawn_opacity, 0.0);
            assert!(!none_plan.root_background_transparent);
            assert_eq!(none_plan.material, DwmMaterial::None);
            assert_eq!(none_plan.accent_tint, None);
        }
    }

    #[test]
    fn zero_strength_retains_system_channel_without_transparent_root() {
        for material in [
            MaterialKind::FollowSystem,
            MaterialKind::Mica,
            MaterialKind::MicaAlt,
            MaterialKind::Acrylic,
        ] {
            let mut input = inputs(
                BackdropSelection::new(material, BackdropSource::Native),
                Some(26100),
                true,
            );
            input.strength = 0.0;
            let plan = BackdropPlan::derive(input);
            assert_eq!(plan.material, expected_system_request(material).unwrap());
            assert_eq!(plan.clear_alpha, 1.0);
            assert_eq!(plan.self_drawn_opacity, 0.0);
            assert!(!plan.root_background_transparent);
        }
    }

    #[test]
    fn window_active_degrades_self_drawn_and_accent_without_dropping_channel() {
        for active in [true, false] {
            for strength in [0.0_f32, 0.4, 1.0] {
                for material in [
                    MaterialKind::Mica,
                    MaterialKind::MicaAlt,
                    MaterialKind::Acrylic,
                ] {
                    let mut input = inputs(
                        BackdropSelection::new(material, BackdropSource::Native),
                        Some(26100),
                        true,
                    );
                    input.strength = strength;
                    input.window_active = active;
                    let plan = BackdropPlan::derive(input);
                    assert_eq!(plan.material, expected_system_request(material).unwrap());
                    assert_eq!(plan.accent_tint, None);
                    assert_eq!(plan.self_drawn_opacity, 0.0);
                    assert!((plan.clear_alpha - (1.0 - strength)).abs() < 1e-6);
                    assert_eq!(plan.root_background_transparent, (1.0 - strength) < 0.999);
                }

                let mut accent_input = inputs(
                    BackdropSelection::new(MaterialKind::AcrylicTint, BackdropSource::Native),
                    Some(26100),
                    true,
                );
                accent_input.strength = strength;
                accent_input.window_active = active;
                let accent_plan = BackdropPlan::derive(accent_input);
                assert_eq!(accent_plan.material, DwmMaterial::None);
                assert_eq!(accent_plan.accent_tint, Some(DEFAULT_ACRYLIC_TINT_ARGB));
                assert_eq!(accent_plan.self_drawn_opacity, 0.0);
                let expected_clear = if active { 1.0 - strength } else { 1.0 };
                assert!((accent_plan.clear_alpha - expected_clear).abs() < 1e-6);
                assert_eq!(
                    accent_plan.root_background_transparent,
                    expected_clear < 0.999
                );

                for material in [MaterialKind::Mica, MaterialKind::MicaAlt] {
                    let mut self_input = inputs(
                        BackdropSelection::new(material, BackdropSource::SelfDrawn),
                        Some(26100),
                        true,
                    );
                    self_input.strength = strength;
                    self_input.self_drawn_ready = true;
                    self_input.window_active = active;
                    let self_plan = BackdropPlan::derive(self_input);
                    assert_eq!(self_plan.clear_alpha, 1.0);
                    assert_eq!(self_plan.material, DwmMaterial::None);
                    assert_eq!(self_plan.accent_tint, None);
                    let expected_opacity = if active { strength } else { 0.0 };
                    assert!((self_plan.self_drawn_opacity - expected_opacity).abs() < 1e-6);
                    assert_eq!(
                        self_plan.root_background_transparent,
                        active && expected_opacity > 0.001
                    );
                }
            }
        }
    }

    #[test]
    fn pixel_rect_bounds_and_sample_uv_never_overflow_on_extreme_coordinates() {
        let huge = PixelRect::new(100, -50, u32::MAX, u32::MAX);
        assert_eq!(huge.right(), i32::MAX);
        assert_eq!(huge.bottom(), i32::MAX);

        let screen = PixelRect::new(i32::MIN + 10, i32::MIN + 10, 1000, 1000);
        let window = PixelRect::new(i32::MIN + 260, i32::MIN + 510, 500, 250);
        let uv = sample_uv(Some(window), Some(screen));
        assert!((uv.x - 0.25).abs() < 1e-6);
        assert!((uv.y - 0.5).abs() < 1e-6);
        assert!((uv.width - 0.5).abs() < 1e-6);
        assert!((uv.height - 0.25).abs() < 1e-6);

        let spanning = PixelRect::new(-100, -100, u32::MAX, u32::MAX);
        let uv_span = sample_uv(Some(spanning), Some(SCREEN));
        assert_eq!(uv_span, UvRect::FULL);
    }

    #[test]
    fn wallpaper_texture_effective_sigma_sanitizes_non_finite_and_negative_values() {
        let mut texture = WallpaperTexture {
            width: 1920,
            height: 1080,
            screen_width: 1920,
            screen_height: 1080,
            dpi_scale: 1.0,
            max_width: 0,
            sigma: f32::NAN,
            dark: true,
            material: MaterialKind::Mica,
        };
        assert_eq!(texture.effective_sigma(), 0.0);
        texture.sigma = f32::INFINITY;
        assert_eq!(texture.effective_sigma(), 0.0);
        texture.sigma = f32::NEG_INFINITY;
        assert_eq!(texture.effective_sigma(), 0.0);
        texture.sigma = -4.0;
        assert_eq!(texture.effective_sigma(), 0.0);
        texture.sigma = 16.0;
        assert_eq!(texture.effective_sigma(), 16.0);
        assert_eq!(texture.effective_max_width(), DEFAULT_MAX_WIDTH);
    }
}
