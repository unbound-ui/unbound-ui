//! 工单 #2322：爆炸视图图层树行内逐层可见性、Solo 与同色背景归并开关的 HUD 契约测试。

use unbound_devtools::{
    EXPLODED_HUD_KEY_BASE, ExplodedHudControl, ExplodedHudLayerRow, ExplodedHudState,
    ExplodedZBand, decode_exploded_hud_key, emit_exploded_hud, is_exploded_hud_key,
};
use unbound_math::Rect;

fn layer_row(layer: u16, hidden: bool) -> ExplodedHudLayerRow {
    ExplodedHudLayerRow {
        layer,
        label: format!("L{layer} · Panel · 6p"),
        z_band: ExplodedZBand::Flow,
        tree_depth: 3,
        primitive_count: 6,
        hidden,
        background_only: true,
        redundant_background: false,
        color_rgba: [32, 32, 32, 255],
    }
}

#[test]
fn dynamic_layer_row_keys_roundtrip_through_decode() {
    for layer in [0u16, 1, 7, 255, 4096] {
        let visibility = ExplodedHudControl::ToggleLayerVisibility(layer);
        let solo = ExplodedHudControl::SoloLayer(layer);
        assert!(is_exploded_hud_key(visibility.key()));
        assert_ne!(visibility.key(), solo.key());
        assert_eq!(decode_exploded_hud_key(visibility.key()), Some(visibility));
        assert_eq!(decode_exploded_hud_key(solo.key()), Some(solo));
        assert_eq!(visibility.key() & !0xFFFF_FFFF, EXPLODED_HUD_KEY_BASE);
    }
}

#[test]
fn layer_tree_rows_emit_visibility_and_solo_hit_regions() {
    let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let state = ExplodedHudState {
        layer_count: 3,
        filter_menu_open: true,
        merge_backgrounds: true,
        hidden_layer_count: 1,
        layers: vec![layer_row(0, false), layer_row(5, true)],
        ..ExplodedHudState::default()
    };
    let hud = emit_exploded_hud(viewport, &state);
    assert!(hud.layout.filter_menu_rect.is_some());
    let hits: Vec<u64> = hud
        .output
        .hit
        .iter()
        .chain(hud.output.sub_hits.iter())
        .map(|hit| hit.node)
        .collect();
    for layer in [0u16, 5] {
        for control in [
            ExplodedHudControl::ToggleLayerVisibility(layer),
            ExplodedHudControl::SoloLayer(layer),
        ] {
            assert!(
                hits.contains(&control.key()),
                "layer tree row control {control:?} must emit a hit region"
            );
        }
    }
    assert!(
        hits.contains(&ExplodedHudControl::ToggleMergeBackgrounds.key()),
        "merge-backgrounds toggle must emit a hit region"
    );
    assert!(
        hud.output
            .primitives
            .iter()
            .all(|prim| prim.depth_u16() <= unbound_devtools::EXPLODED_HUD_Z_MAX),
        "layer tree primitives must stay inside the reserved HUD z range"
    );
}

#[test]
fn hidden_layer_row_stays_listed_with_eye_off_state() {
    let viewport = Rect::new(0.0, 0.0, 900.0, 700.0);
    let state = ExplodedHudState {
        layer_count: 2,
        filter_menu_open: true,
        layers: vec![layer_row(0, false), layer_row(3, true)],
        ..ExplodedHudState::default()
    };
    let hud = emit_exploded_hud(viewport, &state);
    let rows: Vec<&ExplodedHudLayerRow> = state.layers.iter().collect();
    assert_eq!(rows.len(), 2);
    assert!(!rows[0].hidden && rows[1].hidden);
    let hidden_key = ExplodedHudControl::ToggleLayerVisibility(3).key();
    assert!(
        hud.output
            .sub_hits
            .iter()
            .chain(hud.output.hit.iter())
            .any(|hit| hit.node == hidden_key)
    );
}
