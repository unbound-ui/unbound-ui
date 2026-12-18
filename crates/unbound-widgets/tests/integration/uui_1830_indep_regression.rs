//! Spec #1830（#1832 + #1834）独立回归测试：
//! 1. `CornerPreset::Sharp` 与 `CornerRadiusScale::None` 下真实 `SettingsExpander` 嵌套 +
//!    滚动平移 + Overlay 偏移绝不产生未平移有限裁剪框导致内容裁空；
//! 2. 非零圆角（`8px`）在滚动平移与 Overlay 偏移下仍保持有限圆角裁剪并精确同步平移；
//! 3. `SettingsCard` / `SettingsExpander` 浅色悬停/按下/禁用/不可点击状态矩阵验证消费
//!    `CARD_BG_HOVER` / `CARD_BG_PRESSED` 且绝不回退纯黑 `Token::HOVER`；
//! 4. `Select` / `ComboBox` 鼠标展开、键盘焦点、禁用状态边框与底边辅助描边完整矩阵。

use unbound_gpu::data::{CLIP_NONE, GpuClipNode, GpuPrimitiveInstance, GpuTransform};
use unbound_math::{Rect, f16};
use unbound_text::{GlyphCache, TextEngine};
use unbound_theme::{
    CornerContext, CornerPreset, CornerRadiusScale, CornerSettings, SurfaceStyle, ThemeKind, Token,
};
use unbound_widgets::button::{ButtonDesc, ButtonVariant, emit_button};
use unbound_widgets::collapsible::{CollapsibleDesc, emit_collapsible};
use unbound_widgets::combobox::{ComboItem, ComboboxDesc, ComboboxState, emit_combobox_trigger};
use unbound_widgets::select::{SelectDesc, SelectState, emit_select};
use unbound_widgets::settings_card::{SettingsCardDesc, emit_settings_card};
use unbound_widgets::settings_expander::{
    SettingsExpanderDesc, SettingsExpanderItem, shape_and_emit_settings_expander,
};
use unbound_widgets::surface_chrome::SurfaceChrome;
use unbound_widgets::{
    ClipKind, ControlState, OverlaySurface, PointerPhase, SceneCollector, SurfaceContext, TextCtx,
    WidgetOutput,
};

const NOOP_ROUNDED_CLIP: [f32; 4] = [0.0, 0.0, 1.0e9, 1.0e9];

fn rounded_clip(rect: Rect, radius: f32) -> GpuClipNode {
    let mut node = GpuClipNode::from_aabb(rect.to_min_max_array());
    node.rounded_clip_0 = rect.to_center_half();
    node.radii_0 = f16::pack_radii([radius; 4]);
    node
}

fn with_text_ctx<R>(f: impl FnOnce(&mut TextCtx<'_>) -> R) -> R {
    let mut engine = TextEngine::new();
    let mut cache = GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut engine,
        cache: &mut cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: true,
    };
    f(&mut text_ctx)
}

fn is_finite_rounded_clip(rect: [f32; 4]) -> bool {
    rect[2] < 1.0e8 && rect[3] < 1.0e8
}

