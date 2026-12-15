//! 分段控件的方向键导航、自定义槽位宽度与禁用槽位测试。
//!

use unbound_math::Rect;
use unbound_widgets::ControlState;
use unbound_widgets::segmented::{
    SegmentedDesc, SegmentedKey, SegmentedTokens, emit_segmented_segment, reduce_segmented_key,
};

fn desc() -> SegmentedDesc {
    SegmentedDesc::new(
        Rect::new(0.0, 0.0, 300.0, 32.0),
        &["Light", "Dark", "System"],
    )
}

#[test]
fn item_widths_drive_the_cells() {
    let desc = desc().with_item_widths(vec![60.0, 90.0, 150.0]);
    assert_eq!(desc.cell_rect(0).origin.x, 0.0);
    assert_eq!(desc.cell_rect(0).size.x, 60.0);
    assert_eq!(desc.cell_rect(1).origin.x, 60.0);
    assert_eq!(desc.cell_rect(1).size.x, 90.0);
    assert_eq!(desc.cell_rect(2).origin.x, 150.0);
    assert_eq!(desc.cell_rect(2).size.x, 150.0);
}

#[test]
fn the_thumb_interpolates_over_variable_widths() {
    let desc = desc()
        .with_item_widths(vec![60.0, 90.0, 150.0])
        .with_thumb(1.5);
    let thumb = desc.thumb_rect();
    // 60 + 90 * 0.5 + 内边距 2。
    assert!((thumb.origin.x - 107.0).abs() < 0.01);
    // 90 + 60 * 0.5 - 2 * 内边距。
    assert!((thumb.size.x - 116.0).abs() < 0.01);
}

#[test]
fn arrow_keys_wrap_around_the_row() {
    let desc = desc();
    assert_eq!(reduce_segmented_key(&desc, 0, SegmentedKey::ArrowLeft), 2);
    assert_eq!(reduce_segmented_key(&desc, 2, SegmentedKey::ArrowRight), 0);
    assert_eq!(reduce_segmented_key(&desc, 0, SegmentedKey::ArrowRight), 1);
}

#[test]
fn arrow_keys_skip_disabled_slots() {
    // 槽位 1 已禁用。
    let desc = desc().with_disabled_mask(0b010);
    assert_eq!(reduce_segmented_key(&desc, 0, SegmentedKey::ArrowRight), 2);
    assert_eq!(reduce_segmented_key(&desc, 2, SegmentedKey::ArrowLeft), 0);
    assert_eq!(reduce_segmented_key(&desc, 2, SegmentedKey::ArrowRight), 0);
}

#[test]
fn all_disabled_slots_keep_the_selection() {
    let desc = desc().with_disabled_mask(0b111);
    assert_eq!(reduce_segmented_key(&desc, 1, SegmentedKey::ArrowRight), 1);
    assert_eq!(reduce_segmented_key(&desc, 1, SegmentedKey::ArrowLeft), 1);
}

#[test]
fn a_disabled_slot_leaves_the_hit_set() {
    let desc = desc().with_disabled_mask(0b010);
    let tokens = SegmentedTokens::standard();

    let disabled = emit_segmented_segment(1, &desc, 1, ControlState::default(), &[], tokens);
    assert!(disabled.hit.is_none());
    assert!(!disabled.focusable);
    assert!(disabled.a11y.expect("still reachable").disabled);

    let enabled = emit_segmented_segment(0, &desc, 0, ControlState::default(), &[], tokens);
    assert!(enabled.hit.is_some());
    assert!(enabled.focusable);
}

#[test]
fn with_disabled_round_trips_one_bit() {
    let desc = desc().with_disabled(1, true);
    assert!(desc.is_disabled(1));
    assert!(!desc.is_disabled(0));
    let desc = desc.with_disabled(1, false);
    assert!(!desc.is_disabled(1));
}

#[test]
fn restrained_selection_across_themes_for_segmented_and_toggle_split_button() {
    use unbound_theme::{ThemeKind, ThemeSet, Token};
    use unbound_widgets::segmented::emit_segmented;
    use unbound_widgets::toggle_split_button::{
        ToggleSplitButtonDesc, ToggleSplitButtonState, emit_toggle_split_button,
    };

    let seg = desc().with_selected(1);
    let seg_out = emit_segmented(
        10,
        &seg,
        ControlState {
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        },
    );
    let seg_disabled = emit_segmented(
        10,
        &seg,
        ControlState {
            disabled: true,
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        },
    );

    let tsb = ToggleSplitButtonDesc::new(Rect::new(0.0, 0.0, 160.0, 32.0), "Snap");
    let tsb_checked = emit_toggle_split_button(
        20,
        &tsb,
        &ToggleSplitButtonState {
            checked: true,
            menu_open: false,
        },
        ControlState {
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        },
        &mut [],
    );
    let tsb_unchecked = emit_toggle_split_button(
        20,
        &tsb,
        &ToggleSplitButtonState::new(),
        ControlState::default(),
        &mut [],
    );
    assert_eq!(seg_out.primitives.len(), seg_disabled.primitives.len());
    assert_eq!(tsb_checked.primitives.len(), tsb_unchecked.primitives.len());
    assert!(seg_out.focus_visual.is_some());
    assert!(seg_disabled.focus_visual.is_none());
    assert!(tsb_checked.focus_visual.is_some());

    // 三套主题（Light / Dark / HighContrast）下柔底与指示条颜色必须清晰可辨且不相等。
    for kind in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast] {
        let themes = ThemeSet::standard();
        let palette = themes.palette(kind);
        let soft = palette.color(Token::PRIMARY_SOFT);
        let accent = palette.color(Token::PRIMARY);
        let text = palette.color(Token::TEXT_PRIMARY);
        assert_ne!(
            soft, accent,
            "{kind:?} PRIMARY_SOFT must differ from PRIMARY"
        );
        assert_ne!(
            soft, text,
            "{kind:?} TEXT_PRIMARY must differ from PRIMARY_SOFT"
        );
    }
}
