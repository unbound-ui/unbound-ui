//! 滑块键盘步进、垂直几何布局与双滑块区间测试。

use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_widgets::ControlState;
use unbound_widgets::slider::{
    Orientation, SliderDesc, SliderKey, SliderTokens, emit_slider, reduce_slider_key,
    value_from_pointer,
};

fn desc() -> SliderDesc {
    SliderDesc::new(
        Rect::new(0.0, 0.0, 200.0, 32.0),
        "Density",
        50.0,
        0.0,
        100.0,
    )
    .with_step(5.0)
}

#[test]
fn the_arrow_keys_step_down_and_up() {
    let desc = desc();
    assert_eq!(reduce_slider_key(&desc, SliderKey::Left), 45.0);
    assert_eq!(reduce_slider_key(&desc, SliderKey::Down), 45.0);
    assert_eq!(reduce_slider_key(&desc, SliderKey::Right), 55.0);
    assert_eq!(reduce_slider_key(&desc, SliderKey::Up), 55.0);
}

#[test]
fn page_keys_move_ten_steps_and_home_end_jump_to_the_bounds() {
    let desc = desc();
    let top = SliderDesc::new(desc.rect, "Density", 90.0, 0.0, 100.0).with_step(5.0);
    assert_eq!(reduce_slider_key(&top, SliderKey::PageUp), 100.0);
    let bottom = SliderDesc::new(desc.rect, "Density", 10.0, 0.0, 100.0).with_step(5.0);
    assert_eq!(reduce_slider_key(&bottom, SliderKey::PageDown), 0.0);
    assert_eq!(reduce_slider_key(&desc, SliderKey::Home), 0.0);
    assert_eq!(reduce_slider_key(&desc, SliderKey::End), 100.0);
}

#[test]
fn a_continuous_slider_steps_by_one_percent_of_the_span() {
    let desc = SliderDesc::new(
        Rect::new(0.0, 0.0, 200.0, 32.0),
        "Density",
        50.0,
        0.0,
        100.0,
    );
    assert_eq!(reduce_slider_key(&desc, SliderKey::Left), 49.0);
    assert_eq!(reduce_slider_key(&desc, SliderKey::Right), 51.0);
}

#[test]
fn a_vertical_slider_runs_bottom_to_top() {
    let mut desc = desc().with_orientation(Orientation::Vertical);
    desc.label.clear();
    desc.rect = Rect::new(0.0, 0.0, 32.0, 200.0);
    let track = desc.track_rect();
    assert_eq!(track.origin.x, 14.0);
    assert_eq!(track.origin.y, 11.0);
    assert_eq!(track.size.x, 4.0);
    assert_eq!(track.size.y, 178.0);

    desc.value = 0.0;
    assert_eq!(desc.thumb_rect().origin.y, 179.0);
    assert!(desc.thumb_rect().max().y + 1.0 <= desc.rect.max().y);
    desc.value = 100.0;
    assert_eq!(desc.thumb_rect().origin.y, 1.0);
    assert!(desc.thumb_rect().origin.y - 1.0 >= desc.rect.origin.y);
    desc.value = 50.0;
    assert_eq!(desc.thumb_rect().origin.y, 90.0);

    assert_eq!(value_from_pointer(Vec2::new(0.0, 0.0), &desc), 100.0);
    assert_eq!(
        value_from_pointer(Vec2::new(0.0, track.origin.y), &desc),
        100.0
    );
    assert_eq!(value_from_pointer(Vec2::new(0.0, 100.0), &desc), 50.0);
    assert_eq!(
        value_from_pointer(Vec2::new(0.0, track.max().y), &desc),
        0.0
    );
    assert_eq!(value_from_pointer(Vec2::new(0.0, 200.0), &desc), 0.0);
}

#[test]
fn a_range_fills_between_the_two_thumbs() {
    let desc = SliderDesc::new(
        Rect::new(0.0, 0.0, 200.0, 32.0),
        "Density",
        75.0,
        0.0,
        100.0,
    )
    .with_step(5.0)
    .with_range_start(25.0);
    let track = desc.track_rect();
    let fill = desc.fill_rect();
    assert_eq!(fill.origin.x, track.origin.x + track.size.x * 0.25);
    assert_eq!(fill.size.x, track.size.x * 0.5);
    assert_eq!(
        desc.range_start_thumb_rect().map(|thumb| thumb.origin.x),
        Some(track.origin.x + track.size.x * 0.25 - desc.thumb_size * 0.5)
    );
    assert_eq!(
        desc.thumb_rect().origin.x,
        track.origin.x + track.size.x * 0.75 - desc.thumb_size * 0.5
    );
}

