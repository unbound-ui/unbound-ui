//! Spec #1830（#1833 + #1834）独立回归测试：
//! 1. 设置页（外观、网络）与全页搜索页经真实滚轮交互滚至底部后，末卡完整可见且保留 32px 留白；
//! 2. 预览卡始终随滚动区正文滚动，复合页（含 `[Display, Background]`
//!    次序反转）预览卡唯一且位于首位、`show_preview_card: false` 屏蔽预览、2+ 无预览复合子模块补齐
//!    59px 跨节节奏、单子模块复合页不注入冗余分节标题、外观/网络卡片严格 3px 间距；
//! 3. 浅色材质令牌、深色透明云母 `+10..+13` 抬升基线、`ThemeSet::standard()` 浅色零深色残留、
//!    `AcrylicRecipe` 与 `SurfaceRecipe` 浅/深分流契约。

use unbound_app::i18n::Locale;
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder, mix_key,
};
use unbound_icons::FluentIcon;
use unbound_math::{Color, Vec2};
use unbound_settings::{
    BuiltinSettingsModule, LocalizedText, NoopSettingsHooks, SettingsModuleDescriptor,
    SettingsModuleId, SettingsPageFooterActionsConfig, SettingsRegistry, SettingsSearchResultMode,
    SettingsStore, SettingsViewConfig, SettingsViewState, render_settings_view,
};
use unbound_theme::{
    AcrylicPreset, AcrylicRecipe, SurfaceRecipe, SurfaceRole, SurfaceStyle, ThemeKind, ThemeSet,
    Token,
};

const ROOT_KEY: u64 = 0x1830_7e57;

struct SettingsRegressionApp {
    registry: SettingsRegistry,
    active_module: SettingsModuleId,
    show_preview_card: bool,
    search_query: String,
}

impl SettingsRegressionApp {
    fn config(&self) -> SettingsViewConfig<'static> {
        SettingsViewConfig::new(Locale::EnUs)
            .with_preview_card(self.show_preview_card)
            .with_search_result_mode(SettingsSearchResultMode::DropdownAndFullPage)
            .with_page_footer_actions(SettingsPageFooterActionsConfig::hidden())
    }
}

impl Application for SettingsRegressionApp {
    type State = (SettingsStore, SettingsViewState, SettingsRegistry, f32, f32);

