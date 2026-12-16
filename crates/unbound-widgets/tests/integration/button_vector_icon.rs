//! 按钮统一图标槽（[`FluentIcon`]）单元测试。
//!
//! 验证带有 `FluentIcon::Play` 与 `FluentIcon::MoreHorizontal` 的按钮在
//! 默认、悬停、按下、聚焦与禁用态下延迟图标指令与解析后图元数量保持恒定，
//! 前景色随状态切换，且图标与标签均严格落在按钮矩形内、互不重叠。

use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags, PrimType, SubElement};
use unbound_icons::IconAtlas;
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_widgets::button::{
    BUTTON_CONTENT_GAP, BUTTON_SHELL_ICON_SIZE, ButtonDesc, ButtonVariant, emit_button,
};
use unbound_widgets::{
    ControlState, FluentIcon, IconEmitContext, IconSource, PointerPhase, WidgetOutput,
};

fn sample_rect() -> Rect {
    Rect::new(20.0, 20.0, 160.0, 36.0)
}

fn sample_glyphs() -> Vec<GlyphQuad> {
    vec![
        GlyphQuad {
            rect: Rect::new(0.0, 0.0, 18.0, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        },
        GlyphQuad {
            rect: Rect::new(20.0, 0.0, 22.0, 14.0),
            uv: [0.0, 0.0, 1.0, 1.0],
            layer: 0,
            color: false,
            msdf: false,
            phase: 0,
        },
    ]
}

fn sub_element(primitive: &GpuPrimitiveInstance) -> u8 {
    PrimFlags((primitive.prim_type_and_flags >> 16) as u16).sub_element()
}

fn prim_rect(primitive: &GpuPrimitiveInstance) -> Rect {
    Rect::new(
        primitive.local_pos[0],
        primitive.local_pos[1],
        primitive.size[0],
        primitive.size[1],
    )
}

fn contains_rect(outer: Rect, inner: Rect) -> bool {
    const EPS: f32 = 1e-3;
    inner.origin.x >= outer.origin.x - EPS
        && inner.origin.y >= outer.origin.y - EPS
        && inner.max().x <= outer.max().x + EPS
        && inner.max().y <= outer.max().y + EPS
}

fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.origin.x < b.max().x
        && a.max().x > b.origin.x
        && a.origin.y < b.max().y
        && a.max().y > b.origin.y
}

fn is_glyph(primitive: &GpuPrimitiveInstance) -> bool {
    matches!(
        primitive.prim_type(),
        PrimType::Glyph | PrimType::GlyphColor
    )
}

fn content_glyph_primitives(output: &WidgetOutput) -> Vec<&GpuPrimitiveInstance> {
    output
        .primitives
        .iter()
        .filter(|primitive| {
            sub_element(primitive) == SubElement::Content as u8 && is_glyph(primitive)
        })
        .collect()
}

fn all_24_states() -> Vec<ControlState> {
    let mut out = Vec::with_capacity(24);
    for phase in [
        PointerPhase::Idle,
        PointerPhase::Hovered,
        PointerPhase::Pressed,
    ] {
        for focused in [false, true] {
            for disabled in [false, true] {
                for selected in [false, true] {
                    out.push(ControlState {
                        phase,
                        focused,
                        focus_visible: focused,
                        disabled,
                        selected,
                    });
                }
            }
        }
    }
    out
}

fn assert_constant_count_and_non_overlapping(desc: &ButtonDesc, expected_icon: FluentIcon) {
    let tokens = desc.tokens();
    let mut expected_count: Option<usize> = None;
    let mut atlas = IconAtlas::new();
    atlas.begin_frame(1);
    let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);

    for state in all_24_states() {
        let mut glyphs = sample_glyphs();
        let mut output = emit_button(1, desc, state, &mut glyphs);

        assert_eq!(
            output.icons.len(),
            1,
            "button with FluentIcon must emit exactly 1 deferred icon command"
        );
        assert_eq!(output.icons[0].source, IconSource::fluent(expected_icon));
        assert_eq!(output.icons[0].options.disabled, state.disabled);

        let expected_cmd_token = if state.disabled {
            tokens.label_disabled
        } else {
            tokens.label
        };
        assert_eq!(
            output.icons[0].options.color, expected_cmd_token,
            "deferred icon command must use the button's state foreground token"
        );

        let label_glyph_count = content_glyph_primitives(&output).len();
        assert_eq!(
            label_glyph_count, 2,
            "all label glyphs must be emitted in Content layer"
        );
        let prim_count_before_resolve = output.primitives.len();

        icon_ctx.resolve_widget_output(
            &mut output,
            &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
        );
        assert!(output.icons.is_empty());

        match expected_count {
            None => expected_count = Some(output.primitives.len()),
            Some(expected) => assert_eq!(
                output.primitives.len(),
                expected,
                "button primitive count must stay constant across all 24 states (state={state:?})"
            ),
        }

        let resolved_icons = &output.primitives[prim_count_before_resolve..];
        assert_eq!(
            resolved_icons.len(),
            1,
            "FluentIcon must resolve to 1 physical-pixel Glyph primitive"
        );
        let icon_prim = &resolved_icons[0];
        assert_eq!(icon_prim.prim_type(), PrimType::Glyph);
        let icon_r = prim_rect(icon_prim);
        assert!(
            contains_rect(desc.rect, icon_r),
            "icon primitive {icon_r:?} must fall inside button rect {:?}",
            desc.rect
        );
        // 单色图标在禁用态下经 `IconRenderOptions::effective_color()` 统一衰减为 `Token::TEXT_DISABLED`。
        let expected_resolved_token = if state.disabled {
            Token::TEXT_DISABLED
        } else {
            tokens.label
        };
        assert_eq!(
            icon_prim.fill_token_or_uv as u16,
            expected_resolved_token.raw(),
            "resolved icon primitive must use effective foreground token (state={state:?})"
        );

        for glyph_prim in &output.primitives[..prim_count_before_resolve] {
            if sub_element(glyph_prim) != SubElement::Content as u8 || !is_glyph(glyph_prim) {
                continue;
            }
            let glyph_r = prim_rect(glyph_prim);
            assert!(
                contains_rect(desc.rect, glyph_r),
                "glyph primitive {glyph_r:?} must fall inside button rect {:?}",
                desc.rect
            );
            assert!(
                !rects_overlap(icon_r, glyph_r),
                "icon primitive {icon_r:?} must not overlap glyph primitive {glyph_r:?}"
            );
        }
    }
}

