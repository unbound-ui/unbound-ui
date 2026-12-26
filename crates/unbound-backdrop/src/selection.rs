pub const NATIVE_MICA_MIN_BUILD: u32 = 22621;

pub const IMMERSIVE_BACKDROP_MIN_BUILD: u32 = 26100;

pub const ACCENT_POLICY_ACRYLIC_MIN_BUILD: u32 = 17134;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MaterialKind {
    None,
    FollowSystem,
    #[default]
    Mica,
    MicaAlt,
    Acrylic,
    Immersive,
    AcrylicTint,
}

impl MaterialKind {
    pub const ALL: [MaterialKind; 7] = [
        Self::None,
        Self::FollowSystem,
        Self::Mica,
        Self::MicaAlt,
        Self::Acrylic,
        Self::Immersive,
        Self::AcrylicTint,
    ];

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn index(self) -> usize {
        match self {
            Self::None => 0,
            Self::FollowSystem => 1,
            Self::Mica => 2,
            Self::MicaAlt => 3,
            Self::Acrylic => 4,
            Self::Immersive => 5,
            Self::AcrylicTint => 6,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::None,
            1 => Self::FollowSystem,
            2 => Self::Mica,
            3 => Self::MicaAlt,
            4 => Self::Acrylic,
            5 => Self::Immersive,
            6 => Self::AcrylicTint,
            _ => Self::Mica,
        }
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::FollowSystem => "FollowSystem",
            Self::Mica => "Mica",
            Self::MicaAlt => "MicaAlt",
            Self::Acrylic => "Acrylic",
            Self::Immersive => "Immersive",
            Self::AcrylicTint => "AcrylicTint",
        }
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn description(self) -> &'static str {
        match self {
            Self::None => "No backdrop material at all",
            Self::FollowSystem => "Let the system pick the backdrop material",
            Self::Mica => "Standard system Mica material",
            Self::MicaAlt => "System Mica variant material",
            Self::Acrylic => "System acrylic material",
            Self::Immersive => "Experimental immersive backdrop material",
            Self::AcrylicTint => {
                "Experimental acrylic material with a custom tint over the accent policy channel"
            }
        }
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn is_experimental(self) -> bool {
        matches!(self, Self::Immersive | Self::AcrylicTint)
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum BackdropSource {
    #[default]
    Auto,
    Native,
    SelfDrawn,
}

impl BackdropSource {
    pub const ALL: [BackdropSource; 3] = [Self::Auto, Self::Native, Self::SelfDrawn];

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn index(self) -> usize {
        match self {
            Self::Auto => 0,
            Self::Native => 1,
            Self::SelfDrawn => 2,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Auto,
            1 => Self::Native,
            2 => Self::SelfDrawn,
            _ => Self::Auto,
        }
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Native => "Native",
            Self::SelfDrawn => "SelfDrawn",
        }
    }

    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Auto => "Pick the native or self-drawn source from the platform capability",
            Self::Native => "The system compositor draws the backdrop material",
            Self::SelfDrawn => "The engine draws the wallpaper-derived texture",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BackdropCapabilities {
    pub windows_build: Option<u32>,
    pub premultiplied_alpha_supported: bool,
    pub accent_policy_export: bool,
}

impl BackdropCapabilities {
    #[must_use]
    pub const fn baseline_native_available(&self) -> bool {
        match self.windows_build {
            Some(build) => build >= NATIVE_MICA_MIN_BUILD && self.premultiplied_alpha_supported,
            None => false,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BackdropSelection {
    pub material: MaterialKind,
    pub source: BackdropSource,
}

impl BackdropSelection {
    #[must_use]
    pub const fn new(material: MaterialKind, source: BackdropSource) -> Self {
        Self { material, source }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FallbackReason {
    NativeUnavailable { material: MaterialKind },
    NoSelfDrawnVariant { material: MaterialKind },
}

impl FallbackReason {
    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::NativeUnavailable { .. } => "Native unavailable",
            Self::NoSelfDrawnVariant { .. } => "No self-drawn variant",
        }
    }

    #[must_use]
    pub fn description(&self) -> String {
        match self {
            Self::NativeUnavailable { material } => format!(
                "The system cannot host the {} material, so the self-drawn source took over",
                material.label()
            ),
            Self::NoSelfDrawnVariant { material } => format!(
                "The {} material has no self-drawn variant, so the combination fell back",
                material.label()
            ),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UnavailableReason {
    BuildTooLow { required: u32 },
    BuildUnknown,
    PremultipliedAlphaUnsupported,
    SystemChannelUnconfirmed,
    AccentPolicyUnavailable,
}

impl UnavailableReason {
    #[must_use]
    #[deny(unreachable_patterns)]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::BuildTooLow { .. } => "System build too low",
            Self::BuildUnknown => "System build unknown",
            Self::PremultipliedAlphaUnsupported => "Premultiplied alpha unsupported",
            Self::SystemChannelUnconfirmed => "System channel unconfirmed",
            Self::AccentPolicyUnavailable => "Accent policy unavailable",
        }
    }

    #[must_use]
    pub fn description(&self) -> String {
        match self {
            Self::BuildTooLow { required } => {
                format!("Requires Windows build {required} or newer")
            }
            Self::BuildUnknown => {
                "The Windows build number is unknown (non-Windows host or probe failure)"
                    .to_string()
            }
            Self::PremultipliedAlphaUnsupported => {
                "The graphics surface does not support premultiplied alpha composition".to_string()
            }
            Self::SystemChannelUnconfirmed => {
                "The system backdrop value for this material is unconfirmed, so the system compositor cannot draw it"
                    .to_string()
            }
            Self::AccentPolicyUnavailable => {
                "The undocumented accent policy channel is unavailable on this system".to_string()
            }
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BackdropDegradationReason {
    HighContrast,
    SystemTransparencyDisabled,
    OccludedByOpaqueContent,
    PremultipliedAlphaUnavailable,
    NativeUnavailable,
    NoSelfDrawnVariant,
}

impl BackdropDegradationReason {
    pub const ALL: [Self; 6] = [
        Self::HighContrast,
        Self::SystemTransparencyDisabled,
        Self::OccludedByOpaqueContent,
        Self::PremultipliedAlphaUnavailable,
        Self::NativeUnavailable,
        Self::NoSelfDrawnVariant,
    ];
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BackdropCombination {
    pub material: MaterialKind,
    pub source: BackdropSource,
    pub fallback: Option<FallbackReason>,
    pub unavailable: Option<UnavailableReason>,
}

#[must_use]
#[deny(unreachable_patterns)]
pub const fn required_build(material: MaterialKind) -> u32 {
    match material {
        MaterialKind::None => 0,
        MaterialKind::FollowSystem
        | MaterialKind::Mica
        | MaterialKind::MicaAlt
        | MaterialKind::Acrylic => NATIVE_MICA_MIN_BUILD,
        MaterialKind::Immersive => IMMERSIVE_BACKDROP_MIN_BUILD,
        MaterialKind::AcrylicTint => ACCENT_POLICY_ACRYLIC_MIN_BUILD,
    }
}

#[must_use]
pub fn native_available(material: MaterialKind, caps: &BackdropCapabilities) -> bool {
    match material {
        MaterialKind::None => true,
        MaterialKind::Immersive => false,
        MaterialKind::AcrylicTint => {
            caps.windows_build
                .is_some_and(|build| build >= required_build(material))
                && caps.premultiplied_alpha_supported
                && caps.accent_policy_export
        }
        MaterialKind::FollowSystem
        | MaterialKind::Mica
        | MaterialKind::MicaAlt
        | MaterialKind::Acrylic => {
            caps.windows_build
                .is_some_and(|build| build >= required_build(material))
                && caps.premultiplied_alpha_supported
        }
    }
}

#[must_use]
pub fn unavailable_reason(
    material: MaterialKind,
    caps: &BackdropCapabilities,
) -> Option<UnavailableReason> {
    if material == MaterialKind::Immersive {
        return Some(match caps.windows_build {
            None => UnavailableReason::BuildUnknown,
            Some(build) if build < IMMERSIVE_BACKDROP_MIN_BUILD => UnavailableReason::BuildTooLow {
                required: IMMERSIVE_BACKDROP_MIN_BUILD,
            },
            Some(_) if !caps.premultiplied_alpha_supported => {
                UnavailableReason::PremultipliedAlphaUnsupported
            }
            Some(_) => UnavailableReason::SystemChannelUnconfirmed,
        });
    }
    if material == MaterialKind::AcrylicTint {
        if native_available(material, caps) {
            return None;
        }
        return Some(match caps.windows_build {
            None => UnavailableReason::BuildUnknown,
            Some(build) if build < ACCENT_POLICY_ACRYLIC_MIN_BUILD => {
                UnavailableReason::BuildTooLow {
                    required: ACCENT_POLICY_ACRYLIC_MIN_BUILD,
                }
            }
            Some(_) if !caps.premultiplied_alpha_supported => {
                UnavailableReason::PremultipliedAlphaUnsupported
            }
            Some(_) => UnavailableReason::AccentPolicyUnavailable,
        });
    }
    if native_available(material, caps) {
        return None;
    }
    let required = required_build(material);
    Some(match caps.windows_build {
        None => UnavailableReason::BuildUnknown,
        Some(build) if build < required => UnavailableReason::BuildTooLow { required },
        Some(_) => UnavailableReason::PremultipliedAlphaUnsupported,
    })
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SelfDrawnCoverage {
    Equivalent,
    NoVariant,
}

#[must_use]
#[deny(unreachable_patterns)]
pub const fn self_drawn_coverage(material: MaterialKind) -> SelfDrawnCoverage {
    match material {
        MaterialKind::Mica | MaterialKind::MicaAlt => SelfDrawnCoverage::Equivalent,
        MaterialKind::None
        | MaterialKind::FollowSystem
        | MaterialKind::Acrylic
        | MaterialKind::Immersive
        | MaterialKind::AcrylicTint => SelfDrawnCoverage::NoVariant,
    }
}

#[must_use]
pub const fn has_self_drawn_variant(material: MaterialKind) -> bool {
    matches!(self_drawn_coverage(material), SelfDrawnCoverage::Equivalent)
}

#[must_use]
pub fn is_illegal_combination(selection: BackdropSelection) -> bool {
    selection.material != MaterialKind::None
        && selection.source == BackdropSource::SelfDrawn
        && !has_self_drawn_variant(selection.material)
}

#[must_use]
pub fn selectable(
    material: MaterialKind,
    source: BackdropSource,
    caps: &BackdropCapabilities,
) -> bool {
    if material == MaterialKind::None {
        return true;
    }
    match source {
        BackdropSource::Native => native_available(material, caps),
        BackdropSource::Auto => {
            native_available(material, caps) || has_self_drawn_variant(material)
        }
        BackdropSource::SelfDrawn => true,
    }
}

#[must_use]
pub fn resolve_combination(
    selection: BackdropSelection,
    caps: &BackdropCapabilities,
) -> BackdropCombination {
    let BackdropSelection { material, source } = selection;
    if material == MaterialKind::None {
        return BackdropCombination {
            material: MaterialKind::None,
            source,
            fallback: None,
            unavailable: None,
        };
    }
    match source {
        BackdropSource::Native => resolve_native(material, caps),
        BackdropSource::SelfDrawn => resolve_self_drawn(material, caps),
        BackdropSource::Auto => resolve_auto(material, caps),
    }
}

fn resolve_native(material: MaterialKind, caps: &BackdropCapabilities) -> BackdropCombination {
    if native_available(material, caps) {
        return BackdropCombination {
            material,
            source: BackdropSource::Native,
            fallback: None,
            unavailable: None,
        };
    }
    let unavailable = unavailable_reason(material, caps);
    if has_self_drawn_variant(material) {
        BackdropCombination {
            material,
            source: BackdropSource::SelfDrawn,
            fallback: None,
            unavailable,
        }
    } else {
        BackdropCombination {
            material: MaterialKind::None,
            source: BackdropSource::Native,
            fallback: None,
            unavailable,
        }
    }
}

fn resolve_self_drawn(material: MaterialKind, caps: &BackdropCapabilities) -> BackdropCombination {
    if has_self_drawn_variant(material) {
        return BackdropCombination {
            material,
            source: BackdropSource::SelfDrawn,
            fallback: None,
            unavailable: None,
        };
    }
    let fallback = Some(FallbackReason::NoSelfDrawnVariant { material });
    if native_available(material, caps) {
        BackdropCombination {
            material,
            source: BackdropSource::Native,
            fallback,
            unavailable: None,
        }
    } else {
        BackdropCombination {
            material: MaterialKind::Mica,
            source: BackdropSource::SelfDrawn,
            fallback,
            unavailable: None,
        }
    }
}

fn resolve_auto(material: MaterialKind, caps: &BackdropCapabilities) -> BackdropCombination {
    if native_available(material, caps) {
        return BackdropCombination {
            material,
            source: BackdropSource::Native,
            fallback: None,
            unavailable: None,
        };
    }
    if has_self_drawn_variant(material) {
        BackdropCombination {
            material,
            source: BackdropSource::SelfDrawn,
            fallback: Some(FallbackReason::NativeUnavailable { material }),
            unavailable: None,
        }
    } else {
        BackdropCombination {
            material: MaterialKind::Mica,
            source: BackdropSource::SelfDrawn,
            fallback: Some(FallbackReason::NoSelfDrawnVariant { material }),
            unavailable: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct CapabilityCase {
        name: &'static str,
        build: Option<u32>,
        premultiplied: bool,
        unavailable_standard: Option<UnavailableReason>,
        unavailable_immersive: Option<UnavailableReason>,
        unavailable_accent: Option<UnavailableReason>,
    }

    const CAPABILITY_CASES: [CapabilityCase; 10] = [
        CapabilityCase {
            name: "unknown build",
            build: None,
            premultiplied: true,
            unavailable_standard: Some(UnavailableReason::BuildUnknown),
            unavailable_immersive: Some(UnavailableReason::BuildUnknown),
            unavailable_accent: Some(UnavailableReason::BuildUnknown),
        },
        CapabilityCase {
            name: "unknown build without premultiplied alpha",
            build: None,
            premultiplied: false,
            unavailable_standard: Some(UnavailableReason::BuildUnknown),
            unavailable_immersive: Some(UnavailableReason::BuildUnknown),
            unavailable_accent: Some(UnavailableReason::BuildUnknown),
        },
        CapabilityCase {
            name: "build just below the mica gate",
            build: Some(22620),
            premultiplied: true,
            unavailable_standard: Some(UnavailableReason::BuildTooLow {
                required: NATIVE_MICA_MIN_BUILD,
            }),
            unavailable_immersive: Some(UnavailableReason::BuildTooLow {
                required: IMMERSIVE_BACKDROP_MIN_BUILD,
            }),
            unavailable_accent: None,
        },
        CapabilityCase {
            name: "build just below the mica gate without premultiplied alpha",
            build: Some(22620),
            premultiplied: false,
            unavailable_standard: Some(UnavailableReason::BuildTooLow {
                required: NATIVE_MICA_MIN_BUILD,
            }),
            unavailable_immersive: Some(UnavailableReason::BuildTooLow {
                required: IMMERSIVE_BACKDROP_MIN_BUILD,
            }),
            unavailable_accent: Some(UnavailableReason::PremultipliedAlphaUnsupported),
        },
        CapabilityCase {
            name: "build on the mica gate",
            build: Some(22621),
            premultiplied: true,
            unavailable_standard: None,
            unavailable_immersive: Some(UnavailableReason::BuildTooLow {
                required: IMMERSIVE_BACKDROP_MIN_BUILD,
            }),
            unavailable_accent: None,
        },
        CapabilityCase {
            name: "build on the mica gate without premultiplied alpha",
            build: Some(22621),
            premultiplied: false,
            unavailable_standard: Some(UnavailableReason::PremultipliedAlphaUnsupported),
            unavailable_immersive: Some(UnavailableReason::BuildTooLow {
                required: IMMERSIVE_BACKDROP_MIN_BUILD,
            }),
            unavailable_accent: Some(UnavailableReason::PremultipliedAlphaUnsupported),
        },
        CapabilityCase {
            name: "build on the immersive gate",
            build: Some(26100),
            premultiplied: true,
            unavailable_standard: None,
            unavailable_immersive: Some(UnavailableReason::SystemChannelUnconfirmed),
            unavailable_accent: None,
        },
        CapabilityCase {
            name: "build on the immersive gate without premultiplied alpha",
            build: Some(26100),
            premultiplied: false,
            unavailable_standard: Some(UnavailableReason::PremultipliedAlphaUnsupported),
            unavailable_immersive: Some(UnavailableReason::PremultipliedAlphaUnsupported),
            unavailable_accent: Some(UnavailableReason::PremultipliedAlphaUnsupported),
        },
        CapabilityCase {
            name: "build above the immersive gate",
            build: Some(26101),
            premultiplied: true,
            unavailable_standard: None,
            unavailable_immersive: Some(UnavailableReason::SystemChannelUnconfirmed),
            unavailable_accent: None,
        },
        CapabilityCase {
            name: "build above the immersive gate without premultiplied alpha",
            build: Some(26101),
            premultiplied: false,
            unavailable_standard: Some(UnavailableReason::PremultipliedAlphaUnsupported),
            unavailable_immersive: Some(UnavailableReason::PremultipliedAlphaUnsupported),
            unavailable_accent: Some(UnavailableReason::PremultipliedAlphaUnsupported),
        },
    ];

    fn expected_variant(material: MaterialKind) -> bool {
        matches!(material, MaterialKind::Mica | MaterialKind::MicaAlt)
    }

    fn expected_native_ok(material: MaterialKind, case: &CapabilityCase) -> bool {
        expected_unavailable(material, case).is_none()
    }

    fn expected_unavailable(
        material: MaterialKind,
        case: &CapabilityCase,
    ) -> Option<UnavailableReason> {
        if material == MaterialKind::Immersive {
            case.unavailable_immersive
        } else if material == MaterialKind::AcrylicTint {
            case.unavailable_accent
        } else {
            case.unavailable_standard
        }
    }

    fn expected_combination(
        material: MaterialKind,
        source: BackdropSource,
        case: &CapabilityCase,
    ) -> BackdropCombination {
        if material == MaterialKind::None {
            return BackdropCombination {
                material: MaterialKind::None,
                source,
                fallback: None,
                unavailable: None,
            };
        }
        let native_ok = expected_native_ok(material, case);
        let unavailable = expected_unavailable(material, case);
        match source {
            BackdropSource::Native => {
                if native_ok {
                    BackdropCombination {
                        material,
                        source: BackdropSource::Native,
                        fallback: None,
                        unavailable: None,
                    }
                } else if expected_variant(material) {
                    BackdropCombination {
                        material,
                        source: BackdropSource::SelfDrawn,
                        fallback: None,
                        unavailable,
                    }
                } else {
                    BackdropCombination {
                        material: MaterialKind::None,
                        source: BackdropSource::Native,
                        fallback: None,
                        unavailable,
                    }
                }
            }
            BackdropSource::SelfDrawn => {
                if expected_variant(material) {
                    BackdropCombination {
                        material,
                        source: BackdropSource::SelfDrawn,
                        fallback: None,
                        unavailable: None,
                    }
                } else if native_ok {
                    BackdropCombination {
                        material,
                        source: BackdropSource::Native,
                        fallback: Some(FallbackReason::NoSelfDrawnVariant { material }),
                        unavailable: None,
                    }
                } else {
                    BackdropCombination {
                        material: MaterialKind::Mica,
                        source: BackdropSource::SelfDrawn,
                        fallback: Some(FallbackReason::NoSelfDrawnVariant { material }),
                        unavailable: None,
                    }
                }
            }
            BackdropSource::Auto => {
                if native_ok {
                    BackdropCombination {
                        material,
                        source: BackdropSource::Native,
                        fallback: None,
                        unavailable: None,
                    }
                } else if expected_variant(material) {
                    BackdropCombination {
                        material,
                        source: BackdropSource::SelfDrawn,
                        fallback: Some(FallbackReason::NativeUnavailable { material }),
                        unavailable: None,
                    }
                } else {
                    BackdropCombination {
                        material: MaterialKind::Mica,
                        source: BackdropSource::SelfDrawn,
                        fallback: Some(FallbackReason::NoSelfDrawnVariant { material }),
                        unavailable: None,
                    }
                }
            }
        }
    }

    fn caps_of(case: &CapabilityCase) -> BackdropCapabilities {
        BackdropCapabilities {
            windows_build: case.build,
            premultiplied_alpha_supported: case.premultiplied,
            accent_policy_export: true,
        }
    }

    #[test]
    fn material_kinds_expose_stable_metadata() {
        assert_eq!(
            MaterialKind::ALL.len(),
            7,
            "all seven material kinds must be enumerated once"
        );
        for (index, material) in MaterialKind::ALL.into_iter().enumerate() {
            assert_eq!(
                material.index(),
                index,
                "MaterialKind::ALL order must match MaterialKind::index()"
            );
            assert_eq!(
                MaterialKind::from_index(index),
                material,
                "from_index must round-trip every material kind"
            );
            assert!(
                !material.label().is_empty(),
                "every material kind must expose a display label"
            );
            assert!(
                !material.description().is_empty(),
                "every material kind must expose a description"
            );
            assert_eq!(
                material.is_experimental(),
                matches!(
                    material,
                    MaterialKind::Immersive | MaterialKind::AcrylicTint
                ),
                "the two undocumented channels must be marked experimental"
            );
        }
        assert_eq!(
            MaterialKind::from_index(99),
            MaterialKind::Mica,
            "an out-of-range index must fall back to the default material kind"
        );
    }

    #[test]
    fn sources_expose_stable_metadata() {
        assert_eq!(
            BackdropSource::ALL.len(),
            3,
            "all three sources must be enumerated once"
        );
        for (index, source) in BackdropSource::ALL.into_iter().enumerate() {
            assert_eq!(
                source.index(),
                index,
                "BackdropSource::ALL order must match BackdropSource::index()"
            );
            assert_eq!(
                BackdropSource::from_index(index),
                source,
                "from_index must round-trip every source"
            );
            assert!(
                !source.label().is_empty(),
                "every source must expose a display label"
            );
            assert!(
                !source.description().is_empty(),
                "every source must expose a description"
            );
        }
        assert_eq!(
            BackdropSource::from_index(99),
            BackdropSource::Auto,
            "an out-of-range index must fall back to the default source"
        );
    }

    #[test]
    fn required_build_matches_the_declared_tier_gates() {
        assert_eq!(
            required_build(MaterialKind::None),
            0,
            "the None material must not declare a build gate"
        );
        for material in [
            MaterialKind::FollowSystem,
            MaterialKind::Mica,
            MaterialKind::MicaAlt,
            MaterialKind::Acrylic,
        ] {
            assert_eq!(
                required_build(material),
                22621,
                "{material:?} must require Windows build 22621"
            );
        }
        assert_eq!(
            required_build(MaterialKind::Immersive),
            26100,
            "the immersive material must require Windows build 26100"
        );
        assert_eq!(
            required_build(MaterialKind::AcrylicTint),
            17134,
            "the tinted acrylic tier must use its own accent policy gate, not the Mica gate"
        );
    }

    #[test]
    fn native_availability_follows_the_per_tier_gates() {
        let standard = [
            MaterialKind::FollowSystem,
            MaterialKind::Mica,
            MaterialKind::MicaAlt,
            MaterialKind::Acrylic,
        ];
        for material in standard {
            assert!(
                !native_available(
                    material,
                    &BackdropCapabilities {
                        windows_build: Some(22620),
                        premultiplied_alpha_supported: true,
                        accent_policy_export: false,
                    }
                ),
                "{material:?} must not be native below build 22621"
            );
            assert!(
                native_available(
                    material,
                    &BackdropCapabilities {
                        windows_build: Some(22621),
                        premultiplied_alpha_supported: true,
                        accent_policy_export: false,
                    }
                ),
                "{material:?} must be native from build 22621 on"
            );
            assert!(
                !native_available(
                    material,
                    &BackdropCapabilities {
                        windows_build: Some(22621),
                        premultiplied_alpha_supported: false,
                        accent_policy_export: false,
                    }
                ),
                "{material:?} must not be native without premultiplied alpha support"
            );
            assert!(
                !native_available(
                    material,
                    &BackdropCapabilities {
                        windows_build: None,
                        premultiplied_alpha_supported: true,
                        accent_policy_export: false,
                    }
                ),
                "{material:?} must not be native when the build number is unknown"
            );
        }
        assert!(
            !native_available(
                MaterialKind::Immersive,
                &BackdropCapabilities {
                    windows_build: Some(22621),
                    premultiplied_alpha_supported: true,
                    accent_policy_export: false,
                }
            ),
            "the immersive material must not be native below build 26100"
        );
        assert!(
            !native_available(
                MaterialKind::Immersive,
                &BackdropCapabilities {
                    windows_build: Some(26100),
                    premultiplied_alpha_supported: true,
                    accent_policy_export: false,
                }
            ),
            "the immersive material must never be native without a confirmed system value"
        );
        assert_eq!(
            unavailable_reason(
                MaterialKind::Immersive,
                &BackdropCapabilities {
                    windows_build: Some(26100),
                    premultiplied_alpha_supported: true,
                    accent_policy_export: false,
                }
            ),
            Some(UnavailableReason::SystemChannelUnconfirmed),
            "the immersive material must report the unconfirmed system channel"
        );
        assert!(
            !native_available(
                MaterialKind::Immersive,
                &BackdropCapabilities {
                    windows_build: Some(26100),
                    premultiplied_alpha_supported: false,
                    accent_policy_export: false,
                }
            ),
            "the immersive material must not be native without premultiplied alpha support"
        );
    }

    #[test]
    fn the_accent_policy_tier_has_its_own_gate() {
        let on_gate = BackdropCapabilities {
            windows_build: Some(ACCENT_POLICY_ACRYLIC_MIN_BUILD),
            premultiplied_alpha_supported: true,
            accent_policy_export: true,
        };
        assert!(
            native_available(MaterialKind::AcrylicTint, &on_gate),
            "the tinted acrylic tier must be native on build 17134 with the export resolved"
        );
        assert_eq!(
            unavailable_reason(MaterialKind::AcrylicTint, &on_gate),
            None,
            "the tinted acrylic tier must be available when all three gates pass"
        );

        let below_gate = BackdropCapabilities {
            windows_build: Some(ACCENT_POLICY_ACRYLIC_MIN_BUILD - 1),
            premultiplied_alpha_supported: true,
            accent_policy_export: true,
        };
        assert_eq!(
            unavailable_reason(MaterialKind::AcrylicTint, &below_gate),
            Some(UnavailableReason::BuildTooLow {
                required: ACCENT_POLICY_ACRYLIC_MIN_BUILD,
            }),
            "the tinted acrylic tier must report its own build gate"
        );

        let no_export = BackdropCapabilities {
            windows_build: Some(22621),
            premultiplied_alpha_supported: true,
            accent_policy_export: false,
        };
        assert_eq!(
            unavailable_reason(MaterialKind::AcrylicTint, &no_export),
            Some(UnavailableReason::AccentPolicyUnavailable),
            "a missing accent policy export must disable only the tinted acrylic tier"
        );
        assert!(
            native_available(MaterialKind::Mica, &no_export),
            "the accent policy export must not gate the standard system material channel"
        );
        assert!(
            native_available(MaterialKind::Acrylic, &no_export),
            "the accent policy export must not gate the system acrylic channel"
        );
        assert_eq!(
            unavailable_reason(MaterialKind::AcrylicTint, &no_export),
            Some(UnavailableReason::AccentPolicyUnavailable),
            "the tinted acrylic tier must expose the missing export as its reason"
        );

        let no_premultiplied = BackdropCapabilities {
            windows_build: Some(22621),
            premultiplied_alpha_supported: false,
            accent_policy_export: true,
        };
        assert_eq!(
            unavailable_reason(MaterialKind::AcrylicTint, &no_premultiplied),
            Some(UnavailableReason::PremultipliedAlphaUnsupported),
            "the tinted acrylic tier still needs a premultiplied surface"
        );
    }

    #[test]
    fn the_none_material_is_free_of_any_gate() {
        let caps = BackdropCapabilities {
            windows_build: None,
            premultiplied_alpha_supported: false,
            accent_policy_export: false,
        };
        assert!(
            native_available(MaterialKind::None, &caps),
            "the None material must not be blocked by a platform gate"
        );
        assert_eq!(
            unavailable_reason(MaterialKind::None, &caps),
            None,
            "the None material must never report an unavailable reason"
        );
    }

    #[test]
    fn the_unavailable_reason_names_the_failing_gate() {
        let unknown = BackdropCapabilities {
            windows_build: None,
            premultiplied_alpha_supported: true,
            accent_policy_export: false,
        };
        assert_eq!(
            unavailable_reason(MaterialKind::Mica, &unknown),
            Some(UnavailableReason::BuildUnknown),
            "an unknown build number must be reported as unknown"
        );

        let too_low = BackdropCapabilities {
            windows_build: Some(19045),
            premultiplied_alpha_supported: true,
            accent_policy_export: false,
        };
        assert_eq!(
            unavailable_reason(MaterialKind::Mica, &too_low),
            Some(UnavailableReason::BuildTooLow {
                required: NATIVE_MICA_MIN_BUILD
            }),
            "a build number below the gate must report the required build"
        );
        assert_eq!(
            unavailable_reason(MaterialKind::Immersive, &too_low),
            Some(UnavailableReason::BuildTooLow {
                required: IMMERSIVE_BACKDROP_MIN_BUILD
            }),
            "the immersive material must report its own higher gate"
        );

        let no_premultiplied = BackdropCapabilities {
            windows_build: Some(26100),
            premultiplied_alpha_supported: false,
            accent_policy_export: false,
        };
        assert_eq!(
            unavailable_reason(MaterialKind::Mica, &no_premultiplied),
            Some(UnavailableReason::PremultipliedAlphaUnsupported),
            "a surface without premultiplied alpha must report that gate"
        );

        let available = BackdropCapabilities {
            windows_build: Some(26100),
            premultiplied_alpha_supported: true,
            accent_policy_export: false,
        };
        assert_eq!(
            unavailable_reason(MaterialKind::Mica, &available),
            None,
            "an available material must not report any reason"
        );
    }

    #[test]
    fn only_mica_and_its_variant_have_a_self_drawn_variant() {
        assert!(
            has_self_drawn_variant(MaterialKind::Mica),
            "standard Mica must have a self-drawn variant"
        );
        assert!(
            has_self_drawn_variant(MaterialKind::MicaAlt),
            "the Mica variant must have a self-drawn variant"
        );
        for material in [
            MaterialKind::None,
            MaterialKind::FollowSystem,
            MaterialKind::Acrylic,
            MaterialKind::Immersive,
            MaterialKind::AcrylicTint,
        ] {
            assert!(
                !has_self_drawn_variant(material),
                "{material:?} must not have a self-drawn variant"
            );
        }
    }

    #[test]
    fn every_combination_matches_the_declared_ladder() {
        let mut checked = 0usize;
        for material in MaterialKind::ALL {
            for source in BackdropSource::ALL {
                for case in &CAPABILITY_CASES {
                    let caps = caps_of(case);
                    let selection = BackdropSelection::new(material, source);
                    let actual = resolve_combination(selection, &caps);
                    let expected = expected_combination(material, source, case);
                    assert_eq!(
                        actual, expected,
                        "material {material:?} source {source:?} on the {} case must resolve as declared",
                        case.name
                    );
                    checked += 1;
                }
            }
        }
        assert_eq!(
            checked, 210,
            "the ladder must be pinned for every material, source and capability case"
        );
    }

    #[test]
    fn the_none_material_folds_the_source_axis() {
        let caps = BackdropCapabilities {
            windows_build: Some(26100),
            premultiplied_alpha_supported: true,
            accent_policy_export: true,
        };
        for source in BackdropSource::ALL {
            let combination =
                resolve_combination(BackdropSelection::new(MaterialKind::None, source), &caps);
            assert_eq!(
                combination,
                BackdropCombination {
                    material: MaterialKind::None,
                    source,
                    fallback: None,
                    unavailable: None,
                },
                "the None material must fold the source axis and keep the requested source"
            );
        }
    }

    #[test]
    fn an_explicit_native_choice_reports_the_capability_shortfall() {
        let caps = BackdropCapabilities {
            windows_build: Some(19045),
            premultiplied_alpha_supported: true,
            accent_policy_export: false,
        };
        let combination = resolve_combination(
            BackdropSelection::new(MaterialKind::Mica, BackdropSource::Native),
            &caps,
        );
        assert_eq!(
            combination,
            BackdropCombination {
                material: MaterialKind::Mica,
                source: BackdropSource::SelfDrawn,
                fallback: None,
                unavailable: Some(UnavailableReason::BuildTooLow {
                    required: NATIVE_MICA_MIN_BUILD
                }),
            },
            "a capability shortfall must be reported as unavailable, not as a fallback"
        );

        let no_variant = resolve_combination(
            BackdropSelection::new(MaterialKind::Acrylic, BackdropSource::Native),
            &caps,
        );
        assert_eq!(
            no_variant,
            BackdropCombination {
                material: MaterialKind::None,
                source: BackdropSource::Native,
                fallback: None,
                unavailable: Some(UnavailableReason::BuildTooLow {
                    required: NATIVE_MICA_MIN_BUILD
                }),
            },
            "a material without a self-drawn variant leaves no backdrop at all"
        );
    }

    #[test]
    fn an_illegal_self_drawn_choice_keeps_the_material_first() {
        let caps = BackdropCapabilities {
            windows_build: Some(26100),
            premultiplied_alpha_supported: true,
            accent_policy_export: false,
        };
        let combination = resolve_combination(
            BackdropSelection::new(MaterialKind::Acrylic, BackdropSource::SelfDrawn),
            &caps,
        );
        assert_eq!(
            combination,
            BackdropCombination {
                material: MaterialKind::Acrylic,
                source: BackdropSource::Native,
                fallback: Some(FallbackReason::NoSelfDrawnVariant {
                    material: MaterialKind::Acrylic
                }),
                unavailable: None,
            },
            "an illegal combination must keep the material and switch the source"
        );

        let weak = BackdropCapabilities {
            windows_build: Some(19045),
            premultiplied_alpha_supported: true,
            accent_policy_export: false,
        };
        let fallback = resolve_combination(
            BackdropSelection::new(MaterialKind::Acrylic, BackdropSource::SelfDrawn),
            &weak,
        );
        assert_eq!(
            fallback,
            BackdropCombination {
                material: MaterialKind::Mica,
                source: BackdropSource::SelfDrawn,
                fallback: Some(FallbackReason::NoSelfDrawnVariant {
                    material: MaterialKind::Acrylic
                }),
                unavailable: None,
            },
            "without a native path the fallback must keep the source and switch the material"
        );
    }

    #[test]
    fn an_auto_choice_always_lands_on_a_usable_combination() {
        let weak = BackdropCapabilities {
            windows_build: Some(19045),
            premultiplied_alpha_supported: true,
            accent_policy_export: false,
        };
        for material in MaterialKind::ALL {
            let combination = resolve_combination(
                BackdropSelection::new(material, BackdropSource::Auto),
                &weak,
            );
            if material == MaterialKind::None {
                assert_eq!(combination.source, BackdropSource::Auto);
                assert_eq!(combination.material, MaterialKind::None);
                assert_eq!(combination.fallback, None);
                continue;
            }
            assert_ne!(
                combination.source,
                BackdropSource::Auto,
                "the auto source must always resolve to a concrete source"
            );
            assert!(
                combination.material != MaterialKind::None,
                "the auto source must always land on a material, got {combination:?}"
            );
            assert!(
                combination.fallback.is_some(),
                "the auto source must report why it fell back, got {combination:?}"
            );
        }
    }

    #[test]
    fn reasons_expose_displayable_english_text() {
        let fallback = FallbackReason::NativeUnavailable {
            material: MaterialKind::Mica,
        };
        assert!(!fallback.label().is_empty());
        assert!(!fallback.description().is_empty());
        assert!(
            fallback.description().contains("Mica"),
            "the fallback description must name the material"
        );

        let illegal = FallbackReason::NoSelfDrawnVariant {
            material: MaterialKind::Acrylic,
        };
        assert!(!illegal.label().is_empty());
        assert!(!illegal.description().is_empty());
        assert!(
            illegal.description().contains("Acrylic"),
            "the fallback description must name the material"
        );

        for reason in [
            UnavailableReason::BuildTooLow { required: 22621 },
            UnavailableReason::BuildUnknown,
            UnavailableReason::PremultipliedAlphaUnsupported,
            UnavailableReason::SystemChannelUnconfirmed,
            UnavailableReason::AccentPolicyUnavailable,
        ] {
            assert!(!reason.label().is_empty());
            assert!(!reason.description().is_empty());
        }
        assert!(
            UnavailableReason::BuildTooLow { required: 22621 }
                .description()
                .contains("22621"),
            "the build gate description must name the required build"
        );
    }

    #[test]
    fn the_baseline_capability_follows_the_legacy_gate() {
        assert!(
            BackdropCapabilities {
                windows_build: Some(22621),
                premultiplied_alpha_supported: true,
                accent_policy_export: false,
            }
            .baseline_native_available(),
            "the baseline must be available from build 22621 with premultiplied alpha"
        );
        assert!(
            !BackdropCapabilities {
                windows_build: Some(22620),
                premultiplied_alpha_supported: true,
                accent_policy_export: false,
            }
            .baseline_native_available(),
            "the baseline must be unavailable below build 22621"
        );
        assert!(
            !BackdropCapabilities {
                windows_build: None,
                premultiplied_alpha_supported: true,
                accent_policy_export: false,
            }
            .baseline_native_available(),
            "the baseline must be unavailable when the build number is unknown"
        );
        assert!(
            !BackdropCapabilities {
                windows_build: Some(26100),
                premultiplied_alpha_supported: false,
                accent_policy_export: false,
            }
            .baseline_native_available(),
            "the baseline must be unavailable without premultiplied alpha"
        );
    }
}