#[test]
fn sharp_and_none_corner_modes_nested_settings_expander_scroll_and_overlay_never_clip_empty() {
    let zero_modes = [
        CornerContext::new(CornerSettings {
            preset: CornerPreset::Sharp,
            radius_scale: CornerRadiusScale::Standard,
            ..CornerSettings::default()
        }),
        CornerContext::new(CornerSettings {
            radius_scale: CornerRadiusScale::None,
            ..CornerSettings::default()
        }),
    ];

    for corner in zero_modes {
        let mut collector = SceneCollector::new(1);
        collector.set_corner_context(corner);

        // 视口 y = 80..680，模拟向下滚动 260px。
        let viewport = Rect::new(0.0, 80.0, 800.0, 600.0);
        collector.push_scroll_clip(
            GpuClipNode::from_aabb(viewport.to_min_max_array()),
            viewport,
        );
        let mut scroll_tf = GpuTransform::IDENTITY;
        scroll_tf.translation = [0.0, -260.0];
        collector.push_transform(scroll_tf);

        // 3 层嵌套布局裁剪（外层卡片容器 -> 展开体容器 -> 内部子卡片容器），模拟多层 SettingsExpander。
        let outer_rect = Rect::new(24.0, 360.0, 620.0, 300.0);
        let mid_rect = Rect::new(32.0, 420.0, 604.0, 232.0);
        let inner_rect = Rect::new(40.0, 432.0, 588.0, 200.0);
        let outer_clip_idx = collector.push_clip_with_kind(
            rounded_clip(outer_rect, 8.0),
            outer_rect,
            ClipKind::Layout,
        );
        let mid_clip_idx =
            collector.push_clip_with_kind(rounded_clip(mid_rect, 6.0), mid_rect, ClipKind::Layout);
        let inner_clip_idx = collector.push_clip_with_kind(
            rounded_clip(inner_rect, 4.0),
            inner_rect,
            ClipKind::Layout,
        );

        for idx in [outer_clip_idx, mid_clip_idx, inner_clip_idx] {
            let clip = collector.clips[idx as usize];
            assert_eq!(clip.radii_0, [0; 4]);
            assert_eq!(clip.radii_1, [0; 4]);
            assert_eq!(clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
            assert_eq!(clip.rounded_clip_1, NOOP_ROUNDED_CLIP);
        }

        // 在最内层压入真实展开的 SettingsExpander，验证其全部裁剪节点均归零为哨兵且 AABB 正确平移。
        let mut exp_desc = SettingsExpanderDesc::new(inner_rect, "Nested Expander");
        exp_desc.expanded = true;
        exp_desc.items = vec![
            SettingsExpanderItem::new("Option Alpha"),
            SettingsExpanderItem::new("Option Beta"),
        ];
        let exp_out = with_text_ctx(|text_ctx| {
            shape_and_emit_settings_expander(701, &exp_desc, ControlState::default(), text_ctx)
        });
        collector.push(701, exp_out);

        let span = collector.span(701).expect("expander primitives");
        assert!(!span.is_empty());
        for prim in span {
            if prim.clip_idx != CLIP_NONE {
                let clip = collector.clips[prim.clip_idx as usize];
                assert!(
                    !is_finite_rounded_clip(clip.rounded_clip_0)
                        && !is_finite_rounded_clip(clip.rounded_clip_1),
                    "zero-radius mode must never leave finite rounded_clip slot: {clip:?}"
                );
                // 滚动后的内部图元垂直中心必须落在平移后的 AABB 内。
                let center_y = prim.local_pos[1] + prim.size[1] * 0.5 + scroll_tf.translation[1];
                assert!(
                    center_y >= clip.aabb_clip[1] - 1.0 && center_y <= clip.aabb_clip[3] + 1.0,
                    "scrolled expander primitive must stay visible inside translated aabb_clip: y={center_y}, aabb={:?}",
                    clip.aabb_clip
                );
            }
        }

        // 附加位于滚动区内的 OverlaySurface，验证 delta 平移下同样不残留未平移有限圆角矩形。
        let overlay_rect = Rect::new(48.0, 500.0, 260.0, 120.0);
        let mut overlay = OverlaySurface::popover(702, overlay_rect);
        overlay.clips.push(rounded_clip(overlay_rect, 8.0));
        overlay.primitives.push(GpuPrimitiveInstance {
            clip_idx: 0,
            local_pos: [56.0, 512.0],
            size: [180.0, 24.0],
            ..Default::default()
        });
        let clips_before = collector.clips.len();
        let mut overlay_host = WidgetOutput::default();
        overlay_host.overlays.push(overlay);
        collector.push(703, overlay_host);
        let overlay_clip = collector.clips[clips_before];
        assert_eq!(overlay_clip.aabb_clip, [48.0, 240.0, 308.0, 360.0]);
        assert_eq!(overlay_clip.rounded_clip_0, NOOP_ROUNDED_CLIP);
        assert_eq!(overlay_clip.rounded_clip_1, NOOP_ROUNDED_CLIP);

        collector.pop_clip();
        collector.pop_clip();
        collector.pop_clip();
        collector.pop_transform();
        collector.pop_clip();
    }
}

#[test]
fn nonzero_rounded_corner_8px_preserves_finite_rounded_clip_and_translates_under_scroll_and_overlay()
 {
    let mut collector = SceneCollector::new(1);
    collector.set_corner_context(CornerContext::new(CornerSettings {
        preset: CornerPreset::CssRound,
        radius_scale: CornerRadiusScale::Standard,
        ..CornerSettings::default()
    }));

    let viewport = Rect::new(0.0, 80.0, 800.0, 600.0);
    collector.push_scroll_clip(
        GpuClipNode::from_aabb(viewport.to_min_max_array()),
        viewport,
    );
    let mut scroll_tf = GpuTransform::IDENTITY;
    scroll_tf.translation = [0.0, -180.0];
    collector.push_transform(scroll_tf);

    // 1. 两层 8px 非零圆角裁剪在滚动下必须同时保留非零半径、有限圆角矩形并正确施加 -180px 平移。
    let outer_rect = Rect::new(20.0, 300.0, 500.0, 220.0);
    let inner_rect = Rect::new(36.0, 340.0, 468.0, 160.0);
    let outer_idx =
        collector.push_clip_with_kind(rounded_clip(outer_rect, 8.0), outer_rect, ClipKind::Layout);
    let inner_idx =
        collector.push_clip_with_kind(rounded_clip(inner_rect, 8.0), inner_rect, ClipKind::Layout);

    let outer_clip = collector.clips[outer_idx as usize];
    assert_eq!(outer_clip.aabb_clip, [20.0, 120.0, 520.0, 340.0]);
    assert_eq!(outer_clip.radii_0, f16::pack_radii([8.0; 4]));
    assert_eq!(
        outer_clip.rounded_clip_0,
        Rect::new(20.0, 120.0, 500.0, 220.0).to_center_half()
    );

    let inner_clip = collector.clips[inner_idx as usize];
    assert_eq!(inner_clip.aabb_clip, [36.0, 160.0, 504.0, 320.0]);
    assert_eq!(inner_clip.radii_0, f16::pack_radii([8.0; 4]));
    assert_eq!(inner_clip.radii_1, f16::pack_radii([8.0; 4]));
    let expected_outer = Rect::new(20.0, 120.0, 500.0, 220.0).to_center_half();
    let expected_inner = Rect::new(36.0, 160.0, 468.0, 160.0).to_center_half();
    assert!(
        (inner_clip.rounded_clip_0 == expected_outer
            && inner_clip.rounded_clip_1 == expected_inner)
            || (inner_clip.rounded_clip_0 == expected_inner
                && inner_clip.rounded_clip_1 == expected_outer),
        "nested 8px rounded clips must both be translated by -180px: slot0={:?}, slot1={:?}",
        inner_clip.rounded_clip_0,
        inner_clip.rounded_clip_1
    );

    // 2. 非零 8px 圆角 Overlay 在滚动平移下同样保持有限圆角槽位并施加精确 delta 平移。
    let overlay_rect = Rect::new(60.0, 360.0, 240.0, 100.0);
    let mut overlay = OverlaySurface::popover(801, overlay_rect);
    overlay.clips.push(rounded_clip(overlay_rect, 8.0));
    overlay.primitives.push(GpuPrimitiveInstance {
        clip_idx: 0,
        ..Default::default()
    });
    let clips_before = collector.clips.len();
    let mut out = WidgetOutput::default();
    out.overlays.push(overlay);
    collector.push(802, out);

    let resolved_overlay = collector.clips[clips_before];
    assert_eq!(resolved_overlay.aabb_clip, [60.0, 180.0, 300.0, 280.0]);
    assert_eq!(resolved_overlay.radii_0, f16::pack_radii([8.0; 4]));
    assert_eq!(
        resolved_overlay.rounded_clip_0,
        Rect::new(60.0, 180.0, 240.0, 100.0).to_center_half()
    );

    collector.pop_clip();
    collector.pop_clip();
    collector.pop_transform();
    collector.pop_clip();
}

#[test]
fn settings_card_and_expander_light_hover_pressed_and_disabled_contracts() {
    let rect = Rect::new(0.0, 0.0, 480.0, 68.0);

    // 1. 可点击 SettingsCard：Hovered -> CARD_BG_HOVER，Pressed -> CARD_BG_PRESSED。
    let mut clickable = SettingsCardDesc::new(rect, "Clickable Card");
    clickable.is_click_enabled = true;
    let hover_out = emit_settings_card(
        1,
        &clickable,
        ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        },
        &[],
        &[],
        &[],
    );
    let press_out = emit_settings_card(
        1,
        &clickable,
        ControlState {
            phase: PointerPhase::Pressed,
            ..ControlState::default()
        },
        &[],
        &[],
        &[],
    );
    assert_eq!(
        hover_out.surfaces[0]
            .resolve(SurfaceContext::default().with_supports_backdrop(true))
            .primitives[0]
            .fill_token_or_uv,
        u32::from(Token::CARD_BG_HOVER.raw())
    );
    assert_eq!(
        press_out.surfaces[0]
            .resolve(SurfaceContext::default().with_supports_backdrop(true))
            .primitives[0]
            .fill_token_or_uv,
        u32::from(Token::CARD_BG_PRESSED.raw())
    );

    // 2. 不可点击 SettingsCard 与禁用 SettingsCard 悬停/按下必须维持 CARD_BG。
    let non_clickable = SettingsCardDesc::new(rect, "Static Card");
    let static_hover = emit_settings_card(
        2,
        &non_clickable,
        ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        },
        &[],
        &[],
        &[],
    );
    assert_eq!(
        static_hover.surfaces[0]
            .resolve(SurfaceContext::default().with_supports_backdrop(true))
            .primitives[0]
            .fill_token_or_uv,
        u32::from(Token::CARD_BG.raw())
    );
    let disabled_hover = emit_settings_card(
        3,
        &clickable,
        ControlState {
            disabled: true,
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        },
        &[],
        &[],
        &[],
    );
    assert_eq!(
        disabled_hover.surfaces[0]
            .resolve(SurfaceContext::default().with_supports_backdrop(true))
            .primitives[0]
            .fill_token_or_uv,
        u32::from(Token::CARD_BG.raw())
    );

    // 3. 折叠态 SettingsExpander 悬停/按下消费 CARD_BG_HOVER / CARD_BG_PRESSED，禁用态保持 CARD_BG。
    let collapsed = SettingsExpanderDesc::new(rect, "Collapsed Expander");
    let (exp_hover, exp_press, exp_disabled) = with_text_ctx(|text_ctx| {
        (
            shape_and_emit_settings_expander(
                4,
                &collapsed,
                ControlState {
                    phase: PointerPhase::Hovered,
                    ..ControlState::default()
                },
                text_ctx,
            ),
            shape_and_emit_settings_expander(
                4,
                &collapsed,
                ControlState {
                    phase: PointerPhase::Pressed,
                    ..ControlState::default()
                },
                text_ctx,
            ),
            shape_and_emit_settings_expander(
                4,
                &collapsed,
                ControlState {
                    disabled: true,
                    phase: PointerPhase::Hovered,
                    ..ControlState::default()
                },
                text_ctx,
            ),
        )
    });
    assert_eq!(
        exp_hover.surfaces[0]
            .resolve(SurfaceContext::default().with_supports_backdrop(true))
            .primitives[0]
            .fill_token_or_uv,
        u32::from(Token::CARD_BG_HOVER.raw())
    );
    assert_eq!(
        exp_press.surfaces[0]
            .resolve(SurfaceContext::default().with_supports_backdrop(true))
            .primitives[0]
            .fill_token_or_uv,
        u32::from(Token::CARD_BG_PRESSED.raw())
    );
    assert_eq!(
        exp_disabled.surfaces[0]
            .resolve(SurfaceContext::default().with_supports_backdrop(true))
            .primitives[0]
            .fill_token_or_uv,
        u32::from(Token::CARD_BG.raw())
    );

    // 4. 浅色调色板下 CARD_BG_HOVER 为柔白半透明纱，绝非纯黑 Token::HOVER。
    let light = unbound_theme::win11::light();
    let card_hover = light.color(Token::CARD_BG_HOVER);
    let generic_hover = light.color(Token::HOVER);
    assert!(card_hover.r > 0.85 && card_hover.g > 0.85 && card_hover.b > 0.85);
    assert!(card_hover.a > 0.0 && card_hover.a < 1.0);
    assert!(
        generic_hover.r < 0.1,
        "sanity check: generic Token::HOVER in light mode is dark veil"
    );
}