#[test]
fn play_shell_icon_has_constant_primitives_and_clean_layout() {
    let desc = ButtonDesc::new(sample_rect(), "Run")
        .with_variant(ButtonVariant::Primary)
        .with_shell_icon(FluentIcon::Play);

    assert_constant_count_and_non_overlapping(&desc, FluentIcon::Play);

    let mut glyphs = sample_glyphs();
    let output = emit_button(1, &desc, ControlState::default(), &mut glyphs);
    let icon_max_x = output.icons[0].rect.max().x;
    let glyph_min_x = content_glyph_primitives(&output)
        .into_iter()
        .map(|p| prim_rect(p).origin.x)
        .fold(f32::INFINITY, f32::min);

    assert!(
        icon_max_x < glyph_min_x,
        "leading Play icon (max_x={icon_max_x}) must sit to the left of label (min_x={glyph_min_x})"
    );
}

#[test]
fn more_horizontal_shell_icon_has_constant_primitives_and_supports_trailing() {
    let leading = ButtonDesc::new(sample_rect(), "More")
        .with_variant(ButtonVariant::Secondary)
        .with_shell_icon(FluentIcon::MoreHorizontal);
    assert_constant_count_and_non_overlapping(&leading, FluentIcon::MoreHorizontal);

    let trailing = leading.clone().with_shell_icon_trailing(true);
    assert_constant_count_and_non_overlapping(&trailing, FluentIcon::MoreHorizontal);

    let mut glyphs = sample_glyphs();
    let output = emit_button(2, &trailing, ControlState::default(), &mut glyphs);
    assert_eq!(output.icons.len(), 1);
    assert_eq!(
        output.icons[0].source,
        IconSource::fluent(FluentIcon::MoreHorizontal)
    );

    let icon_min_x = output.icons[0].rect.origin.x;
    let glyph_max_x = content_glyph_primitives(&output)
        .into_iter()
        .map(|p| prim_rect(p).max().x)
        .fold(f32::NEG_INFINITY, f32::max);

    assert!(
        icon_min_x > glyph_max_x,
        "trailing MoreHorizontal icon (min_x={icon_min_x}) must sit to the right of label (max_x={glyph_max_x})"
    );
}

#[test]
fn icon_only_shell_icon_button_centers_within_rect() {
    let rect = Rect::new(10.0, 10.0, 32.0, 32.0);
    let desc = ButtonDesc::new(rect, "")
        .with_variant(ButtonVariant::Subtle)
        .with_shell_icon(FluentIcon::MoreHorizontal);

    let mut glyphs = Vec::new();
    let mut output = emit_button(3, &desc, ControlState::default(), &mut glyphs);
    assert_eq!(output.icons.len(), 1);
    let cmd_rect = output.icons[0].rect;
    assert!(contains_rect(rect, cmd_rect));
    assert!(
        (cmd_rect.center().x - rect.center().x).abs() < 0.01,
        "icon-only button should center icon horizontally (got {}, expected {})",
        cmd_rect.center().x,
        rect.center().x
    );

    let mut atlas = IconAtlas::new();
    let mut icon_ctx = IconEmitContext::new(&mut atlas, 1.0);
    let prim_before = output.primitives.len();
    icon_ctx.resolve_widget_output(
        &mut output,
        &mut vec![unbound_gpu::data::GpuTransform::IDENTITY],
    );
    let icon_prim = &output.primitives[prim_before];
    let icon_r = prim_rect(icon_prim);
    assert!(contains_rect(rect, icon_r));
    assert!(
        (icon_r.center().x - rect.center().x).abs() < 0.51,
        "resolved physical-pixel icon should stay centered (got {}, expected {})",
        icon_r.center().x,
        rect.center().x
    );
    const { assert!(BUTTON_SHELL_ICON_SIZE > 0.0 && BUTTON_CONTENT_GAP > 0.0) };
}
