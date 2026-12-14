//! Win11 控件样式升级与页面/展开器转场状态机的综合回归测试。
//!
//! 覆盖：
//! 1. `PageTransitionState` 全部 6 种 `NavigationTransitionInfo` 等价类、时间边界、瞬切与中途切页。
//! 2. `ButtonDesc::nav_item` 选中态回归护栏（无 `Token::PRIMARY` 外框、统一 `CornerRole::Control.base_radius() = 4.0`）。
//! 3. `SwitchDesc::with_state_labels` 开关态文案切换与空主标题零多余间距。
//! 4. `BannerDesc` Win11 InfoBar 风格（`Severity::Info` 使用 `Token::INFO_SOFT` + `Token::CARD_BORDER`）。
//! 5. `SettingsExpanderState` 展开进度 `tick` 平滑收敛与 `reduced_motion` / 瞬时切换。
//! 6. `NavigationViewDesc::with_transparent_content` 开关与 `BreadcrumbStyle::PageHeader` 公开契约。

use unbound_anim::{CategoryMotionPolicy, MotionCategory, MotionPolicy};
use unbound_math::{Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine};
use unbound_theme::CornerRole;
use unbound_theme::Token;
use unbound_widgets::banner::{BannerDesc, emit_banner};
use unbound_widgets::breadcrumb::{
    BreadcrumbDesc, BreadcrumbStyle, BreadcrumbTokens, CRUMB_PAGE_HEADER_FONT_SIZE,
    CRUMB_PAGE_HEADER_FONT_WEIGHT, CRUMB_PAGE_HEADER_GAP, Crumb, emit_breadcrumb_header,
};
use unbound_widgets::button::{ButtonDesc, ButtonVariant, emit_button};
use unbound_widgets::frame::{
    NavigationTransitionInfo, PageTransitionState, PageTransitionTransform,
};
use unbound_widgets::navigation_view::{
    NavigationViewDesc, NavigationViewItem, NavigationViewMenuItem, NavigationViewState,
    emit_navigation_view,
};
use unbound_widgets::settings_expander::{
    EXPANDER_CONTENT_BG_TOKEN, SETTINGS_EXPANDER_ANIM_DURATION_S, SETTINGS_EXPANDER_ITEM_HEIGHT,
    SettingsExpanderDesc, SettingsExpanderItem, SettingsExpanderState,
};
use unbound_widgets::switch::{SWITCH_SAFE_BOUNDS, SwitchDesc, SwitchLayout};
use unbound_widgets::{ControlState, PointerPhase, Severity, TextCtx, UiWidget};

/// 在无头环境下执行一段需要 `TextCtx` 的控件排版/发射闭包。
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