#[test]
fn select_and_combobox_border_and_accent_stroke_matrix() {
    let rect = Rect::new(0.0, 0.0, 220.0, 32.0);
    let select_desc = SelectDesc::new(rect, vec!["Light".into(), "Dark".into()]);
    let mut select_open = SelectState::new();
    select_open.open();

    // Select: 鼠标展开（focused=true, focus_visible=false, open=true）保留 CONTROL_STROKE + 底边 CONTROL_STROKE_SECONDARY。
    let s_mouse_open = emit_select(
        10,
        &select_desc,
        &select_open,
        ControlState {
            focused: true,
            focus_visible: false,
            ..ControlState::default()
        },
    );
    assert_eq!(
        s_mouse_open.primitives[0].border_token_or_tex,
        u32::from(Token::CONTROL_STROKE.raw())
    );
    assert_eq!(
        s_mouse_open.primitives.last().unwrap().fill_token_or_uv,
        u32::from(Token::CONTROL_STROKE_SECONDARY.raw())
    );
    assert!(s_mouse_open.focus_visual.is_none());

    // Select: 键盘焦点展开（focus_visible=true, open=true）切 OUTLINE_STRONG 且隐藏底边次描边。
    let s_kb_open = emit_select(
        10,
        &select_desc,
        &select_open,
        ControlState {
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        },
    );
    assert_eq!(
        s_kb_open.primitives[0].border_token_or_tex,
        u32::from(Token::OUTLINE_STRONG.raw())
    );
    assert_eq!(
        s_kb_open.primitives.last().unwrap().fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );
    assert!(s_kb_open.focus_visual.is_some());

    // Select: 禁用态优先级高于 focus_visible。
    let s_disabled = emit_select(
        10,
        &select_desc,
        &select_open,
        ControlState {
            disabled: true,
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        },
    );
    assert_eq!(
        s_disabled.primitives[0].border_token_or_tex,
        u32::from(Token::CONTROL_DISABLED_BORDER.raw())
    );
    assert_eq!(
        s_disabled.primitives.last().unwrap().fill_token_or_uv,
        u32::from(Token::NONE.raw())
    );

    // ComboBox: 同样验证鼠标展开、键盘展开与禁用优先级。
    let combo_desc = ComboboxDesc::new(
        rect,
        vec![ComboItem::new("a", "Alpha"), ComboItem::new("b", "Beta")],
    );
    let mut combo_open = ComboboxState::new(&combo_desc);
    combo_open.open(&combo_desc);

    let c_mouse_open = emit_combobox_trigger(
        20,
        &combo_desc,
        &combo_open,
        ControlState {
            focused: true,
            focus_visible: false,
            ..ControlState::default()
        },
        &mut [],
    );
    assert_eq!(
        c_mouse_open.primitives[1].border_token_or_tex,
        u32::from(Token::CONTROL_STROKE.raw())
    );
    assert!(c_mouse_open.focus_visual.is_none());

    let c_kb_open = emit_combobox_trigger(
        20,
        &combo_desc,
        &combo_open,
        ControlState {
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        },
        &mut [],
    );
    assert_eq!(
        c_kb_open.primitives[1].border_token_or_tex,
        u32::from(Token::OUTLINE_STRONG.raw())
    );
    let combo_closed = ComboboxState::new(&combo_desc);
    let c_kb_closed = emit_combobox_trigger(
        20,
        &combo_desc,
        &combo_closed,
        ControlState {
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        },
        &mut [],
    );
    assert_eq!(
        c_kb_closed.primitives[1].border_token_or_tex,
        u32::from(Token::OUTLINE_STRONG.raw())
    );
    assert!(c_kb_closed.focus_visual.is_some());

    let c_disabled = emit_combobox_trigger(
        20,
        &combo_desc,
        &combo_open,
        ControlState {
            disabled: true,
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        },
        &mut [],
    );
    assert_eq!(
        c_disabled.primitives[1].border_token_or_tex,
        u32::from(Token::CONTROL_DISABLED_BORDER.raw())
    );
}

