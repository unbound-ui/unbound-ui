//! 无头验收集成测试：覆盖自定义主题三层外观契约、ControlBehavior 交互核、
//! 4 级样式优先级、CustomPaletteSet 暂存与高对比度回退、240ms Oklab 过渡、
//! Token::custom 分区映射、CustomLayoutEmitContext::resolve_token 与 SelectableText 选区令牌收敛。

use std::sync::Arc;

use accesskit::Role;
use unbound_a11y::A11yAction;
use unbound_anim::MotionPolicy;
use unbound_app::theme_driver::{ThemeTransitionDriver, make_theme_snapshot_key};
use unbound_app::{
    AppContext, CustomLayoutEmitContext, CustomPaletteSet, StylePatch, WidgetStyleDefaults,
    WidgetStyleKind,
};
use unbound_math::{Color, Rect, Vec2};
use unbound_theme::{
    AccentBrand, CUSTOM_TOKEN_END, CUSTOM_TOKEN_START, ProductPreset, ThemeKind, ThemeLut,
    ThemeSet, ThemeTransitionConfig, Token,
};
use unbound_widgets::button::{ButtonDesc, ButtonTokens, emit_button_with_defaults};
use unbound_widgets::control_behavior::{
    ActivationKey, ControlBehavior, ControlPointerInput, KeyTransition,
};
use unbound_widgets::selectable_text::SelectableTextDesc;
use unbound_widgets::style_patch::{resolve_four_level_f32, resolve_four_level_token};
use unbound_widgets::{ControlState, FocusVisualMargin, PointerPhase};

fn custom_sync_id(revision: u64, theme: ThemeKind) -> u64 {
    let kind_bits = match theme {
        ThemeKind::Light => 0u64,
        ThemeKind::Dark => 1u64,
        ThemeKind::HighContrast => 2u64,
    };
    (revision << 2) | kind_bits
}

