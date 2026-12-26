use unbound_backdrop::{
    BackdropCapabilities, BackdropCompositeAlpha, BackdropInputs, BackdropPlan, BackdropSelection,
    BackdropSource, DwmMaterial, FallbackReason, MaterialKind, NATIVE_MICA_MIN_BUILD, PixelRect,
    UnavailableReason, WallpaperTexture, has_self_drawn_variant, required_build,
    system_material_request,
};

const SCREEN: PixelRect = PixelRect::new(0, 0, 1920, 1080);

const WINDOW: PixelRect = PixelRect::new(480, 270, 960, 540);

#[derive(Clone, Copy, Debug, PartialEq)]
struct SourceExpectation {
    source: BackdropSource,
    fallback: Option<FallbackReason>,
    unavailable: Option<UnavailableReason>,
    material: DwmMaterial,
    clear_alpha: f32,
    has_texture: bool,
    root_transparent_ready: bool,
    root_transparent_not_ready: bool,
}

const NATIVE_AVAILABLE: SourceExpectation = SourceExpectation {
    source: BackdropSource::Native,
    fallback: None,
    unavailable: None,
    material: DwmMaterial::MicaAlt,
    clear_alpha: 0.0,
    has_texture: false,
    root_transparent_ready: true,
    root_transparent_not_ready: true,
};

const AUTO_FALLBACK: SourceExpectation = SourceExpectation {
    source: BackdropSource::SelfDrawn,
    fallback: Some(FallbackReason::NativeUnavailable {
        material: MaterialKind::MicaAlt,
    }),
    unavailable: None,
    material: DwmMaterial::None,
    clear_alpha: 1.0,
    has_texture: true,
    root_transparent_ready: true,
    root_transparent_not_ready: false,
};

const SELF_DRAWN: SourceExpectation = SourceExpectation {
    source: BackdropSource::SelfDrawn,
    fallback: None,
    unavailable: None,
    material: DwmMaterial::None,
    clear_alpha: 1.0,
    has_texture: true,
    root_transparent_ready: true,
    root_transparent_not_ready: false,
};

fn native_unavailable(reason: UnavailableReason) -> SourceExpectation {
    SourceExpectation {
        source: BackdropSource::SelfDrawn,
        fallback: None,
        unavailable: Some(reason),
        material: DwmMaterial::None,
        clear_alpha: 1.0,
        has_texture: true,
        root_transparent_ready: true,
        root_transparent_not_ready: false,
    }
}

#[derive(Clone, Copy, Debug)]
struct CapabilityCase {
    name: &'static str,
    build: Option<u32>,
    premultiplied: bool,
    rows: [SourceExpectation; 3],
}

fn capability_cases() -> Vec<CapabilityCase> {
    vec![
        CapabilityCase {
            name: "unknown build",
            build: None,
            premultiplied: true,
            rows: [
                AUTO_FALLBACK,
                native_unavailable(UnavailableReason::BuildUnknown),
                SELF_DRAWN,
            ],
        },
        CapabilityCase {
            name: "unknown build without premultiplied alpha",
            build: None,
            premultiplied: false,
            rows: [
                AUTO_FALLBACK,
                native_unavailable(UnavailableReason::BuildUnknown),
                SELF_DRAWN,
            ],
        },
        CapabilityCase {
            name: "build just below the mica gate",
            build: Some(22620),
            premultiplied: true,
            rows: [
                AUTO_FALLBACK,
                native_unavailable(UnavailableReason::BuildTooLow {
                    required: NATIVE_MICA_MIN_BUILD,
                }),
                SELF_DRAWN,
            ],
        },
        CapabilityCase {
            name: "build just below the mica gate without premultiplied alpha",
            build: Some(22620),
            premultiplied: false,
            rows: [
                AUTO_FALLBACK,
                native_unavailable(UnavailableReason::BuildTooLow {
                    required: NATIVE_MICA_MIN_BUILD,
                }),
                SELF_DRAWN,
            ],
        },
        CapabilityCase {
            name: "build on the mica gate",
            build: Some(22621),
            premultiplied: true,
            rows: [NATIVE_AVAILABLE, NATIVE_AVAILABLE, SELF_DRAWN],
        },
        CapabilityCase {
            name: "build on the mica gate without premultiplied alpha",
            build: Some(22621),
            premultiplied: false,
            rows: [
                AUTO_FALLBACK,
                native_unavailable(UnavailableReason::PremultipliedAlphaUnsupported),
                SELF_DRAWN,
            ],
        },
        CapabilityCase {
            name: "build on the immersive gate",
            build: Some(26100),
            premultiplied: true,
            rows: [NATIVE_AVAILABLE, NATIVE_AVAILABLE, SELF_DRAWN],
        },
        CapabilityCase {
            name: "build on the immersive gate without premultiplied alpha",
            build: Some(26100),
            premultiplied: false,
            rows: [
                AUTO_FALLBACK,
                native_unavailable(UnavailableReason::PremultipliedAlphaUnsupported),
                SELF_DRAWN,
            ],
        },
    ]
}

