//! 按钮的尺寸、图标、加载态与键盘激活行为测试。

use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags, PrimType, SubElement};
use unbound_icons::IconAtlas;
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_widgets::button::{
    self, BUTTON_LOADING_SIZE, ButtonDesc, ButtonSize, ButtonVariant, keyboard_activation,
};
use unbound_widgets::{ControlState, PointerPhase};
use unbound_widgets::{IconEmitContext, WidgetIcon};

fn desc() -> ButtonDesc {
    ButtonDesc::new(Rect::new(10.0, 10.0, 160.0, 36.0), "Save")
}

fn glyph() -> GlyphQuad {
    GlyphQuad {
        rect: Rect::new(80.0, 16.0, 8.0, 12.0),
        uv: [0.0, 0.0, 1.0, 1.0],
        layer: 0,
        color: false,
        msdf: false,
        phase: 0,
    }
}

fn sub_element(primitive: &GpuPrimitiveInstance) -> u8 {
    PrimFlags((primitive.prim_type_and_flags >> 16) as u16).sub_element()
}

fn background_fill(output: &unbound_widgets::WidgetOutput) -> u16 {
    output
        .primitives
        .iter()
        .find(|primitive| {
            primitive.prim_type() == PrimType::RoundedRect
                && sub_element(primitive) == SubElement::Background as u8
        })
        .map(|primitive| primitive.fill_token_or_uv as u16)
        .expect("a button always paints a background")
}

#[test]
fn sizes_map_to_the_standard_heights() {
    assert_eq!(ButtonSize::default(), ButtonSize::Md);
    assert_eq!(ButtonSize::Sm.height(), 28.0);
    assert_eq!(ButtonSize::Md.height(), 32.0);
    assert_eq!(ButtonSize::Lg.height(), 44.0);
    assert_eq!(desc().size, ButtonSize::Md);
    assert_eq!(desc().with_size(ButtonSize::Lg).size, ButtonSize::Lg);
}

#[test]
fn a_loading_button_refuses_clicks_and_paints_an_indicator() {
    let idle = emit(&desc());
    let loading = emit(&desc().with_loading(true));

    assert_eq!(loading.primitives.len(), idle.primitives.len() + 2);
    assert_eq!(loading.payloads.len(), idle.payloads.len() + 2);
    assert!(loading.hit.is_none(), "loading must not accept clicks");
    assert!(!loading.focusable);
    assert!(loading.a11y.as_ref().expect("still reachable").disabled);

    let arcs: Vec<_> = loading
        .primitives
        .iter()
        .filter(|primitive| {
            primitive.prim_type() == PrimType::Arc
                && sub_element(primitive) == SubElement::Content as u8
        })
        .collect();
    assert_eq!(
        arcs.len(),
        2,
        "the loading indicator must emit track + active analytic arcs"
    );

    assert_eq!(desc().loading_rect().width(), BUTTON_LOADING_SIZE);
    let expected_center = desc().loading_rect().center();
    for arc in arcs {
        let cx = arc.local_pos[0] + arc.size[0] * 0.5;
        let cy = arc.local_pos[1] + arc.size[1] * 0.5;
        assert!((cx - expected_center.x).abs() < 1e-3);
        assert!((cy - expected_center.y).abs() < 1e-3);
    }
}

#[test]
fn a_keyboard_press_paints_the_pressed_surface() {
    let tokens = ButtonVariant::Primary.tokens();
    let focused = ControlState {
        focused: true,
        ..ControlState::default()
    };

    let pressed = keyboard_activation(focused, true);
    assert_eq!(pressed.phase, PointerPhase::Pressed);

    let mut glyphs = Vec::new();
    let output = button::emit_button(1, &desc(), pressed, &mut glyphs);
    assert_eq!(background_fill(&output), tokens.fill_pressed.raw());
    assert_ne!(
        background_fill(&output),
        background_fill(&emit(&desc())),
        "a key press must not look idle"
    );

    // 未聚焦时的按键不会触发激活。
    let unfocused = ControlState::default();
    assert_eq!(
        keyboard_activation(unfocused, true).phase,
        PointerPhase::Idle
    );
    // 释放按键后回退到路由器阶段。
    let hovered = ControlState {
        phase: PointerPhase::Hovered,
        focused: true,
        ..ControlState::default()
    };
    assert_eq!(
        keyboard_activation(hovered, false).phase,
        PointerPhase::Hovered
    );
}

#[test]
fn an_icon_paints_its_atlas_layer() {
    let icon = WidgetIcon::external_texture(7);
    let mut output = emit(&desc().with_widget_icon(icon));
    let mut atlas = IconAtlas::new();
    let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);
    icon_ctx.resolve_widget_output(
        &mut output,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
    );

    let image = output
        .primitives
        .iter()
        .find(|primitive| primitive.prim_type() == PrimType::Image)
        .expect("an icon is a textured primitive");
    assert_eq!(image.border_token_or_tex, 7);
    assert!(
        !output.payloads.is_empty(),
        "the image needs its UV payload"
    );
}

#[test]
fn a_trailing_icon_sits_after_the_label() {
    let icon = WidgetIcon::external_texture(3);
    let mut leading = emit_with_glyph(&desc().with_widget_icon(icon.clone()));
    let mut trailing = emit_with_glyph(&desc().with_widget_icon(icon).with_icon_trailing(true));
    let mut atlas = IconAtlas::new();
    let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);
    icon_ctx.resolve_widget_output(
        &mut leading,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
    );
    icon_ctx.resolve_widget_output(
        &mut trailing,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
    );

    let leading_image = image_x(&leading);
    let trailing_image = image_x(&trailing);
    let leading_text = glyph_x(&leading);
    let trailing_text = glyph_x(&trailing);

    assert!(leading_image < leading_text);
    assert!(trailing_image > trailing_text);
}

fn emit(desc: &ButtonDesc) -> unbound_widgets::WidgetOutput {
    let mut glyphs = Vec::new();
    button::emit_button(1, desc, ControlState::default(), &mut glyphs)
}

fn emit_with_glyph(desc: &ButtonDesc) -> unbound_widgets::WidgetOutput {
    let mut glyphs = vec![glyph()];
    button::emit_button(1, desc, ControlState::default(), &mut glyphs)
}

fn image_x(output: &unbound_widgets::WidgetOutput) -> f32 {
    output
        .primitives
        .iter()
        .find(|primitive| primitive.prim_type() == PrimType::Image)
        .expect("icon")
        .local_pos[0]
}

fn glyph_x(output: &unbound_widgets::WidgetOutput) -> f32 {
    output
        .primitives
        .iter()
        .find(|primitive| {
            matches!(
                primitive.prim_type(),
                PrimType::Glyph | PrimType::GlyphColor
            )
        })
        .expect("label")
        .local_pos[0]
}