#[test]
fn page_transition_all_six_variants_follow_expected_trajectories() {
    // 1. SlideFromRight：正向 X 滑入归零。
    let mut state = PageTransitionState::new(1);
    state.navigate(2, NavigationTransitionInfo::SlideFromRight);
    assert!(state.is_animating());
    let start = state.current_transform();
    assert!(start.active);
    assert!(
        start.offset_x > 0.0,
        "SlideFromRight must start with positive offset_x"
    );
    assert!(start.offset_y.abs() < f32::EPSILON);
    assert!((start.scale - 1.0).abs() < f32::EPSILON);
    assert!(state.tick(0.05));
    let mid = state.current_transform();
    assert!(mid.offset_x > 0.0 && mid.offset_x < start.offset_x);
    assert!(mid.opacity > start.opacity);
    assert!(!state.tick(1.0));
    assert_eq!(
        state.current_transform(),
        PageTransitionTransform::identity()
    );

    // 2. SlideFromLeft：负向 X 滑入归零。
    state.navigate(3, NavigationTransitionInfo::SlideFromLeft);
    let start = state.current_transform();
    assert!(start.active);
    assert!(
        start.offset_x < 0.0,
        "SlideFromLeft must start with negative offset_x"
    );
    assert!(start.offset_y.abs() < f32::EPSILON);
    assert!((start.scale - 1.0).abs() < f32::EPSILON);
    assert!(state.tick(0.05));
    let mid = state.current_transform();
    assert!(mid.offset_x < 0.0 && mid.offset_x > start.offset_x);
    assert!(!state.tick(1.0));
    assert_eq!(
        state.current_transform(),
        PageTransitionTransform::identity()
    );

    // 3. DrillIn：轻度放大（< 1.0 -> 1.0）+ 正向 X 左移归零。
    state.navigate(4, NavigationTransitionInfo::DrillIn);
    let start = state.current_transform();
    assert!(start.active);
    assert!(
        start.offset_x > 0.0,
        "DrillIn must start with positive offset_x"
    );
    assert!(start.scale < 1.0, "DrillIn must start scaled down (< 1.0)");
    assert!(start.offset_y.abs() < f32::EPSILON);
    assert!(state.tick(0.06));
    let mid = state.current_transform();
    assert!(mid.offset_x > 0.0 && mid.offset_x < start.offset_x);
    assert!(mid.scale > start.scale && mid.scale < 1.0);
    assert!(!state.tick(1.0));
    assert_eq!(
        state.current_transform(),
        PageTransitionTransform::identity()
    );

    // 4. DrillOut：轻度收缩（> 1.0 -> 1.0）+ 负向 X 右移归零。
    state.navigate(5, NavigationTransitionInfo::DrillOut);
    let start = state.current_transform();
    assert!(start.active);
    assert!(
        start.offset_x < 0.0,
        "DrillOut must start with negative offset_x"
    );
    assert!(start.scale > 1.0, "DrillOut must start scaled up (> 1.0)");
    assert!(start.offset_y.abs() < f32::EPSILON);
    assert!(state.tick(0.06));
    let mid = state.current_transform();
    assert!(mid.offset_x < 0.0 && mid.offset_x > start.offset_x);
    assert!(mid.scale < start.scale && mid.scale > 1.0);
    assert!(!state.tick(1.0));
    assert_eq!(
        state.current_transform(),
        PageTransitionTransform::identity()
    );

    // 5. Entrance：正向 Y 上浮归零。
    state.navigate(6, NavigationTransitionInfo::Entrance);
    let start = state.current_transform();
    assert!(start.active);
    assert!(start.offset_x.abs() < f32::EPSILON);
    assert!(
        start.offset_y > 0.0,
        "Entrance must start with positive offset_y"
    );
    assert!((start.scale - 1.0).abs() < f32::EPSILON);
    assert!(state.tick(0.05));
    let mid = state.current_transform();
    assert!(mid.offset_y > 0.0 && mid.offset_y < start.offset_y);
    assert!(!state.tick(1.0));
    assert_eq!(
        state.current_transform(),
        PageTransitionTransform::identity()
    );

    // 6. Suppress：零时长瞬切。
    assert!(
        NavigationTransitionInfo::Suppress
            .default_duration_s()
            .abs()
            < f32::EPSILON
    );
    state.navigate(7, NavigationTransitionInfo::Suppress);
    assert_eq!(state.active_route_id(), 7);
    assert!(!state.is_animating());
    assert!((state.progress() - 1.0).abs() < f32::EPSILON);
    assert_eq!(
        state.current_transform(),
        PageTransitionTransform::identity()
    );
    assert!(!state.tick(0.016));
}

#[test]
fn page_transition_handles_non_positive_dt_and_completes_to_identity() {
    let mut state = PageTransitionState::new(10);
    // 初始静止态调用 tick 必须安全返回 false。
    assert!(!state.is_animating());
    assert!(!state.tick(0.016));
    assert_eq!(
        state.current_transform(),
        PageTransitionTransform::identity()
    );

    state.navigate(20, NavigationTransitionInfo::SlideFromRight);
    let initial_transform = state.current_transform();

    // 零值、负值与非有限 dt 不得推进或倒退进度，且保持动画活跃。
    for bad_dt in [0.0_f32, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(
            state.tick(bad_dt),
            "tick({bad_dt:?}) on active transition must keep animating"
        );
        assert!(
            state.progress().abs() < f32::EPSILON,
            "tick({bad_dt:?}) must not advance progress"
        );
        assert_eq!(state.current_transform(), initial_transform);
    }

    // 逐步推进直到结束，结束帧必须返回 false 且回到 identity。
    let duration = NavigationTransitionInfo::SlideFromRight.default_duration_s();
    assert!(state.tick(duration * 0.5));
    assert!(state.is_animating());
    assert!(!state.tick(duration * 0.5 + 0.01));
    assert!(!state.is_animating());
    assert!((state.progress() - 1.0).abs() < f32::EPSILON);
    assert_eq!(
        state.current_transform(),
        PageTransitionTransform::identity()
    );
}

#[test]
fn page_transition_reduced_motion_same_route_guard_and_mid_flight_reset() {
    let mut state = PageTransitionState::new(1);

    // 同路由导航不得重复触发转场动画。
    state.navigate(1, NavigationTransitionInfo::SlideFromRight);
    assert!(!state.is_animating());
    assert_eq!(
        state.current_transform(),
        PageTransitionTransform::identity()
    );

    // 启动 SlideFromRight 并推进到中途。
    state.navigate(2, NavigationTransitionInfo::SlideFromRight);
    assert!(state.tick(0.08));
    let mid_progress = state.progress();
    assert!(mid_progress > 0.0 && mid_progress < 1.0);

    // 动画进行中重复导航至同一目标路由不得重置当前进度。
    state.navigate(2, NavigationTransitionInfo::DrillIn);
    assert!((state.progress() - mid_progress).abs() < f32::EPSILON);

    // 中途切换至全新路由必须重置进度并切换至新转场曲线。
    state.navigate(3, NavigationTransitionInfo::Entrance);
    assert_eq!(state.active_route_id(), 3);
    assert!(state.is_animating());
    assert!(state.progress().abs() < f32::EPSILON);
    let entrance_start = state.current_transform();
    assert!(entrance_start.offset_x.abs() < f32::EPSILON);
    assert!(entrance_start.offset_y > 0.0);

    // 开启 reduced_motion 立即收口当前转场，且后续切换保持瞬切。
    state.set_reduced_motion(true);
    assert!(!state.is_animating());
    assert!((state.progress() - 1.0).abs() < f32::EPSILON);
    assert_eq!(
        state.current_transform(),
        PageTransitionTransform::identity()
    );

    state.navigate(4, NavigationTransitionInfo::DrillIn);
    assert_eq!(state.active_route_id(), 4);
    assert!(!state.is_animating());
    assert_eq!(
        state.current_transform(),
        PageTransitionTransform::identity()
    );
}