fn inputs(
    material: MaterialKind,
    source: BackdropSource,
    build: Option<u32>,
    premultiplied: bool,
    self_drawn_ready: bool,
) -> BackdropInputs {
    BackdropInputs {
        selection: BackdropSelection::new(material, source),
        windows_build: build,
        premultiplied_alpha_supported: premultiplied,
        accent_policy_export: false,
        accent_tint_argb: 0,
        window_screen_rect: Some(WINDOW),
        primary_screen_rect: Some(SCREEN),
        primary_screen_scale: 1.5,
        dark: false,
        self_drawn_ready,
        strength: 1.0,
        window_active: true,
    }
}

#[test]
fn mica_alt_resolves_every_capability_and_source_case() {
    let mut checked = 0usize;
    for case in capability_cases() {
        for (index, source) in BackdropSource::ALL.into_iter().enumerate() {
            let expected = case.rows[index];
            for ready in [false, true] {
                let plan = BackdropPlan::derive(inputs(
                    MaterialKind::MicaAlt,
                    source,
                    case.build,
                    case.premultiplied,
                    ready,
                ));
                let label = format!(
                    "source {source:?} on the {} case (ready = {ready})",
                    case.name
                );
                assert_eq!(plan.material_kind, MaterialKind::MicaAlt, "{label}");
                assert_eq!(plan.source, expected.source, "{label}");
                assert_eq!(plan.fallback, expected.fallback, "{label}");
                assert_eq!(plan.unavailable, expected.unavailable, "{label}");
                assert_eq!(plan.material, expected.material, "{label}");
                assert_eq!(plan.clear_alpha, expected.clear_alpha, "{label}");
                assert_eq!(
                    plan.texture.is_some(),
                    expected.has_texture,
                    "{label} must decide about the self-drawn texture"
                );
                let root_transparent = if ready {
                    expected.root_transparent_ready
                } else {
                    expected.root_transparent_not_ready
                };
                assert_eq!(
                    plan.root_background_transparent, root_transparent,
                    "{label} must follow the texture readiness"
                );
            }
            checked += 1;
        }
    }
    assert_eq!(
        checked, 24,
        "the mica variant must be pinned for every source and capability case"
    );
}

#[test]
fn mica_alt_shares_the_gate_with_standard_mica() {
    assert_eq!(
        required_build(MaterialKind::MicaAlt),
        NATIVE_MICA_MIN_BUILD,
        "the mica variant must share the standard mica build gate"
    );
    assert_eq!(
        required_build(MaterialKind::MicaAlt),
        required_build(MaterialKind::Mica),
        "the mica variant must not raise the build gate above standard mica"
    );
    assert!(
        has_self_drawn_variant(MaterialKind::MicaAlt),
        "the mica variant must have a self-drawn variant"
    );
    for case in capability_cases() {
        let caps = BackdropCapabilities {
            windows_build: case.build,
            premultiplied_alpha_supported: case.premultiplied,
            accent_policy_export: false,
        };
        let mica = BackdropPlan::derive(inputs(
            MaterialKind::Mica,
            BackdropSource::Auto,
            case.build,
            case.premultiplied,
            false,
        ));
        let mica_alt = BackdropPlan::derive(inputs(
            MaterialKind::MicaAlt,
            BackdropSource::Auto,
            case.build,
            case.premultiplied,
            false,
        ));
        assert_eq!(
            mica.source, mica_alt.source,
            "the mica variant must reach the same source on the {} case",
            case.name
        );
        assert_eq!(
            mica.unavailable, mica_alt.unavailable,
            "the mica variant must report the same capability shortfall on the {} case",
            case.name
        );
        assert_eq!(
            mica.fallback.is_some(),
            mica_alt.fallback.is_some(),
            "the mica variant must fall back under the same conditions on the {} case",
            case.name
        );
        assert_eq!(
            caps.baseline_native_available(),
            mica_alt.composition == BackdropCompositeAlpha::PreMultiplied,
            "the mica variant must follow the platform baseline on the {} case",
            case.name
        );
    }
}

