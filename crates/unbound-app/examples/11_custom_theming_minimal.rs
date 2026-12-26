//! 11_custom_theming_minimal：零 Fluent 预设残留的自定义主题端到端最小示例。
//!
//! 演示内容：
//! - 零 `ProductPreset` / `AccentBrand` 预设依赖，直接使用 [`CustomPaletteSet`]
//!   成对注入自定义 Light / Dark 调色板（`high_contrast: None` 以验证内置高对比度回退）。
//! - 使用 [`Token::custom(0)`] 与 [`Token::custom(1)`] 定义应用专属品牌色与卡片底色。
//! - 应用级 `Arc<WidgetStyleDefaults>` 与控件级 [`StylePatch`] 稀疏覆写。
//! - [`ControlBehavior`] 零渲染交互核纯语义状态机验证。
//! - [`ViewBuilder::custom_layout_widget`] 中经 [`CustomLayoutEmitContext::resolve_token`]
//!   只读解析标准令牌与 `Token::custom(...)`。
//! - 浅色 / 深色主题切换按钮与清除自定义调色板演示。

use std::sync::Arc;

use unbound_app::prelude::*;
use unbound_app::{CustomPaletteSet, StylePatch, WidgetStyleDefaults};
use unbound_input::PointerButton;
use unbound_math::Vec2;
use unbound_widgets::{
    ActivationKey, ControlBehavior, ControlPointerInput, KeyTransition, PointerPhase,
    emit_draw_list,
};

const BTN_TOGGLE_THEME: u64 = 1101;
const BTN_TOGGLE_CUSTOM: u64 = 1102;
const BTN_ACTION: u64 = 1103;
const INPUT_NOTE: u64 = 1104;
const SWATCH_CUSTOM: u64 = 1105;

/// 应用级自定义品牌强调色槽位（LUT 256）。
const TOKEN_APP_BRAND: Token = Token::custom(0);
/// 应用级自定义卡片底色槽位（LUT 257）。
const TOKEN_APP_SURFACE: Token = Token::custom(1);

fn build_custom_palettes() -> CustomPaletteSet {
    let light = unbound_theme::win11::light()
        .with_color(Token::PRIMARY, Color::from_srgb8(0x0D, 0x94, 0x88, 0xFF))
        .with_custom_color(0, Color::from_srgb8(0x0D, 0x94, 0x88, 0xFF))
        .with_custom_color(1, Color::from_srgb8(0xEC, 0xFD, 0xF5, 0xFF));

    let dark = unbound_theme::win11::dark()
        .with_color(Token::PRIMARY, Color::from_srgb8(0x2D, 0xD4, 0xBF, 0xFF))
        .with_custom_color(0, Color::from_srgb8(0x2D, 0xD4, 0xBF, 0xFF))
        .with_custom_color(1, Color::from_srgb8(0x0F, 0x29, 0x26, 0xFF));

    // `high_contrast: None`：高对比度模式下自动强制回退框架内置高对比度调色板。
    CustomPaletteSet::new(light, dark)
}

fn build_style_defaults() -> Arc<WidgetStyleDefaults> {
    Arc::new(
        WidgetStyleDefaults::new()
            .with_button(StylePatch::new().with_bg(TOKEN_APP_BRAND).with_radius(8.0))
            .with_card(
                StylePatch::new()
                    .with_bg(TOKEN_APP_SURFACE)
                    .with_radius(12.0),
            )
            .with_text_input(
                StylePatch::new()
                    .with_border(TOKEN_APP_BRAND)
                    .with_radius(6.0),
            ),
    )
}

fn linear_to_srgb8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let srgb = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round().clamp(0.0, 255.0) as u8
}