#[test]
fn control_behavior_pointer_keyboard_focus_and_accesskit_contract() {
    let button = ControlBehavior::button();
    let toggle = ControlBehavior::toggle();
    let link = ControlBehavior::link();
    let slider = ControlBehavior::slider();

    // 指针点击：Move(inside) -> Down(inside) -> Up(inside)
    let idle = ControlState::default();
    let hovered = button.step_pointer(idle, ControlPointerInput::Move { inside: true });
    assert_eq!(hovered.state.phase, PointerPhase::Hovered);
    assert!(!hovered.activated);

    let pressed = button.step_pointer(hovered.state, ControlPointerInput::Down { inside: true });
    assert_eq!(pressed.state.phase, PointerPhase::Pressed);
    assert!(!pressed.activated);

    let released = button.step_pointer(pressed.state, ControlPointerInput::Up { inside: true });
    assert_eq!(released.state.phase, PointerPhase::Hovered);
    assert!(released.activated);

    // 禁用拦截：忽略指针与键盘激活并归零 phase
    let disabled_pressed = ControlState {
        disabled: true,
        focused: true,
        phase: PointerPhase::Pressed,
        ..idle
    };
    let blocked_ptr =
        button.step_pointer(disabled_pressed, ControlPointerInput::Up { inside: true });
    assert_eq!(blocked_ptr.state.phase, PointerPhase::Idle);
    assert!(!blocked_ptr.activated);

    let blocked_key = button.step_key(
        disabled_pressed,
        ActivationKey::Enter,
        KeyTransition::Down,
        false,
    );
    assert_eq!(blocked_key.state.phase, PointerPhase::Idle);
    assert!(!blocked_key.activated);

    // Space / Enter 键盘激活归一化
    assert_eq!(ActivationKey::from_key_name("Space"), ActivationKey::Space);
    assert_eq!(ActivationKey::from_key_name(" "), ActivationKey::Space);
    assert_eq!(ActivationKey::from_key_name("Enter"), ActivationKey::Enter);
    assert_eq!(ActivationKey::from_key_name("Tab"), ActivationKey::Other);

    let focused = ControlState {
        focused: true,
        focus_visible: true,
        ..idle
    };
    assert!(
        button
            .step_key(focused, ActivationKey::Enter, KeyTransition::Down, false)
            .activated
    );
    let btn_sp_down = button.step_key(focused, ActivationKey::Space, KeyTransition::Down, false);
    assert_eq!(btn_sp_down.state.phase, PointerPhase::Pressed);
    assert!(
        button
            .step_key(
                btn_sp_down.state,
                ActivationKey::Space,
                KeyTransition::Up,
                false
            )
            .activated
    );
    assert!(
        !toggle
            .step_key(focused, ActivationKey::Enter, KeyTransition::Down, false)
            .activated
    );
    assert!(
        link.step_key(focused, ActivationKey::Enter, KeyTransition::Down, false)
            .activated
    );
    assert!(
        !slider
            .step_key(focused, ActivationKey::Space, KeyTransition::Down, false)
            .activated
    );

    // FocusVisualSpec 外扩档位与可见态门控
    let rect = Rect::new(8.0, 12.0, 120.0, 32.0);
    assert!(button.focus_visual(idle, rect, 4.0).is_none());
    let btn_fv = button.focus_visual(focused, rect, 4.0).unwrap();
    assert_eq!(btn_fv.margin, FocusVisualMargin::Standard);
    assert!(btn_fv.double_layer);
    assert_eq!(
        toggle.focus_visual(focused, rect, 4.0).unwrap().margin,
        FocusVisualMargin::Composite
    );
    assert_eq!(
        slider.focus_visual(focused, rect, 4.0).unwrap().margin,
        FocusVisualMargin::Slider
    );
    assert!(button.focus_visual(disabled_pressed, rect, 4.0).is_none());

    // AccessKit 角色与动作声明
    let enabled_node = button.build_a11y_node("Apply", rect, focused);
    assert_eq!(enabled_node.role, Role::Button);
    assert!(enabled_node.focusable);
    assert!(enabled_node.actions.contains(A11yAction::Click));
    assert!(enabled_node.actions.contains(A11yAction::Focus));

    let disabled_node = button.build_a11y_node("Apply", rect, disabled_pressed);
    assert!(disabled_node.disabled);
    assert!(!disabled_node.focusable);
    assert!(disabled_node.actions.is_empty());
}