#[test]
fn button_nav_item_selected_has_no_primary_border_and_uses_control_radius() {
    let mut active_nav = ButtonDesc::nav_item("System", true);
    active_nav.rect = Rect::new(0.0, 0.0, 200.0, 32.0);

    let tokens = active_nav.tokens();
    assert_eq!(active_nav.variant, ButtonVariant::Subtle);
    assert_eq!(tokens.fill, Token::NAV_SELECTED);
    assert_eq!(
        tokens.border,
        Token::NONE,
        "selected nav_item must not use a PRIMARY outline border"
    );
    assert_ne!(tokens.border, Token::PRIMARY);
    assert!(
        (active_nav.radius - CornerRole::Control.base_radius()).abs() < f32::EPSILON,
        "nav_item radius must match CornerRole::Control.base_radius() (4.0)"
    );

    // 发射图元校验：背景图元（位于索引 0 阴影图元之后）填充为 NAV_SELECTED、无 PRIMARY 边框，且存在左侧 3x16 强调指示条。
    let out = emit_button(1, &active_nav, ControlState::default(), &mut []);
    let bg = out
        .primitives
        .get(1)
        .expect("nav_item emits background primitive after shadow");
    assert_eq!(bg.fill_token_or_uv, u32::from(Token::NAV_SELECTED.raw()));
    assert_eq!(bg.border_token_or_tex, u32::from(Token::NONE.raw()));
    assert!(
        out.primitives
            .iter()
            .all(|p| p.border_token_or_tex != u32::from(Token::PRIMARY.raw())),
        "selected nav_item must not emit any PRIMARY border primitive"
    );
    let has_indicator_bar = out.primitives.iter().any(|p| {
        p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
            && (p.size[0] - 3.0).abs() < 0.5
            && (p.size[1] - 16.0).abs() < 0.5
    });
    assert!(
        has_indicator_bar,
        "selected nav_item must emit a 3x16 PRIMARY vertical indicator bar"
    );

    // 紧凑按钮与图标按钮圆角同步统一至 CornerRole::Control.base_radius() = 4.0。
    let compact = ButtonDesc::new(Rect::ZERO, "Apply").compact();
    let icon = ButtonDesc::icon_btn("Close");
    assert!((compact.radius - CornerRole::Control.base_radius()).abs() < f32::EPSILON);
    assert!((icon.radius - CornerRole::Control.base_radius()).abs() < f32::EPSILON);
}

#[test]
fn switch_state_labels_toggle_and_empty_main_label_avoids_extra_padding() {
    let default_switch = SwitchDesc::new(Rect::ZERO, "Bluetooth");
    assert_eq!(default_switch.active_state_label(), None);

    let with_labels = default_switch.with_state_labels("On", "Off");
    assert_eq!(with_labels.active_state_label(), Some("Off"));
    let turned_on = with_labels.with_on(true);
    assert_eq!(turned_on.active_state_label(), Some("On"));

    // 空主标题 + Row 布局不得预留多余标签间距，固有宽度精确等于含左右 1px 抗锯齿留白的安全包围盒宽度（42px）。
    let bare_empty = SwitchDesc::new(Rect::ZERO, "").with_layout(SwitchLayout::Row);
    let empty_with_state = SwitchDesc::new(Rect::ZERO, "")
        .with_layout(SwitchLayout::Row)
        .with_state_labels("On", "Off");
    let titled_with_state = SwitchDesc::new(Rect::ZERO, "Notifications")
        .with_layout(SwitchLayout::Row)
        .with_state_labels("On", "Off");

    with_text_ctx(|text_ctx| {
        let bare_size = bare_empty.intrinsic_size(text_ctx);
        assert!(
            (bare_size.x - SWITCH_SAFE_BOUNDS.0).abs() < 1e-3,
            "empty-label Row switch must match safe bounds width (expected {}, got {})",
            SWITCH_SAFE_BOUNDS.0,
            bare_size.x
        );

        let empty_state_size = empty_with_state.intrinsic_size(text_ctx);
        let titled_state_size = titled_with_state.intrinsic_size(text_ctx);
        assert!(
            empty_state_size.x > bare_size.x,
            "state label must contribute width beyond bare track"
        );
        assert!(
            empty_state_size.x < titled_state_size.x,
            "empty main label must stay narrower than titled switch"
        );

        // 开关态发射均能稳定产出字形与图元且无异常。
        let rect = Rect::new(0.0, 0.0, empty_state_size.x.max(96.0), 32.0);
        let off_out =
            empty_with_state.emit_laid_out(1, rect, ControlState::default(), &false, text_ctx);
        let on_out =
            empty_with_state.emit_laid_out(1, rect, ControlState::default(), &true, text_ctx);
        assert!(!off_out.primitives.is_empty());
        assert!(!on_out.primitives.is_empty());
    });
}