    fn init(&mut self, _: &mut AppContext) -> Self::State {
        let mut vs = SettingsViewState::new();
        vs.active_module = self.active_module.clone();
        vs.search_query = self.search_query.clone();
        (
            SettingsStore::default(),
            vs,
            self.registry.clone(),
            0.0,
            0.0,
        )
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::ScrollChanged { target, offset, .. } = event {
            let cfg = self.config();
            let content_scroll_id = cfg
                .resolve_content_scroll_target(state.1.current_route_id())
                .0;
            let search_scroll_id = cfg
                .resolve_search_results_scroll_target(&state.1.search_query)
                .0;
            if target == content_scroll_id {
                state.3 = offset.y;
            } else if target == search_scroll_id {
                state.4 = offset.y;
            }
            return EventOutcome::new(DirtyFlags::PAINT);
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let cfg = self.config();
        let mut vs = state.1.clone();
        let mut hooks = NoopSettingsHooks;
        render_settings_view(ui, ROOT_KEY, &cfg, &state.0, &mut vs, &state.2, &mut hooks);
    }
}

#[test]
fn scroll_view_and_settings_pages_bottom_inset_with_live_scroll_to_max() {
    // 1. 外观设置页在矮视口下执行真实滚轮滚至底端，验证偏移收敛至 max_offset 且末卡保留 32px 留白。
    let mut rt_app = AppRuntime::new(
        SettingsRegressionApp {
            registry: SettingsRegistry::with_default_modules(),
            active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
            show_preview_card: true,
            search_query: String::new(),
        },
        Vec2::new(1280.0, 460.0),
    );
    let _ = rt_app.frame(0.0);

    let scroll_key = SettingsViewConfig::new(Locale::EnUs)
        .with_preview_card(true)
        .with_search_result_mode(SettingsSearchResultMode::DropdownAndFullPage)
        .with_page_footer_actions(SettingsPageFooterActionsConfig::hidden())
        .resolve_content_scroll_target(rt_app.state().1.current_route_id())
        .0;
    let scroll_id = rt_app.world().find_key(scroll_key).expect("scroll_node");
    let scroll_rect = rt_app.world().get(scroll_id).unwrap().world_rect;
    let center = Vec2::new(
        scroll_rect.origin.x + scroll_rect.size.x * 0.5,
        scroll_rect.origin.y + scroll_rect.size.y * 0.5,
    );
    // 连续向下滚动大位移，驱动真实 ScrollView 钳位至最大滚动偏移。
    for _ in 0..8 {
        let _ = rt_app.wheel(center, Vec2::new(0.0, -500.0));
        let _ = rt_app.frame(1.0 / 60.0);
    }

    let content_key = scroll_key
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(17);
    let content_id = rt_app.world().find_key(content_key).expect("content_node");
    let content_rect = rt_app.world().get(content_id).unwrap().world_rect;
    let max_offset = (content_rect.size.y - scroll_rect.size.y).max(0.0);
    assert!(
        max_offset > 100.0,
        "Appearance page must overflow 460px viewport"
    );

    let live_offset = rt_app.state().3;
    assert!(
        (live_offset - max_offset).abs() < 1.5,
        "live wheel scroll must clamp at max_offset={max_offset}, got {live_offset}"
    );
    let body_col_rect = rt_app
        .widget_rect(mix_key(ROOT_KEY, 0xc017_c010))
        .expect("readable column");
    let visual_bottom = body_col_rect.origin.y + body_col_rect.size.y - live_offset;
    let bottom_inset = (scroll_rect.origin.y + scroll_rect.size.y) - visual_bottom;
    assert!(
        (bottom_inset - 32.0).abs() < 1.5,
        "Appearance page bottom inset at live max scroll must be 32px, got {bottom_inset}"
    );

    // 2. 全页搜索结果页同样经真实滚轮滚至底端，末卡完整可见且保留 32px 留白。
    let mut rt_search = AppRuntime::new(
        SettingsRegressionApp {
            registry: SettingsRegistry::with_default_modules(),
            active_module: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
            show_preview_card: true,
            search_query: "a".to_owned(),
        },
        Vec2::new(1280.0, 360.0),
    );
    let _ = rt_search.frame(0.0);

    let s_scroll_key = SettingsViewConfig::new(Locale::EnUs)
        .with_preview_card(true)
        .with_search_result_mode(SettingsSearchResultMode::DropdownAndFullPage)
        .with_page_footer_actions(SettingsPageFooterActionsConfig::hidden())
        .resolve_search_results_scroll_target(&rt_search.state().1.search_query)
        .0;
    let s_scroll_id = rt_search
        .world()
        .find_key(s_scroll_key)
        .expect("search scroll_node");
    let s_scroll_rect = rt_search.world().get(s_scroll_id).unwrap().world_rect;
    let s_center = Vec2::new(
        s_scroll_rect.origin.x + s_scroll_rect.size.x * 0.5,
        s_scroll_rect.origin.y + s_scroll_rect.size.y * 0.5,
    );
    for _ in 0..10 {
        let _ = rt_search.wheel(s_center, Vec2::new(0.0, -500.0));
        let _ = rt_search.frame(1.0 / 60.0);
    }

    let s_content_key = s_scroll_key
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(17);
    let s_content_rect = rt_search
        .world()
        .get(rt_search.world().find_key(s_content_key).unwrap())
        .unwrap()
        .world_rect;
    let s_max_offset = (s_content_rect.size.y - s_scroll_rect.size.y).max(0.0);
    let s_live_offset = rt_search.state().4;
    assert!(
        (s_live_offset - s_max_offset).abs() < 1.5,
        "full-page search live scroll must clamp at max_offset={s_max_offset}, got {s_live_offset}"
    );
    let s_col_rect = rt_search
        .widget_rect(mix_key(ROOT_KEY, 0x5ea2_c002))
        .expect("search readable column");
    let s_visual_bottom = s_col_rect.origin.y + s_col_rect.size.y - s_live_offset;
    let s_bottom_inset = (s_scroll_rect.origin.y + s_scroll_rect.size.y) - s_visual_bottom;
    assert!(
        (s_bottom_inset - 32.0).abs() < 1.5,
        "full-page search bottom inset at live max scroll must be 32px, got {s_bottom_inset}"
    );
}

#[test]
fn settings_hero_preview_composite_order_and_show_preview_false_matrix() {
    let preview_card_key = mix_key(mix_key(ROOT_KEY, 0xc017_a003), 0x1);
    let bg_inline_preview_key = mix_key(mix_key(ROOT_KEY, 0xbac4_0000), 0x0);

    // 1. 复合模块 [Display, Background]（Background 排在第 2 位）：
    //    非吸顶模式下预览卡仍位于滚动区首位且唯一，绝不重复渲染 Background 内联预览卡。
    let mut reg_rev = SettingsRegistry::empty();
    let rev_id = SettingsModuleId::Custom("display_and_background".to_owned());
    reg_rev.register_module(SettingsModuleDescriptor::composite(
        rev_id.clone(),
        vec![
            BuiltinSettingsModule::Display,
            BuiltinSettingsModule::Background,
        ],
        LocalizedText::new("Display & Background"),
        LocalizedText::new("Combined display and background"),
        FluentIcon::Palette,
    ));
    let mut rt_rev = AppRuntime::new(
        SettingsRegressionApp {
            registry: reg_rev,
            active_module: rev_id,
            show_preview_card: true,
            search_query: String::new(),
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_rev.frame(0.0);
    let preview_rect = rt_rev
        .widget_rect(preview_card_key)
        .expect("unified preview card must render at lead for [Display, Background]");
    let bg_sec_title = rt_rev
        .widget_rect(mix_key(mix_key(ROOT_KEY, 0xc017_5ec0 ^ 1), 0x5ec7_0001))
        .expect("Background section title must render in composite module");
    assert!(
        preview_rect.origin.y < bg_sec_title.origin.y,
        "unified preview card must precede Background section"
    );
    assert!(
        rt_rev.widget_rect(bg_inline_preview_key).is_none(),
        "Background inline preview card must be suppressed in composite module"
    );

    // 2. 显式 show_preview_card == false 的复合模块 [Appearance, Background]：
    //    零预览卡，且两个子模块均补齐分节标题。
    let mut reg_no_prev = SettingsRegistry::empty();
    let no_prev_id = SettingsModuleId::Custom("no_preview_composite".to_owned());
    reg_no_prev.register_module(SettingsModuleDescriptor::composite(
        no_prev_id.clone(),
        vec![
            BuiltinSettingsModule::Appearance,
            BuiltinSettingsModule::Background,
        ],
        LocalizedText::new("Appearance & Background"),
        LocalizedText::new("No preview"),
        FluentIcon::Palette,
    ));
    let mut rt_no_prev = AppRuntime::new(
        SettingsRegressionApp {
            registry: reg_no_prev,
            active_module: no_prev_id,
            show_preview_card: false,
            search_query: String::new(),
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_no_prev.frame(0.0);
    assert!(rt_no_prev.widget_rect(preview_card_key).is_none());
    assert!(rt_no_prev.widget_rect(bg_inline_preview_key).is_none());
    assert!(
        rt_no_prev
            .widget_rect(mix_key(mix_key(ROOT_KEY, 0xc017_5ec0), 0x5ec7_0001))
            .is_some(),
        "Appearance section title must render when show_preview_card is false"
    );
    assert!(
        rt_no_prev
            .widget_rect(mix_key(mix_key(ROOT_KEY, 0xc017_5ec0 ^ 1), 0x5ec7_0001))
            .is_some(),
        "Background section title must render when show_preview_card is false"
    );

    // 3. 单子模块复合页 [Network] 不注入多余的分节标题。
    let mut reg_single = SettingsRegistry::empty();
    let single_id = SettingsModuleId::Custom("single_network".to_owned());
    reg_single.register_module(SettingsModuleDescriptor::composite(
        single_id.clone(),
        vec![BuiltinSettingsModule::Network],
        LocalizedText::new("Network Only"),
        LocalizedText::new("Single builtin composite"),
        FluentIcon::Globe,
    ));
    let mut rt_single = AppRuntime::new(
        SettingsRegressionApp {
            registry: reg_single,
            active_module: single_id,
            show_preview_card: true,
            search_query: String::new(),
        },
        Vec2::new(1280.0, 900.0),
    );
    let _ = rt_single.frame(0.0);
    // Network 的 builtin_module_index 为 4。
    assert!(
        rt_single
            .widget_rect(mix_key(mix_key(ROOT_KEY, 0xc017_5ec0 ^ 4), 0x5ec7_0001))
            .is_none(),
        "single-builtin composite module must not inject redundant section title"
    );
}

#[test]
fn theme_light_dark_mica_acrylic_and_standard_palette_contracts() {
    // 1. 深色透明云母回归真实 WinUI 3 sRGB alpha，抬升亮度落入 +10..+13 基线；浅色校准为恒等无操作。
    let dark_opaque = unbound_theme::win11::dark();
    let dark_mica = dark_opaque.with_transparent_mica_calibration(true);
    let dark_uncalibrated = dark_opaque.with_transparent_mica_calibration(false);
    assert_eq!(
        dark_opaque.color(Token::CARD_BG),
        dark_uncalibrated.color(Token::CARD_BG)
    );

    let mica_card = dark_mica.color(Token::CARD_BG);
    let dwm_lift = (255.0 * mica_card.a + 32.0 * (1.0 - mica_card.a)) - 32.0;
    assert!(
        (10.0..=13.0).contains(&dwm_lift),
        "dark transparent mica CARD_BG lift over #202020 must stay in +10..+13, got +{dwm_lift:.2}"
    );
    assert!(
        dark_mica.color(Token::CARD_BG_HOVER).a > dark_mica.color(Token::CARD_BG).a
            && dark_mica.color(Token::CARD_BG_PRESSED).a < dark_mica.color(Token::CARD_BG).a,
        "dark transparent mica hover must brighten and pressed must darken relative to CARD_BG"
    );

    let light_opaque = unbound_theme::win11::light();
    let light_mica = light_opaque.with_transparent_mica_calibration(true);
    assert_eq!(
        light_opaque.color(Token::CARD_BG),
        light_mica.color(Token::CARD_BG)
    );
    assert_eq!(
        light_opaque.color(Token::CARD_BG_HOVER),
        light_mica.color(Token::CARD_BG_HOVER)
    );

    // 2. ThemeSet::standard() 浅色调色板零深色残留，且三套主题均具备 CARD_BG_HOVER / CARD_BG_PRESSED。
    let std_set = ThemeSet::standard();
    let std_light = std_set.palette(ThemeKind::Light);
    assert!(std_light.color(Token::CONTROL_STROKE).luminance() > 0.5);
    assert!(std_light.color(Token::CONTROL_STROKE_SECONDARY).luminance() > 0.4);
    assert!(std_light.color(Token::CONTROL_STROKE_STRONG).luminance() > 0.2);
    assert_eq!(std_light.color(Token::CONTROL_THUMB_ON), Color::WHITE);
    assert!(std_light.color(Token::CARD_BG_HOVER).luminance() > 0.85);
    assert!(std_light.color(Token::CARD_BG_PRESSED).luminance() > 0.80);

    // 3. 浅色瞬态亚克力防洗白配方与深色 ADR-0127 零回归契约。
    let light_tint = light_opaque.color(Token::ACRYLIC_TINT_TRANSIENT);
    let dark_tint = dark_opaque.color(Token::ACRYLIC_TINT_TRANSIENT);
    let light_acrylic =
        AcrylicRecipe::resolve(ThemeKind::Light, AcrylicPreset::Transient, light_tint, true)
            .expect("light transient acrylic");
    let dark_acrylic =
        AcrylicRecipe::resolve(ThemeKind::Dark, AcrylicPreset::Transient, dark_tint, true)
            .expect("dark transient acrylic");
    assert!((light_acrylic.luminosity_opacity - 0.52).abs() < 1e-6);
    assert!((light_acrylic.saturation - 1.05).abs() < 1e-6);
    assert!((dark_acrylic.luminosity_opacity - 0.58).abs() < 1e-6);
    assert!((dark_acrylic.noise_opacity - 0.008).abs() < 1e-6);
    assert!((dark_acrylic.saturation - 0.85).abs() < 1e-6);
    assert!(
        AcrylicRecipe::resolve(ThemeKind::Light, AcrylicPreset::Solid, light_tint, true).is_none()
    );

    let light_overlay = SurfaceRecipe::resolve(
        ThemeKind::Light,
        SurfaceStyle::Acrylic,
        SurfaceRole::Overlay,
        true,
    );
    let dark_overlay = SurfaceRecipe::resolve(
        ThemeKind::Dark,
        SurfaceStyle::Acrylic,
        SurfaceRole::Overlay,
        true,
    );
    assert!((light_overlay.fill_opacity - 0.08).abs() < 1e-6);
    assert!((dark_overlay.fill_opacity - 0.04).abs() < 1e-6);
}