#[test]
fn four_level_style_precedence_matches_contract() {
    let local = Token::custom(1);
    let legacy = Token::custom(2);
    let default_slot = Token::custom(3);
    let fluent = Token::PRIMARY;

    assert_eq!(
        resolve_four_level_token(Some(local), Some(legacy), Some(default_slot), fluent),
        local
    );
    assert_eq!(
        resolve_four_level_token(None, Some(legacy), Some(default_slot), fluent),
        legacy
    );
    assert_eq!(
        resolve_four_level_token(None, None, Some(default_slot), fluent),
        default_slot
    );
    assert_eq!(resolve_four_level_token(None, None, None, fluent), fluent);

    assert_eq!(
        resolve_four_level_f32(Some(14.0), Some(10.0), Some(6.0), 4.0),
        14.0
    );
    assert_eq!(
        resolve_four_level_f32(None, Some(10.0), Some(6.0), 4.0),
        10.0
    );
    assert_eq!(resolve_four_level_f32(None, None, Some(6.0), 4.0), 6.0);
    assert_eq!(resolve_four_level_f32(None, None, None, 4.0), 4.0);

    // 端到端按钮发射 4 级优先级校验
    let rect = Rect::new(0.0, 0.0, 120.0, 36.0);
    let base_desc = ButtonDesc::new(rect, "OK");
    let base_tokens = base_desc.tokens();

    let out_fluent =
        emit_button_with_defaults(1, &base_desc, ControlState::default(), &mut [], None);
    assert_eq!(
        out_fluent.primitives[0].fill_token_or_uv,
        base_tokens.fill.raw() as u32
    );

    let defaults = Arc::new(
        WidgetStyleDefaults::new().with_kind(
            WidgetStyleKind::Button,
            StylePatch::new()
                .with_bg(Token::custom(10))
                .with_border(Token::custom(11)),
        ),
    );
    let out_default = emit_button_with_defaults(
        1,
        &base_desc,
        ControlState::default(),
        &mut [],
        Some(defaults.as_ref()),
    );
    assert_eq!(
        out_default.primitives[0].fill_token_or_uv,
        Token::custom(10).raw() as u32
    );
    assert_eq!(
        out_default.primitives[0].border_token_or_tex,
        Token::custom(11).raw() as u32
    );

    let legacy_tokens = ButtonTokens {
        fill: Token::custom(20),
        border: Token::custom(21),
        ..base_tokens
    };
    let out_legacy = emit_button_with_defaults(
        1,
        &ButtonDesc::new(rect, "OK").with_tokens(legacy_tokens),
        ControlState::default(),
        &mut [],
        Some(defaults.as_ref()),
    );
    assert_eq!(
        out_legacy.primitives[0].fill_token_or_uv,
        Token::custom(20).raw() as u32
    );
    assert_eq!(
        out_legacy.primitives[0].border_token_or_tex,
        Token::custom(21).raw() as u32
    );

    let out_local = emit_button_with_defaults(
        1,
        &ButtonDesc::new(rect, "OK")
            .with_tokens(legacy_tokens)
            .with_style_patch(StylePatch::new().with_bg(Token::custom(30))),
        ControlState::default(),
        &mut [],
        Some(defaults.as_ref()),
    );
    assert_eq!(
        out_local.primitives[0].fill_token_or_uv,
        Token::custom(30).raw() as u32
    );
    assert_eq!(
        out_local.primitives[0].border_token_or_tex,
        Token::custom(21).raw() as u32
    );
}

#[test]
fn custom_palette_set_stashes_presets_and_restores_on_clear() {
    let mut ctx = AppContext::new(Vec2::new(800.0, 600.0));
    let initial_preset = ctx.preset;
    let initial_accent = ctx.accent;
    let builtin_hc = ThemeSet::for_product_with_system_accent(
        ctx.preset,
        ctx.accent,
        ctx.resolved_system_accent(),
    )
    .palette(ThemeKind::HighContrast)
    .clone();

    let custom_light = unbound_theme::win11::light()
        .with_color(Token::PRIMARY, Color::from_srgb8(0x11, 0x88, 0x55, 0xFF));
    let custom_dark = unbound_theme::win11::dark()
        .with_color(Token::PRIMARY, Color::from_srgb8(0x44, 0xDD, 0x99, 0xFF));

    ctx.set_custom_palettes(CustomPaletteSet::new(custom_light, custom_dark));
    assert_eq!(ctx.custom_palette_revision(), 1);

    // 激活期间变更预设与强调色必须被暂存
    ctx.set_theme_preset(ProductPreset::Standard, AccentBrand::Emerald);
    ctx.set_accent_brand(AccentBrand::Rose);
    assert_eq!(ctx.preset, initial_preset);
    assert_eq!(ctx.accent, initial_accent);

    // HighContrast 缺省强制回退内置高对比度
    ctx.theme = ThemeKind::HighContrast;
    assert_eq!(ctx.active_palette(), builtin_hc);

    // 清除后恢复暂存的 Standard + Rose，且修订号单调递增
    assert!(ctx.clear_custom_palettes());
    assert_eq!(ctx.custom_palette_revision(), 2);
    assert_eq!(ctx.preset, ProductPreset::Standard);
    assert_eq!(ctx.accent, AccentBrand::Rose);
    assert!(!ctx.clear_custom_palettes());
    assert_eq!(ctx.custom_palette_revision(), 2);
}