fn color_to_srgba8(color: Color) -> [u8; 4] {
    [
        linear_to_srgb8(color.r),
        linear_to_srgb8(color.g),
        linear_to_srgb8(color.b),
        (color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[derive(Default)]
pub struct CustomThemingApp;

pub struct CustomThemingState {
    pub theme: ThemeKind,
    pub custom_active: bool,
    pub action_clicks: u32,
    pub note: String,
    pub behavior_verified: bool,
}

impl Application for CustomThemingApp {
    type State = CustomThemingState;

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        ctx.theme = ThemeKind::Dark;
        ctx.set_custom_palettes(build_custom_palettes());
        ctx.set_widget_style_defaults(build_style_defaults());

        // 演示 ControlBehavior 零渲染交互核纯函数语义
        let behavior = ControlBehavior::button();
        let focused = ControlState {
            focused: true,
            focus_visible: true,
            ..ControlState::default()
        };
        let ptr_down = behavior.step_pointer(focused, ControlPointerInput::Down { inside: true });
        let ptr_up =
            behavior.step_pointer(ptr_down.state, ControlPointerInput::Up { inside: true });
        let key_down = behavior.step_key(focused, ActivationKey::Space, KeyTransition::Down, false);
        let key_up = behavior.step_key(
            key_down.state,
            ActivationKey::Space,
            KeyTransition::Up,
            false,
        );
        let behavior_verified = ptr_down.state.phase == PointerPhase::Pressed
            && ptr_up.activated
            && key_down.state.phase == PointerPhase::Pressed
            && key_up.activated;

        CustomThemingState {
            theme: ThemeKind::Dark,
            custom_active: true,
            action_clicks: 0,
            note: "Custom token-backed input".to_string(),
            behavior_verified,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == BTN_TOGGLE_THEME => {
                state.theme = match state.theme {
                    ThemeKind::Light => ThemeKind::Dark,
                    ThemeKind::Dark | ThemeKind::HighContrast => ThemeKind::Light,
                };
                ctx.theme = state.theme;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            AppEvent::Click { node, .. } if node == BTN_TOGGLE_CUSTOM => {
                if state.custom_active {
                    let _ = ctx.clear_custom_palettes();
                    let _ = ctx.clear_widget_style_defaults();
                    state.custom_active = false;
                } else {
                    ctx.set_custom_palettes(build_custom_palettes());
                    ctx.set_widget_style_defaults(build_style_defaults());
                    state.custom_active = true;
                }
                EventOutcome::new(DirtyFlags::PAINT | DirtyFlags::LAYOUT)
            }
            AppEvent::Click { node, .. } if node == BTN_ACTION => {
                state.action_clicks = state.action_clicks.saturating_add(1);
                EventOutcome::new(DirtyFlags::PAINT | DirtyFlags::LAYOUT)
            }
            AppEvent::Text { text } => {
                state.note.push_str(&text);
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        view.column(ui_key!("root"), |col| {
            col.title_bar_custom(
                TitleBarDesc::new("11 — Custom Theming Minimal"),
                TitleBarSlots::default().actions(|act| {
                    act.button(
                        BTN_TOGGLE_THEME,
                        ButtonDesc::label(format!("Theme: {:?}", state.theme))
                            .size(ButtonSize::Sm)
                            .variant(ButtonVariant::Subtle),
                    );
                }),
            );

            col.card(
                ui_key!("theme_card"),
                CardDesc::default().with_style_patch(
                    StylePatch::new()
                        .with_bg(TOKEN_APP_SURFACE)
                        .with_radius(14.0),
                ),
                |card| {
                    card.row(ui_key!("status_row"), |row| {
                        row.badge(
                            ui_key!("palette_badge"),
                            BadgeDesc::label(if state.custom_active {
                                "Palette: Custom Light/Dark"
                            } else {
                                "Palette: Default Fallback"
                            }),
                        );
                        row.badge(
                            ui_key!("behavior_badge"),
                            BadgeDesc::label(if state.behavior_verified {
                                "ControlBehavior: OK"
                            } else {
                                "ControlBehavior: FAIL"
                            }),
                        );
                    });

                    card.divider(ui_key!("div_1"), DividerDesc::rule());

                    card.row(ui_key!("controls_row"), |row| {
                        row.button(
                            BTN_TOGGLE_THEME,
                            ButtonDesc::label(format!("Toggle {:?} / Flip", state.theme)),
                        );
                        row.button(
                            BTN_TOGGLE_CUSTOM,
                            ButtonDesc::label(if state.custom_active {
                                "Clear Custom Palettes"
                            } else {
                                "Apply Custom Palettes"
                            }),
                        );
                        row.button(
                            BTN_ACTION,
                            ButtonDesc::label(format!("Action ({})", state.action_clicks))
                                .with_style_patch(
                                    StylePatch::new().with_bg(TOKEN_APP_BRAND).with_radius(10.0),
                                ),
                        );
                    });

                    card.text_input(
                        INPUT_NOTE,
                        TextInputDesc::new(Rect::new(0.0, 0.0, 320.0, 34.0))
                            .with_placeholder("Type a note...")
                            .with_value(state.note.clone())
                            .with_style_patch(StylePatch::new().with_border(TOKEN_APP_BRAND)),
                    );

                    // 在 custom_layout_widget 中通过 resolve_token 只读解析标准令牌与 Token::custom(...)
                    card.custom_layout_widget(
                        SWATCH_CUSTOM,
                        RawNodeDesc::default()
                            .width(Dim::px(320.0))
                            .height(Dim::px(48.0)),
                        |emit_ctx, _text_ctx| {
                            let primary_rgba =
                                color_to_srgba8(emit_ctx.resolve_token(Token::PRIMARY));
                            let brand_rgba =
                                color_to_srgba8(emit_ctx.resolve_token(TOKEN_APP_BRAND));
                            let r = emit_ctx.rect;
                            let half_w = (r.size.x - 8.0).max(0.0) * 0.5;
                            let left = Rect::new(r.origin.x, r.origin.y, half_w, r.size.y);
                            let right =
                                Rect::new(r.origin.x + half_w + 8.0, r.origin.y, half_w, r.size.y);
                            let cmds = [
                                Draw2dCommand::rounded_rect(left, [8.0; 4], primary_rgba),
                                Draw2dCommand::rounded_rect(right, [8.0; 4], brand_rgba),
                            ];
                            emit_draw_list(r, &cmds, emit_ctx.z_base, true)
                        },
                    );
                },
            );
        });
    }
}

pub fn run_headless_check() {
    let mut runtime = AppRuntime::new(CustomThemingApp, Vec2::new(800.0, 600.0));
    let report = runtime.frame(0.0);
    assert!(
        report.primitives > 0,
        "Initial custom-themed scene should emit primitives"
    );
    assert!(runtime.state().custom_active);
    assert!(runtime.state().behavior_verified);
    assert_eq!(runtime.state().theme, ThemeKind::Dark);
    assert_eq!(TOKEN_APP_BRAND.raw(), 256);
    assert_eq!(TOKEN_APP_SURFACE.raw(), 257);

    // 切换主题 Dark -> Light
    if let Some(rect) = runtime.widget_rect(BTN_TOGGLE_THEME) {
        let p = rect.center();
        runtime.pointer_move(p);
        let _ = runtime.pointer_down(p, PointerButton::Left);
        let _ = runtime.pointer_up(p, PointerButton::Left);
        let _ = runtime.frame(1.0 / 60.0);
        assert_eq!(runtime.state().theme, ThemeKind::Light);
    }

    // 清除自定义调色板与默认样式表
    if let Some(rect) = runtime.widget_rect(BTN_TOGGLE_CUSTOM) {
        let p = rect.center();
        runtime.pointer_move(p);
        let _ = runtime.pointer_down(p, PointerButton::Left);
        let _ = runtime.pointer_up(p, PointerButton::Left);
        let _ = runtime.frame(2.0 / 60.0);
        assert!(!runtime.state().custom_active);
        assert!(runtime.context().custom_palettes().is_none());
        assert!(runtime.context().widget_style_defaults().is_none());
    }
}

#[test]
fn test_11_custom_theming_minimal_headless() {
    run_headless_check();
}

fn main() -> Result<(), PlatformError> {
    if std::env::args().any(|arg| arg == "--headless-check") {
        run_headless_check();
        println!("11_custom_theming_minimal: headless check passed cleanly!");
        return Ok(());
    }

    let config = WindowConfig {
        title: "11_custom_theming_minimal - Unbound UI".to_string(),
        width: 800,
        height: 600,
        ..Default::default()
    };
    run_windowed_with_host(HostProfile::DesktopApp, CustomThemingApp, config)
}