#[test]
fn a_single_thumb_has_no_range_start() {
    let desc = desc();
    assert!(desc.range_start_thumb_rect().is_none());
    assert_eq!(desc.fill_rect().origin.x, desc.track_rect().origin.x);
}

#[test]
fn ticks_and_the_tooltip_add_their_own_primitives() {
    let tokens = SliderTokens::standard();
    let plain = SliderDesc::new(desc().rect, "Density", 50.0, 0.0, 100.0)
        .with_step(25.0)
        .with_ticks(true);
    assert_eq!(plain.tick_ratios().len(), 5);
    let output = emit_slider(1, &plain, ControlState::default(), &[], tokens);
    // 轨道、填充、五个刻度、拇指外盘、拇指内圆点（焦点框由声明式 FocusVisualSpec 承担）。
    assert_eq!(output.primitives.len(), 9);

    let with_tooltip = desc().with_value_tooltip(true);
    let tooltip = with_tooltip.tooltip_rect();
    assert_eq!(tooltip.size, Vec2::new(40.0, 20.0));
    assert!(
        tooltip.max().y <= with_tooltip.thumb_rect().origin.y,
        "the tooltip sits above the thumb"
    );
}

#[test]
fn a_disabled_slider_paints_the_disabled_slots() {
    let tokens = SliderTokens::standard();
    let output = emit_slider(
        1,
        &desc(),
        ControlState {
            disabled: true,
            ..ControlState::default()
        },
        &[],
        tokens,
    );
    assert_eq!(
        output.primitives[0].fill_token_or_uv,
        tokens.track_disabled.raw() as u32
    );
    assert_eq!(
        output.primitives[1].fill_token_or_uv,
        tokens.fill_disabled.raw() as u32
    );
    assert_eq!(
        output.primitives[2].fill_token_or_uv,
        Token::SLIDER_THUMB_DISK.raw() as u32
    );
    assert_eq!(
        output.primitives[3].fill_token_or_uv,
        tokens.thumb_disabled.raw() as u32
    );
}

#[test]
fn thumb_with_bleed_stays_within_bounds_for_horizontal_vertical_and_range_sliders() {
    let bleed = 1.0_f32;

    // Horizontal single thumb at 0% and 100%
    for value in [0.0_f32, 100.0] {
        let s = SliderDesc::new(Rect::new(12.0, 8.0, 200.0, 32.0), "", value, 0.0, 100.0);
        let thumb = s.thumb_rect();
        assert!(thumb.origin.x - bleed >= s.rect.origin.x);
        assert!(thumb.max().x + bleed <= s.rect.max().x);
    }

    // Vertical single thumb at 0% and 100%
    for value in [0.0_f32, 100.0] {
        let s = SliderDesc::new(Rect::new(12.0, 8.0, 32.0, 200.0), "", value, 0.0, 100.0)
            .with_orientation(Orientation::Vertical);
        let thumb = s.thumb_rect();
        assert!(thumb.origin.y - bleed >= s.rect.origin.y);
        assert!(thumb.max().y + bleed <= s.rect.max().y);
    }

    // Dual-thumb range slider at 0% and 100% (horizontal & vertical)
    let h_range = SliderDesc::new(Rect::new(12.0, 8.0, 200.0, 32.0), "", 100.0, 0.0, 100.0)
        .with_range_start(0.0);
    let start_h = h_range.range_start_thumb_rect().expect("range start thumb");
    let end_h = h_range.thumb_rect();
    assert!(start_h.origin.x - bleed >= h_range.rect.origin.x);
    assert!(end_h.max().x + bleed <= h_range.rect.max().x);

    let v_range = SliderDesc::new(Rect::new(12.0, 8.0, 32.0, 200.0), "", 100.0, 0.0, 100.0)
        .with_orientation(Orientation::Vertical)
        .with_range_start(0.0);
    let start_v = v_range.range_start_thumb_rect().expect("range start thumb");
    let end_v = v_range.thumb_rect();
    assert!(start_v.max().y + bleed <= v_range.rect.max().y);
    assert!(end_v.origin.y - bleed >= v_range.rect.origin.y);
}