#[test]
fn custom_palette_revision_drives_240ms_oklab_transition_and_hc_fallback() {
    let cfg = ThemeTransitionConfig::default();
    let base_set = ThemeSet::default_set();
    let builtin_hc = base_set.palette(ThemeKind::HighContrast).clone();

    let v1 = unbound_theme::win11::dark()
        .with_custom_color(0, Color::from_srgb8(0x11, 0x88, 0xFF, 0xFF));
    let v2 = unbound_theme::win11::dark()
        .with_custom_color(0, Color::from_srgb8(0xFF, 0x44, 0x22, 0xFF));

    let mut driver = ThemeTransitionDriver::new(base_set, ThemeKind::Dark);
    let id_v1 = custom_sync_id(1, ThemeKind::Dark);
    let first = driver.sync_palette_at(id_v1, &v1, cfg, 0.0, MotionPolicy::normal(), false);
    assert!(first.lut_updated);
    assert!(!first.animating);
    assert_eq!(driver.lut(), &ThemeLut::from_palette(&v1));

    // 修订号递增触发 240ms Oklab 过渡
    let id_v2 = custom_sync_id(2, ThemeKind::Dark);
    let start = driver.sync_palette_at(id_v2, &v2, cfg, 1.0, MotionPolicy::normal(), false);
    assert!(start.lut_updated);
    assert!(start.animating);

    let mid = driver.sync_palette_at(id_v2, &v2, cfg, 1.12, MotionPolicy::normal(), false);
    assert!(mid.lut_updated);
    assert!(mid.animating);

    let end = driver.sync_palette_at(id_v2, &v2, cfg, 1.25, MotionPolicy::normal(), false);
    assert!(!end.animating);
    assert_eq!(driver.lut(), &ThemeLut::from_palette(&v2));

    // HighContrast 缺省强制回退内置高对比度调色板
    let pair = CustomPaletteSet::new(unbound_theme::win11::light(), v2);
    assert_eq!(
        pair.resolve_palette(ThemeKind::HighContrast, &builtin_hc),
        &builtin_hc
    );

    // 切回预设路径不被旧 custom_id 屏蔽
    let preset_key = make_theme_snapshot_key(
        ThemeKind::Dark,
        ProductPreset::Win11,
        AccentBrand::Blue,
        None,
    );
    let handoff = driver.sync_preset_at(preset_key, None, cfg, 2.0, 2.0, MotionPolicy::normal());
    assert!(handoff.lut_updated);
}

#[test]
fn custom_token_bounds_and_emit_context_resolve_token() {
    assert_eq!(CUSTOM_TOKEN_START, 256);
    assert_eq!(CUSTOM_TOKEN_END, 511);
    assert_eq!(Token::custom(0).raw(), 256);
    assert_eq!(Token::custom(255).raw(), 511);
    assert!(Token::custom(0).is_custom());
    assert!(Token::custom(255).is_custom());
    assert_eq!(Token::custom(0).custom_offset(), Some(0));
    assert_eq!(Token::custom(255).custom_offset(), Some(255));

    let custom_color = Color::from_srgb8(0x22, 0xCC, 0xAA, 0xFF);
    let palette = unbound_theme::win11::dark().with_custom_color(42, custom_color);
    let emit_ctx = CustomLayoutEmitContext {
        key: 77,
        rect: Rect::new(0.0, 0.0, 160.0, 40.0),
        state: ControlState::default(),
        theme: ThemeKind::Dark,
        palette: palette.clone(),
        effective_scale: 1.0,
        z_base: 10,
    };
    assert_eq!(
        emit_ctx.resolve_token(Token::PRIMARY),
        palette.color(Token::PRIMARY)
    );
    assert_eq!(emit_ctx.resolve_token(Token::custom(42)), custom_color);
}

#[test]
fn selectable_text_default_selection_token_is_token_selection() {
    let desc = SelectableTextDesc::new(Rect::new(0.0, 0.0, 140.0, 24.0), "Select me");
    assert_eq!(desc.selection_color, Token::SELECTION);
    let auto = SelectableTextDesc::text("Select me");
    assert_eq!(auto.selection_color, Token::SELECTION);
}