#[test]
fn banner_uses_win11_infobar_tokens_circular_badge_and_subtle_close_button() {
    let rect = Rect::new(16.0, 16.0, 480.0, 48.0);
    let info_desc = BannerDesc::new(rect, "All items are up to date", Severity::Info);
    let idle_out = emit_banner(1, &info_desc, ControlState::default(), &[]);

    // 容器背景为 INFO_SOFT，边框固定为 1px CARD_BORDER。
    let bg = idle_out
        .primitives
        .first()
        .expect("banner emits container primitive");
    assert_eq!(bg.fill_token_or_uv, u32::from(Token::INFO_SOFT.raw()));
    assert_eq!(bg.border_token_or_tex, u32::from(Token::CARD_BORDER.raw()));

    // 左侧语义状态徽章为 16x16 圆形（而非旧版 4px 竖条），颜色为 Token::INFO。
    let badge = idle_out
        .primitives
        .get(1)
        .expect("banner emits status badge");
    assert_eq!(badge.fill_token_or_uv, u32::from(Token::INFO.raw()));
    assert!((badge.size[0] - 16.0).abs() < 1e-3);
    assert!((badge.size[1] - 16.0).abs() < 1e-3);

    // 关闭按钮静息态为透明 Subtle（Token::NONE），悬停态为 Token::CONTROL_HOVER。
    let hovered_state = ControlState {
        phase: PointerPhase::Hovered,
        ..ControlState::default()
    };
    let hover_out = emit_banner(1, &info_desc, hovered_state, &[]);
    let has_subtle_idle_close = idle_out.primitives.iter().any(|p| {
        p.fill_token_or_uv == u32::from(Token::NONE.raw()) && (p.size[0] - 24.0).abs() < 1e-3
    });
    let has_hover_close = hover_out.primitives.iter().any(|p| {
        p.fill_token_or_uv == u32::from(Token::CONTROL_HOVER.raw())
            && (p.size[0] - 24.0).abs() < 1e-3
    });
    assert!(
        has_subtle_idle_close,
        "idle banner close button must use subtle Token::NONE fill"
    );
    assert!(
        has_hover_close,
        "hovered banner close button must use Token::CONTROL_HOVER fill"
    );

    // 其余严重级别同样使用柔和背景 + CARD_BORDER 描边。
    for (severity, expected_fill) in [
        (Severity::Success, Token::SUCCESS_SOFT),
        (Severity::Warning, Token::WARNING_SOFT),
        (Severity::Error, Token::ERROR_SOFT),
    ] {
        let out = emit_banner(
            2,
            &BannerDesc::new(rect, "Status notice", severity),
            ControlState::default(),
            &[],
        );
        let container = out.primitives.first().expect("banner container");
        assert_eq!(container.fill_token_or_uv, u32::from(expected_fill.raw()));
        assert_eq!(
            container.border_token_or_tex,
            u32::from(Token::CARD_BORDER.raw())
        );
    }
}