#[test]
fn collapsible_zero_double_card_bg_tokens_and_24_state_stable_shape() {
    let rect = Rect::new(0.0, 0.0, 360.0, 140.0);
    for expanded in [false, true] {
        let desc = CollapsibleDesc::new(rect, "Advanced Options", expanded);
        let idle = emit_collapsible(101, &desc, ControlState::default(), &[]);
        let hovered = emit_collapsible(
            101,
            &desc,
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
        );
        let pressed = emit_collapsible(
            101,
            &desc,
            ControlState {
                phase: PointerPhase::Pressed,
                ..ControlState::default()
            },
            &[],
        );
        let disabled_hover = emit_collapsible(
            101,
            &desc,
            ControlState {
                disabled: true,
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &[],
        );

        // 1. 单表面所有权（ADR-0132）：外框无填充，杜绝与 Header/Body 的双层 CARD_BG 叠绘。
        assert_eq!(
            idle.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(
            hovered.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
        assert_eq!(
            pressed.primitives[0].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );

        // 2. 外框边框：Idle 使用 CARD_BORDER，Hovered/Pressed 使用 CARD_BORDER_HOVER（非 FOCUS_RING）。
        assert_eq!(
            idle.primitives[0].border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
        assert_eq!(
            hovered.primitives[0].border_token_or_tex,
            u32::from(Token::CARD_BORDER_HOVER.raw())
        );
        assert_eq!(
            pressed.primitives[0].border_token_or_tex,
            u32::from(Token::CARD_BORDER_HOVER.raw())
        );

        // 3. Header 消费 CARD_BG / CARD_BG_HOVER / CARD_BG_PRESSED，Body 消费 EXPANDER_CONTENT_BG。
        assert_eq!(
            idle.primitives[1].fill_token_or_uv,
            u32::from(Token::CARD_BG.raw())
        );
        assert_eq!(
            hovered.primitives[1].fill_token_or_uv,
            u32::from(Token::CARD_BG_HOVER.raw())
        );
        assert_eq!(
            pressed.primitives[1].fill_token_or_uv,
            u32::from(Token::CARD_BG_PRESSED.raw())
        );
        assert_eq!(
            disabled_hover.primitives[1].fill_token_or_uv,
            u32::from(Token::CARD_BG.raw())
        );
        assert_eq!(
            idle.primitives[4].fill_token_or_uv,
            u32::from(Token::EXPANDER_CONTENT_BG.raw())
        );

        // 4. 24 态 stable_shape 图元数恒定。
        let expected_len = idle.primitives.len();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let st = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let out = emit_collapsible(101, &desc, st, &[]);
                        assert_eq!(
                            out.primitives.len(),
                            expected_len,
                            "collapsible primitive count must stay constant across 24 states (expanded={expanded})"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn surface_chrome_card_zero_attenuation_and_control_pressed_button_slots() {
    let rect = Rect::new(0.0, 0.0, 220.0, 32.0);

    // 1. SurfaceChrome::card 在 Acrylic / Translucent 双主题下均保持 opacity == 1.0。
    for theme in [ThemeKind::Light, ThemeKind::Dark] {
        for style in [SurfaceStyle::Acrylic, SurfaceStyle::Translucent] {
            let resolved = SurfaceChrome::card(rect, 50).resolve(SurfaceContext {
                theme,
                style,
                system_transparency_enabled: true,
                ..SurfaceContext::default()
            });
            assert_eq!(resolved.primitives[0].opacity(), 1.0);
        }
    }

    // 2. Button(Secondary) 按压态消费半透明 CONTROL_PRESSED（非不透明 SURFACE_SUNKEN）。
    let mut secondary = ButtonDesc::new(rect, "Apply");
    secondary.variant = ButtonVariant::Secondary;
    let sec_pressed = emit_button(
        201,
        &secondary,
        ControlState {
            phase: PointerPhase::Pressed,
            ..ControlState::default()
        },
        &mut [],
    );
    assert_eq!(
        sec_pressed.primitives[0].fill_token_or_uv,
        u32::from(Token::CONTROL_PRESSED.raw())
    );

    // 3. Button(Subtle) 悬停/按压态消费经校准的 HOVER / PRESSED（非亮白 CONTROL_HOVER）。
    let mut subtle = ButtonDesc::new(rect, "Cancel");
    subtle.variant = ButtonVariant::Subtle;
    let sub_hover = emit_button(
        202,
        &subtle,
        ControlState {
            phase: PointerPhase::Hovered,
            ..ControlState::default()
        },
        &mut [],
    );
    let sub_pressed = emit_button(
        202,
        &subtle,
        ControlState {
            phase: PointerPhase::Pressed,
            ..ControlState::default()
        },
        &mut [],
    );
    assert_eq!(
        sub_hover.primitives[0].fill_token_or_uv,
        u32::from(Token::HOVER.raw())
    );
    assert_eq!(
        sub_pressed.primitives[0].fill_token_or_uv,
        u32::from(Token::PRESSED.raw())
    );

    // 4. Select 与 ComboBox 按压态统一消费 CONTROL_PRESSED。
    let select_desc = SelectDesc::new(rect, vec!["Light".into(), "Dark".into()]);
    let select_closed = SelectState::new();
    let s_pressed = emit_select(
        203,
        &select_desc,
        &select_closed,
        ControlState {
            phase: PointerPhase::Pressed,
            ..ControlState::default()
        },
    );
    assert_eq!(
        s_pressed.primitives[0].fill_token_or_uv,
        u32::from(Token::CONTROL_PRESSED.raw())
    );

    let combo_desc = ComboboxDesc::new(rect, vec![ComboItem::new("a", "Alpha")]);
    let combo_closed = ComboboxState::new(&combo_desc);
    let c_pressed = emit_combobox_trigger(
        204,
        &combo_desc,
        &combo_closed,
        ControlState {
            phase: PointerPhase::Pressed,
            ..ControlState::default()
        },
        &mut [],
    );
    assert_eq!(
        c_pressed.primitives[0].fill_token_or_uv,
        u32::from(Token::CONTROL_PRESSED.raw())
    );
}