#[test]
fn mica_alt_requests_its_own_system_material() {
    assert_eq!(
        system_material_request(MaterialKind::MicaAlt),
        Some(DwmMaterial::MicaAlt),
        "the mica variant must request its own system material"
    );
    assert_ne!(
        system_material_request(MaterialKind::MicaAlt),
        system_material_request(MaterialKind::Mica),
        "the mica variant must not be confused with standard mica"
    );
    let native = BackdropPlan::derive(inputs(
        MaterialKind::MicaAlt,
        BackdropSource::Native,
        Some(26100),
        true,
        false,
    ));
    assert_eq!(native.material, DwmMaterial::MicaAlt);
    assert_eq!(
        native.clear_alpha, 0.0,
        "a native material must clear the surface fully"
    );
    assert!(
        native.root_background_transparent,
        "a native material must let the root background show through"
    );
    assert!(
        native.texture.is_none(),
        "the native path must not generate a self-drawn texture"
    );
}

#[test]
fn mica_alt_and_standard_mica_agree_on_the_self_drawn_path() {
    for case in capability_cases() {
        for ready in [false, true] {
            let mica = BackdropPlan::derive(inputs(
                MaterialKind::Mica,
                BackdropSource::SelfDrawn,
                case.build,
                case.premultiplied,
                ready,
            ));
            let mica_alt = BackdropPlan::derive(inputs(
                MaterialKind::MicaAlt,
                BackdropSource::SelfDrawn,
                case.build,
                case.premultiplied,
                ready,
            ));
            let label = format!("the {} case (ready = {ready})", case.name);
            let mica_texture = mica.texture.expect("mica must draw a texture");
            let mica_alt_texture = mica_alt.texture.expect("the variant must draw a texture");
            assert_eq!(
                mica_texture.material,
                MaterialKind::Mica,
                "{label} must carry the standard mica recipe"
            );
            assert_eq!(
                mica_alt_texture.material,
                MaterialKind::MicaAlt,
                "{label} must carry the variant recipe"
            );
            assert_eq!(
                WallpaperTexture {
                    material: MaterialKind::Mica,
                    ..mica_alt_texture
                },
                mica_texture,
                "{label} must share every texture parameter except the material"
            );
            assert_eq!(mica.clear_alpha, mica_alt.clear_alpha, "{label}");
            assert_eq!(
                mica.root_background_transparent, mica_alt.root_background_transparent,
                "{label} must have the same root transparency"
            );
            assert_eq!(mica.material, DwmMaterial::None, "{label}");
            assert_eq!(
                mica_alt.material,
                DwmMaterial::None,
                "{label} must not request any system material"
            );
            assert_eq!(mica.uv, mica_alt.uv, "{label} must sample the same region");
            assert_eq!(mica.source, mica_alt.source, "{label}");
            assert_eq!(mica.fallback, mica_alt.fallback, "{label}");
            assert_eq!(mica.unavailable, mica_alt.unavailable, "{label}");
        }
    }
}

#[test]
fn the_self_drawn_texture_needs_known_geometry() {
    let mut input = inputs(
        MaterialKind::MicaAlt,
        BackdropSource::SelfDrawn,
        Some(26100),
        true,
        false,
    );
    input.window_screen_rect = None;
    let plan = BackdropPlan::derive(input);
    assert_eq!(plan.source, BackdropSource::SelfDrawn);
    assert!(
        plan.texture.is_none(),
        "an unknown window rect must leave the self-drawn path without a texture"
    );
    assert_eq!(plan.clear_alpha, 1.0);
    assert_eq!(plan.material, DwmMaterial::None);
}

#[test]
fn switching_between_mica_and_mica_alt_keeps_the_surface_composition() {
    for case in capability_cases() {
        let mica = BackdropPlan::derive(inputs(
            MaterialKind::Mica,
            BackdropSource::Native,
            case.build,
            case.premultiplied,
            false,
        ));
        let mica_alt = BackdropPlan::derive(inputs(
            MaterialKind::MicaAlt,
            BackdropSource::Native,
            case.build,
            case.premultiplied,
            false,
        ));
        assert_eq!(
            mica.composition, mica_alt.composition,
            "the mica variant must not reconfigure the surface on the {} case",
            case.name
        );
    }
}