#[test]
fn settings_expander_state_ticks_smoothly_and_handles_reduced_motion_and_snap() {
    assert_eq!(EXPANDER_CONTENT_BG_TOKEN, Token::EXPANDER_CONTENT_BG);

    // 1. 展开过程平滑单调推进并收敛至 1.0。
    let mut state = SettingsExpanderState::new(false);
    assert!(!state.expanded);
    assert!(state.progress.abs() < f32::EPSILON);

    state.expand();
    assert!(state.expanded);
    assert!(state.progress.abs() < f32::EPSILON);

    // 零值与负值 dt 不得使进度倒退。
    assert!(state.tick(0.0));
    assert!(state.tick(-0.5));
    assert!(state.progress.abs() < f32::EPSILON);

    let mut prev = state.progress;
    let mut steps = 0_u32;
    while state.tick(0.03) {
        assert!(
            state.progress >= prev && state.progress <= 1.0,
            "expand progress must advance monotonically: prev={prev}, curr={}",
            state.progress
        );
        prev = state.progress;
        steps += 1;
        assert!(
            steps < 30,
            "SettingsExpanderState must converge within 180ms"
        );
    }
    assert!((state.progress - 1.0).abs() < f32::EPSILON);

    // 2. 收起过程平滑单调回落至 0.0。
    state.collapse();
    assert!(!state.expanded);
    let mut prev_down = state.progress;
    let mut down_steps = 0_u32;
    while state.tick(0.03) {
        assert!(
            state.progress <= prev_down && state.progress >= 0.0,
            "collapse progress must decrease monotonically: prev={prev_down}, curr={}",
            state.progress
        );
        prev_down = state.progress;
        down_steps += 1;
        assert!(
            down_steps < 30,
            "SettingsExpanderState collapse must converge"
        );
    }
    assert!(state.progress.abs() < f32::EPSILON);

    // 3. 瞬时吸附与 reduced_motion 瞬切。
    state.toggle();
    assert!(state.expanded);
    assert!(state.tick(SETTINGS_EXPANDER_ANIM_DURATION_S * 0.25));
    assert!(state.progress > 0.0 && state.progress < 1.0);
    state.snap();
    assert!((state.progress - 1.0).abs() < f32::EPSILON);

    state.collapse();
    assert!(!state.tick_with_policy(0.001, MotionPolicy::reduced()));
    assert!(state.progress.abs() < f32::EPSILON);

    state.set_reduced_motion(true);
    state.toggle();
    assert!(state.expanded);
    assert!((state.progress - 1.0).abs() < f32::EPSILON);
    state.collapse();
    assert!(!state.expanded);
    assert!(state.progress.abs() < f32::EPSILON);

    // 4. 描述符展开高度随 progress 线性缩放。
    let items = vec![
        SettingsExpanderItem::new("First option"),
        SettingsExpanderItem::new("Second option"),
    ];
    let full_desc = SettingsExpanderDesc::new(Rect::new(0.0, 0.0, 520.0, 68.0), "Advanced")
        .expanded(true)
        .with_items(items.clone());
    let half_desc = SettingsExpanderDesc::new(Rect::new(0.0, 0.0, 520.0, 68.0), "Advanced")
        .expanded(true)
        .with_expand_progress(0.5)
        .with_items(items);
    let expected_full = 2.0 * SETTINGS_EXPANDER_ITEM_HEIGHT;
    assert!((full_desc.items_height() - expected_full).abs() < 1e-3);
    assert!((half_desc.items_height() - expected_full * 0.5).abs() < 1e-3);
}

#[test]
fn navigation_view_transparent_content_and_breadcrumb_page_header_contract() {
    // 1. NavigationViewDesc::with_transparent_content 开关行为校验。
    let rect = Rect::new(0.0, 0.0, 1024.0, 640.0);
    let items = vec![
        NavigationViewMenuItem::Item(NavigationViewItem::new(1, "Home")),
        NavigationViewMenuItem::Item(NavigationViewItem::new(2, "Display")),
    ];
    let opaque_desc = NavigationViewDesc::new(rect, items.clone());
    assert!(!opaque_desc.transparent_content);
    let transparent_desc = NavigationViewDesc::new(rect, items).with_transparent_content(true);
    assert!(transparent_desc.transparent_content);

    let opaque_state = NavigationViewState::from_desc(&opaque_desc);
    let transparent_state = NavigationViewState::from_desc(&transparent_desc);

    with_text_ctx(|text_ctx| {
        let opaque_out = emit_navigation_view(
            1,
            &opaque_desc,
            ControlState::default(),
            &opaque_state,
            text_ctx,
        );
        let transparent_out = emit_navigation_view(
            1,
            &transparent_desc,
            ControlState::default(),
            &transparent_state,
            text_ctx,
        );

        let has_content_surface = |out: &unbound_widgets::navigation_view::NavigationViewOutput| {
            out.output.primitives.iter().any(|p| {
                p.fill_token_or_uv == u32::from(Token::NAV_CONTENT_BG.raw())
                    && p.border_token_or_tex == u32::from(Token::NAV_CONTENT_STROKE.raw())
            })
        };
        assert!(
            has_content_surface(&opaque_out),
            "default NavigationView must emit NAV_CONTENT_BG surface"
        );
        assert!(
            !has_content_surface(&transparent_out),
            "transparent_content NavigationView must skip NAV_CONTENT_BG surface"
        );
        assert_eq!(
            opaque_out.layout.content_rect, transparent_out.layout.content_rect,
            "transparent_content must preserve content_rect geometry"
        );
        assert_eq!(
            opaque_out.output.primitives.len(),
            transparent_out.output.primitives.len() + 1,
            "transparent_content must omit exactly the content surface primitive"
        );

        // 2. BreadcrumbStyle::PageHeader 公开契约校验。
        assert!(
            (BreadcrumbStyle::PageHeader.font_size() - CRUMB_PAGE_HEADER_FONT_SIZE).abs()
                < f32::EPSILON
        );
        assert!((CRUMB_PAGE_HEADER_FONT_SIZE - 28.0).abs() < f32::EPSILON);
        assert_eq!(
            BreadcrumbStyle::PageHeader.font_weight(),
            CRUMB_PAGE_HEADER_FONT_WEIGHT
        );
        assert_eq!(CRUMB_PAGE_HEADER_FONT_WEIGHT, 600);
        assert!(
            (BreadcrumbStyle::PageHeader.default_gap() - CRUMB_PAGE_HEADER_GAP).abs()
                < f32::EPSILON
        );
        assert!((CRUMB_PAGE_HEADER_GAP - 10.0).abs() < f32::EPSILON);
        assert!(
            (BreadcrumbStyle::PageHeader.default_separator_width() - 12.0).abs() < f32::EPSILON
        );

        let header_tokens = BreadcrumbTokens::for_style(BreadcrumbStyle::PageHeader);
        assert_eq!(header_tokens, BreadcrumbTokens::page_header());
        assert_eq!(header_tokens.text, Token::TEXT_SECONDARY);
        assert_eq!(header_tokens.text_current, Token::TEXT_PRIMARY);
        assert_eq!(header_tokens.separator, Token::TEXT_SECONDARY);

        let crumbs = vec![Crumb::new(10, "System"), Crumb::new(11, "Display")];
        let crumb_desc = BreadcrumbDesc::new(Rect::new(0.0, 0.0, 600.0, 40.0), crumbs)
            .style(BreadcrumbStyle::PageHeader);
        assert_eq!(crumb_desc.style, BreadcrumbStyle::PageHeader);
        assert!((crumb_desc.gap - 10.0).abs() < f32::EPSILON);
        assert!((crumb_desc.separator_width - 12.0).abs() < f32::EPSILON);

        let header_out = emit_breadcrumb_header(&crumb_desc, ControlState::default(), text_ctx);
        assert_eq!(
            header_out.sub_a11y.len(),
            2,
            "two crumbs must emit two a11y nodes"
        );
        assert!(
            header_out.primitives.len() >= 2,
            "PageHeader breadcrumb must emit separator and crumb primitives"
        );
    });
}

#[test]
fn four_category_motion_policy_isolates_controls_and_stops_tier2_decorative_keepalive() {
    use unbound_icons::AnimatedIconPreset;
    use unbound_widgets::accordion::{AccordionDesc, AccordionSection, AccordionState};
    use unbound_widgets::animated_icon::{AnimatedIconDesc, AnimatedIconState};
    use unbound_widgets::avoidance::{
        AvoidanceLayerId, AvoidancePlacementState, AvoidanceRectAnimator, AvoidanceSolution,
        AvoidanceSolvedItem,
    };
    use unbound_widgets::collapsible::CollapsibleState;
    use unbound_widgets::ergonomics::UiWidget;
    use unbound_widgets::navigation_view::{
        NavigationViewDesc, NavigationViewItem, NavigationViewMenuItem, NavigationViewState,
    };
    use unbound_widgets::progress::{ProgressDesc, ProgressState};
    use unbound_widgets::scroll::{
        ScrollBarVisibility, ScrollState, ScrollViewDesc, SmoothWheelHandler,
    };
    use unbound_widgets::skeleton::{
        LoadingGateConfig, LoadingGateState, SkeletonDesc, SkeletonState,
    };
    use unbound_widgets::spinner::{SpinnerDesc, SpinnerState, emit_spinner};
    use unbound_widgets::tabs::{TabsDesc, TabsState};
    use unbound_widgets::toast::{ToastEntry, ToastStack};
    use unbound_widgets::viewport_2d::Viewport2DController;
    use unbound_widgets::{ControlState, Severity, WidgetTickOutcome};

    let movement_off = MotionPolicy::normal().with_category(
        MotionCategory::Movement,
        CategoryMotionPolicy::new(false, 1.0),
    );
    let scrolling_off = MotionPolicy::normal().with_category(
        MotionCategory::Scrolling,
        CategoryMotionPolicy::new(false, 1.0),
    );
    let fade_off = MotionPolicy::normal().with_category(
        MotionCategory::SurfaceFade,
        CategoryMotionPolicy::new(false, 1.0),
    );
    let decorative_off = MotionPolicy::normal().with_category(
        MotionCategory::Decorative,
        CategoryMotionPolicy::new(false, 1.0),
    );

    // 1. Movement 关闭时，位移/展开类控件瞬切收敛，不影响 Scrolling / Decorative。
    let mut page = PageTransitionState::new(1).with_policy(movement_off);
    page.navigate(2, NavigationTransitionInfo::SlideFromRight);
    assert!(!page.is_animating());
    assert!(!page.tick_with_policy(0.016, movement_off));
    assert!((page.progress() - 1.0).abs() < f32::EPSILON);

    let mut expander = SettingsExpanderState::new(false);
    expander.set_motion_policy(movement_off);
    expander.expand();
    assert!((expander.progress - 1.0).abs() < f32::EPSILON);
    assert!(!expander.tick(0.016));

    let mut collapsible = CollapsibleState {
        open: true,
        ..Default::default()
    };
    assert!(!collapsible.tick_with_policy(0.016, movement_off));
    assert!((collapsible.progress - 1.0).abs() < f32::EPSILON);

    let nav_desc = NavigationViewDesc::new(
        Rect::new(0.0, 0.0, 960.0, 600.0),
        vec![
            NavigationViewMenuItem::Item(NavigationViewItem::new(1, "Home")),
            NavigationViewMenuItem::Item(NavigationViewItem::new(2, "Settings")),
        ],
    );
    let mut nav = NavigationViewState::from_desc(&nav_desc);
    nav.set_motion_policy(movement_off, &nav_desc);
    nav.set_pane_open(false, &nav_desc);
    assert!(!nav.tick_with_policy(0.016, &nav_desc, movement_off));

    let tabs_desc = TabsDesc::new(Rect::new(0.0, 0.0, 400.0, 40.0), &["One", "Two"]);
    let mut tabs = TabsState::new(0);
    tabs.sync(&tabs_desc);
    tabs.set_motion_policy(movement_off);
    tabs.active = 1;
    tabs.sync(&tabs_desc);
    assert!(!tabs.advance_with_policy(0.016, movement_off));

    let acc_desc = AccordionDesc::new(
        Rect::new(0.0, 0.0, 320.0, 300.0),
        vec![AccordionSection::new(1, "A", 120.0)],
    );
    let mut acc = AccordionState::new(1);
    acc.open(&acc_desc, 0);
    assert!(!acc.advance_with_policy(0.016, movement_off));
    assert!((acc.body_height(0) - 120.0).abs() < 0.1);

    let mut avoid_anim = AvoidanceRectAnimator::default();
    let sol_a = AvoidanceSolution {
        items: vec![AvoidanceSolvedItem {
            id: 1,
            layer: AvoidanceLayerId::CHROME,
            desired_rect: Rect::new(0.0, 0.0, 100.0, 40.0),
            resolved_rect: Rect::new(0.0, 0.0, 100.0, 40.0),
            offset: Vec2::ZERO,
            displaced: false,
            overlapped: false,
            overlap_area: 0.0,
            placement_state: AvoidancePlacementState::Full,
        }],
    };
    let sol_b = AvoidanceSolution {
        items: vec![AvoidanceSolvedItem {
            id: 1,
            layer: AvoidanceLayerId::CHROME,
            desired_rect: Rect::new(80.0, 40.0, 120.0, 40.0),
            resolved_rect: Rect::new(80.0, 40.0, 120.0, 40.0),
            offset: Vec2::ZERO,
            displaced: false,
            overlapped: false,
            overlap_area: 0.0,
            placement_state: AvoidancePlacementState::Full,
        }],
    };
    assert!(!avoid_anim.step(&sol_a, 0.016, movement_off, false));
    assert!(!avoid_anim.step(&sol_b, 0.016, movement_off, false));
    assert_eq!(
        avoid_anim.rect_of(1),
        Some(Rect::new(80.0, 40.0, 120.0, 40.0))
    );

    let mut vp = Viewport2DController::new(Vec2::new(800.0, 600.0));
    vp.set_zoom_at_cursor(
        Vec2::new(200.0, 150.0),
        Rect::new(0.0, 0.0, 400.0, 300.0),
        2.0,
        movement_off,
    );
    assert!(!vp.step(0.016, movement_off));
    assert!((vp.zoom - 2.0).abs() < 1e-4);

    // 在同一 movement_off 策略下，Scrolling 与 Decorative 仍正常推进。
    let scroll_desc =
        ScrollViewDesc::new(Rect::new(0.0, 0.0, 300.0, 200.0), Vec2::new(300.0, 1000.0))
            .with_scrollbar_visibility(ScrollBarVisibility::Auto);
    let mut scroll = ScrollState::new();
    scroll.scroll_by(&scroll_desc, Vec2::new(0.0, 120.0));
    assert!(scroll.step_with_policy(&scroll_desc, 0.016, movement_off));
    assert!(scroll.offset().y > 0.0 && scroll.offset().y < 120.0);

    let mut wheel = SmoothWheelHandler::new(0.0);
    wheel.push_wheel_delta_with_policy(120.0, 0.0, 500.0, movement_off);
    assert!(wheel.tick_with_policy(0.016, movement_off));
    assert!(wheel.current > 0.0 && wheel.current < 120.0);

    // Scrolling 关闭时立即吸附。
    let mut wheel_snap = SmoothWheelHandler::new(0.0);
    wheel_snap.push_wheel_delta_with_policy(120.0, 0.0, 500.0, scrolling_off);
    assert!(!wheel_snap.tick_with_policy(0.016, scrolling_off));
    assert!((wheel_snap.current - 120.0).abs() < f32::EPSILON);

    // 2. SurfaceFade 与 Movement 速度缩放及隔离（ToastStack）。
    let mut toast_normal = ToastStack::new();
    let mut toast_fast = ToastStack::new();
    let mut entry_n = ToastEntry::new(1, "Saved", Severity::Info).with_duration(1000.0);
    entry_n.opacity_spring.value = 0.0;
    let mut entry_f = ToastEntry::new(1, "Saved", Severity::Info).with_duration(1000.0);
    entry_f.opacity_spring.value = 0.0;
    toast_normal.push(entry_n);
    toast_fast.push(entry_f);
    let fade_2x = MotionPolicy::normal().with_category(
        MotionCategory::SurfaceFade,
        CategoryMotionPolicy::new(true, 2.0),
    );
    let _ = toast_normal.tick(16.0, MotionPolicy::normal());
    let _ = toast_fast.tick(16.0, fade_2x);
    assert!(
        toast_fast.entry(1).unwrap().opacity_spring.value
            > toast_normal.entry(1).unwrap().opacity_spring.value
    );

    let mut toast_snap_fade = ToastStack::new();
    let mut entry_sf = ToastEntry::new(2, "Done", Severity::Success).with_duration(1000.0);
    entry_sf.opacity_spring.value = 0.0;
    toast_snap_fade.push(entry_sf);
    let _ = toast_snap_fade.tick(16.0, fade_off);
    assert!((toast_snap_fade.entry(2).unwrap().opacity_spring.value - 1.0).abs() < f32::EPSILON);

    // 3. Decorative 关闭时严格停止 ADR-0107 Tier 2 连续保活并降级为静态可见。
    let mut sk_state = SkeletonState::new();
    assert!(sk_state.tick_with_policy(0.1, true, movement_off));
    assert!(!sk_state.tick_with_policy(0.1, true, decorative_off));
    let sk_desc = SkeletonDesc::new(Rect::new(0.0, 0.0, 120.0, 20.0));
    let sk_static_out = sk_desc.render_with_policy(&sk_state, decorative_off);
    assert_eq!(sk_static_out.primitives.len(), 1);

    let spin_desc = SpinnerDesc::spinning(Rect::new(0.0, 0.0, 24.0, 24.0));
    let mut spin_state = SpinnerState::new();
    let spin_active = spin_desc.tick(&mut spin_state, 0.2, movement_off);
    assert!(spin_active.keep_animating);
    assert!(spin_state.phase() > 0.0);
    let spin_snap = spin_desc.tick(&mut spin_state, 0.2, decorative_off);
    assert!(!spin_snap.keep_animating);
    assert!(spin_snap.repaint);
    assert_eq!(
        spin_desc.tick(&mut spin_state, 0.2, decorative_off),
        WidgetTickOutcome::IDLE
    );
    let spin_out = emit_spinner(&spin_desc, ControlState::default());
    assert_eq!(spin_out.primitives.len(), 2);

    let prog_desc = ProgressDesc::new(Rect::new(0.0, 0.0, 200.0, 6.0)).indeterminate();
    let mut prog_state = ProgressState::new();
    let prog_active = prog_desc.tick(&mut prog_state, 0.2, movement_off);
    assert!(prog_active.keep_animating);
    let prog_snap = prog_desc.tick(&mut prog_state, 0.2, decorative_off);
    assert!(!prog_snap.keep_animating);
    assert_eq!(
        prog_desc.tick(&mut prog_state, 0.2, decorative_off),
        WidgetTickOutcome::IDLE
    );

    let icon_desc = AnimatedIconDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0))
        .with_preset(AnimatedIconPreset::Pulse);
    let mut icon_state = AnimatedIconState::new();
    let icon_active = icon_desc.tick(&mut icon_state, 0.2, movement_off);
    assert!(icon_active.keep_animating);
    let icon_snap = icon_desc.tick(&mut icon_state, 0.2, decorative_off);
    assert!(!icon_snap.keep_animating);
    assert_eq!(
        icon_desc.tick(&mut icon_state, 0.2, decorative_off),
        WidgetTickOutcome::IDLE
    );

    // LoadingGateState 在 Decorative 关闭时不触发连续保活，仅在未满 min_visible_ms 且已就绪时保留离散唤醒。
    let mut gate =
        LoadingGateState::loading(LoadingGateConfig::immediate().with_min_visible_ms(100));
    assert!(!gate.needs_continuous_animation(decorative_off));
    assert!(gate.needs_continuous_animation(movement_off));
    assert!(!gate.tick(0.05, decorative_off));
    gate.set_loading_with_policy(false, decorative_off);
    assert!(gate.is_animating(decorative_off));
    assert!(!gate.needs_continuous_animation(decorative_off));
    assert!(gate.tick(0.10, decorative_off));
    assert!(!gate.tick(1.0, decorative_off));
}
