//! 模块化 Win11 设置系统演示页（基于 `unbound_settings`）。
//! lang-allow: bilingual settings module metadata; Chinese is the zh-CN half
//!
//! 展示下游桌面应用如何零样板接入框架级模块化设置系统：
//! - 默认装配全部 7 大内置模块（Appearance、Background、Display、Language、Network、Updates、PromptsAndBehavior）；
//! - 额外注册自定义业务模块 `"showcase_custom"`（`"Showcase Demo"`）；
//! - 向内置 `Appearance` 模块注入 Showcase 专属扩展行插槽（Pixel Snap 与 Live FPS HUD）；
//! - 将设置事件流实时联动至 Showcase 的主题、缩放、语言、动效、窗口后景与真实自更新运行时状态。

use unbound_abi::{Align, Dim, Edges, Position, RawNodeDesc};
use unbound_app::{AppContext, Locale, ViewBuilder, mix_key};
use unbound_backdrop::MaterialKind;
use unbound_icons::FluentColorIcon;
use unbound_installer_bridge::{InstallArtifactsBridgeOutcome, InstallArtifactsSettingsBridge};
use unbound_math::{Color, Rect};
use unbound_platform::WindowBackdropMaterial;
use unbound_settings::{
    BackdropPreferenceKind, BuiltinSettingsModule, LocalizedText, SettingsActionDecoder,
    SettingsEvent, SettingsExtensionSlot, SettingsItemMeta, SettingsModuleDescriptor,
    SettingsModuleId, SettingsRegistry, SettingsRenderHooks, SettingsState, SettingsViewBuilderExt,
    SettingsViewConfig, apply_event,
};
use unbound_theme::{
    CornerRole, ThemeKind, ThemePreference, Token, resolve_effective_backdrop_preference,
    typography,
};
use unbound_updater_ui::{BridgeEventOutcome, BridgeHostAction};
use unbound_widgets::SwitchDesc;

use crate::pages::{ExampleDef, PageInfo};
use crate::state::{GalleryState, ZOOM_STEPS};
use crate::updater::ShowcaseUpdater;

/// 自定义示例模块的稳定标识符。
pub const SHOWCASE_CUSTOM_MODULE_ID: &str = "showcase_custom";

/// 设置视图顶层容器的稳定节点键。
const SETTINGS_VIEW_ROOT_KEY: u64 = 0x5348_5345_5454_0001;
/// 设置页面绝对定位外框节点键。
const SETTINGS_VIEW_HOST_KEY: u64 = 0x5348_5345_5454_0002;

/// 内置 `Appearance` 模块扩展行插槽：像素对齐开关动作键。
pub const ACTION_EXTRA_PIXEL_SNAP: u64 = 0x5348_5345_5454_1001;
/// 内置 `Appearance` 模块扩展行插槽：实时帧率 HUD 浮窗开关动作键。
pub const ACTION_EXTRA_HUD_OVERLAY: u64 = 0x5348_5345_5454_1002;
/// 自定义模块 `"showcase_custom"`：遥测数据上报开关动作键。
pub const ACTION_CUSTOM_TELEMETRY_OPT_IN: u64 = 0x5348_5345_5454_2001;
/// 自定义模块 `"showcase_custom"`：紧凑卡片密度开关动作键。
pub const ACTION_CUSTOM_COMPACT_CARDS: u64 = 0x5348_5345_5454_2003;

/// 设置页静态元数据。
pub const SETTINGS_INFO: PageInfo = PageInfo {
    title: "Settings",
    short: "Settings",
    description: "Modular Windows 11 settings system with three-state theme following, background personalization, display scaling, open i18n, motion controls, and zero-boilerplate custom module extension.",
    crates: &["unbound-app", "unbound-theme", "unbound-widgets"],
    keywords: "settings personalization theme accent backdrop background scale font language motion custom module",
};

/// 设置页改由 `ViewBuilder::settings_system` 声明式渲染，不再使用旧版静态示例卡片列表。
pub const SETTINGS_EXAMPLES: &[ExampleDef] = &[];

/// 构建 Showcase 专属的 [`SettingsRegistry`]：
/// 保留全部 7 大内置模块（含 Network 与 Updates），追加 1 个自定义示例模块 `"showcase_custom"`，
/// 并向内置 `Appearance` 模块注入可搜索的扩展行元数据。
#[must_use]
pub fn build_showcase_settings_registry() -> SettingsRegistry {
    let mut registry = SettingsRegistry::with_default_modules();

    // 向内置 Appearance 模块注入可搜索扩展行插槽元数据。
    registry.register_extra_items(
        BuiltinSettingsModule::Appearance,
        vec![
            SettingsItemMeta {
                item_id: "appearance.showcase_pixel_snap".to_owned(),
                module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
                subpage_id: None,
                title: LocalizedText::bilingual(
                    "Pixel Snap alignment",
                    "像素网格对齐（Pixel Snap）",
                ),
                description: LocalizedText::bilingual(
                    "Snap layout geometry to physical device pixels for crisp edges.",
                    "将布局边界贴合物理像素网格，保持边缘锐利清晰。",
                ),
                keywords: vec![
                    "pixel".to_owned(),
                    "snap".to_owned(),
                    "crisp".to_owned(),
                    "像素对齐".to_owned(),
                ],
            },
            SettingsItemMeta {
                item_id: "appearance.showcase_hud_overlay".to_owned(),
                module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
                subpage_id: None,
                title: LocalizedText::bilingual("Live FPS HUD overlay", "实时帧率 HUD 浮窗"),
                description: LocalizedText::bilingual(
                    "Show floating frame-rate and primitive count telemetry overlay.",
                    "在窗口右上角叠加显示实时帧率、图元数与帧耗时面板。",
                ),
                keywords: vec![
                    "hud".to_owned(),
                    "fps".to_owned(),
                    "overlay".to_owned(),
                    "帧率".to_owned(),
                ],
            },
        ],
    );

    // 在中部 App 分区注册分组头与自定义示例模块，完整演练 Experience -> App -> System 三段式侧栏。
    let custom_module_id = SettingsModuleId::Custom(SHOWCASE_CUSTOM_MODULE_ID.to_owned());
    registry.register_app_group(
        LocalizedText::bilingual("Showcase", "展厅扩展"),
        [SettingsModuleDescriptor::new(
            custom_module_id.clone(),
            LocalizedText::bilingual("Showcase Demo", "展厅自定义模块"),
            LocalizedText::bilingual(
                "Example custom business module registered via SettingsRegistry without boilerplate.",
                "通过 SettingsRegistry 零样板注册的自定义业务模块示例，支持全局搜索直达。",
            ),
            FluentColorIcon::Apps,
        )
        .with_items(vec![
            SettingsItemMeta {
                item_id: "showcase_custom.telemetry_opt_in".to_owned(),
                module_id: custom_module_id.clone(),
                subpage_id: None,
                title: LocalizedText::bilingual(
                    "Diagnostics telemetry opt-in",
                    "诊断遥测采集开关",
                ),
                description: LocalizedText::bilingual(
                    "Collect local frame-time histograms for Showcase diagnostics.",
                    "在本地收集帧耗时分布直方图用于展厅性能分析。",
                ),
                keywords: vec![
                    "telemetry".to_owned(),
                    "diagnostics".to_owned(),
                    "showcase".to_owned(),
                    "遥测".to_owned(),
                ],
            },
            SettingsItemMeta {
                item_id: "showcase_custom.compact_cards".to_owned(),
                module_id: custom_module_id,
                subpage_id: None,
                title: LocalizedText::bilingual("Compact demo card density", "紧凑示例卡片密度"),
                description: LocalizedText::bilingual(
                    "Use tighter vertical spacing across custom demo cards.",
                    "在自定义演示卡片之间采用更紧凑的纵向间距。",
                ),
                keywords: vec![
                    "compact".to_owned(),
                    "density".to_owned(),
                    "cards".to_owned(),
                    "紧凑".to_owned(),
                ],
            },
        ])],
    );

    registry
}

/// Showcase 设置扩展钩子：向内置 `Appearance` 模块注入扩展行，并渲染自定义 `"showcase_custom"` 模块。
struct ShowcaseSettingsHooks {
    locale: Locale,
    pixel_snap: bool,
    show_hud: bool,
    telemetry_opt_in: bool,
    compact_cards: bool,
    theme_summary: String,
    scale_summary: String,
}

impl ShowcaseSettingsHooks {
    /// 渲染一行带标题、说明与右侧布尔开关的标准化设置卡片行。
    fn render_toggle_row(
        view: &mut ViewBuilder<'_>,
        row_key: u64,
        action_key: u64,
        title: &str,
        description: &str,
        checked: bool,
    ) {
        let mut card_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .padding(Edges::ltrb(16.0, 12.0, 16.0, 12.0))
            .gap(12.0)
            .radius(CornerRole::Card.base_radius())
            .fill_token(u32::from(Token::CARD_BG.raw()))
            .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
        card_desc.align_items = Align::Center as u8;
        card_desc.flex_shrink = 0.0;

        view.container(row_key, card_desc, |row| {
            let mut text_col = RawNodeDesc::container().column().gap(2.0);
            text_col.flex_grow = 1.0;
            text_col.min_width = Dim::px(0.0);
            row.container(mix_key(row_key, 0x1), text_col, |col| {
                col.text_primary(
                    mix_key(row_key, 0x2),
                    title,
                    typography::font_size::BODY,
                    typography::weight::SEMIBOLD,
                );
                col.text_muted(
                    mix_key(row_key, 0x3),
                    description,
                    typography::font_size::CAPTION,
                );
            });
            row.unscoped(|ui| {
                ui.switch(action_key, SwitchDesc::on(checked));
            });
        });
    }
}

impl SettingsRenderHooks for ShowcaseSettingsHooks {
    fn render_slot(&mut self, view: &mut ViewBuilder<'_>, slot: SettingsExtensionSlot<'_>) {
        if slot != SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Appearance) {
            return;
        }
        let section_title = self.locale.pick(
            "Showcase Extensions (Injected via SettingsRenderHooks)",
            "展厅扩展插槽（通过 SettingsRenderHooks 注入）",
        );
        view.text_primary(
            mix_key(ACTION_EXTRA_PIXEL_SNAP, 0x10),
            section_title,
            typography::font_size::BODY_STRONG,
            typography::weight::SEMIBOLD,
        );
        Self::render_toggle_row(
            view,
            mix_key(ACTION_EXTRA_PIXEL_SNAP, 0x20),
            ACTION_EXTRA_PIXEL_SNAP,
            self.locale
                .pick("Pixel Snap alignment", "像素网格对齐（Pixel Snap）"),
            self.locale.pick(
                "Align layout coordinates to physical pixels for crisp lines and borders.",
                "将布局坐标贴合物理像素网格，保持线条与边框锐利清晰。",
            ),
            self.pixel_snap,
        );
        Self::render_toggle_row(
            view,
            mix_key(ACTION_EXTRA_HUD_OVERLAY, 0x20),
            ACTION_EXTRA_HUD_OVERLAY,
            self.locale
                .pick("Live FPS HUD overlay", "实时帧率 HUD 浮窗"),
            self.locale.pick(
                "Toggle the floating frame-time and primitive telemetry HUD in the title bar.",
                "切换显示右上角悬浮帧耗时与图元统计 HUD 面板。",
            ),
            self.show_hud,
        );
    }

    fn render_custom_module(
        &mut self,
        view: &mut ViewBuilder<'_>,
        custom_id: &str,
        _subpage: Option<&str>,
    ) {
        if custom_id != SHOWCASE_CUSTOM_MODULE_ID {
            return;
        }
        let summary_title = self
            .locale
            .pick("Live Showcase Binding", "展厅实时联动状态");
        let summary_desc = format!("{} · {}", self.theme_summary, self.scale_summary);

        let mut summary_card = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(Edges::ltrb(16.0, 14.0, 16.0, 14.0))
            .gap(4.0)
            .radius(CornerRole::Card.base_radius())
            .fill_token(u32::from(Token::CARD_BG.raw()))
            .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
        summary_card.flex_shrink = 0.0;
        view.container(
            mix_key(ACTION_CUSTOM_TELEMETRY_OPT_IN, 0x5),
            summary_card,
            |card| {
                card.text_primary(
                    mix_key(ACTION_CUSTOM_TELEMETRY_OPT_IN, 0x6),
                    summary_title,
                    typography::font_size::BODY_STRONG,
                    typography::weight::SEMIBOLD,
                );
                card.text_muted(
                    mix_key(ACTION_CUSTOM_TELEMETRY_OPT_IN, 0x7),
                    summary_desc,
                    typography::font_size::CAPTION,
                );
            },
        );

        Self::render_toggle_row(
            view,
            mix_key(ACTION_CUSTOM_TELEMETRY_OPT_IN, 0x20),
            ACTION_CUSTOM_TELEMETRY_OPT_IN,
            self.locale
                .pick("Diagnostics telemetry opt-in", "诊断遥测采集开关"),
            self.locale.pick(
                "Collect local frame-time histograms for Showcase performance demos.",
                "在本地收集帧耗时分布直方图用于展厅性能演示。",
            ),
            self.telemetry_opt_in,
        );
        Self::render_toggle_row(
            view,
            mix_key(ACTION_CUSTOM_COMPACT_CARDS, 0x20),
            ACTION_CUSTOM_COMPACT_CARDS,
            self.locale
                .pick("Compact demo card density", "紧凑示例卡片密度"),
            self.locale.pick(
                "Demonstrates custom module boolean state persisted alongside built-in modules.",
                "演示自定义业务模块布尔状态与内置设置模块协同管理。",
            ),
            self.compact_cards,
        );
    }
}

/// 在 Showcase 主内容视口内使用 `ViewBuilder::settings_system` 声明式渲染完整设置页。
pub fn render_settings_page(
    view: &mut ViewBuilder<'_>,
    content_rect: Rect,
    state: &mut GalleryState,
) {
    let config = SettingsViewConfig::new(state.locale)
        .with_sidebar(true)
        .with_system_dark(state.system_dark)
        .with_system_accent(state.system_accent)
        .with_system_transparency(state.system_transparency_enabled);

    let theme_summary = match state.settings_state.appearance.theme {
        ThemePreference::System => format!(
            "Theme: Follow System ({})",
            if state.system_dark { "Dark" } else { "Light" }
        ),
        ThemePreference::Light => "Theme: Light".to_owned(),
        ThemePreference::Dark => "Theme: Dark".to_owned(),
        ThemePreference::HighContrast => "Theme: High Contrast".to_owned(),
    };
    let scale_pct = (state.settings_state.display.clamped_ui_scale() * 100.0).round() as u32;
    let scale_summary = format!("UI Scale: {scale_pct}% · Locale: {}", state.locale.tag());

    let mut hooks = ShowcaseSettingsHooks {
        locale: state.locale,
        pixel_snap: state.pixel_snap,
        show_hud: state.show_hud,
        telemetry_opt_in: state.custom_telemetry_opt_in,
        compact_cards: state.custom_compact_cards,
        theme_summary,
        scale_summary,
    };

    let mut host_desc = RawNodeDesc::container()
        .row()
        .width(Dim::px(content_rect.size.x.max(0.0)))
        .height(Dim::px(content_rect.size.y.max(0.0)));
    host_desc.position = Position::Absolute as u8;
    host_desc.inset = Edges {
        left: content_rect.origin.x,
        top: content_rect.origin.y,
        right: 0.0,
        bottom: 0.0,
    };

    view.container(SETTINGS_VIEW_HOST_KEY, host_desc, |host| {
        let _ = host.settings_system(
            SETTINGS_VIEW_ROOT_KEY,
            &config,
            &state.settings_state,
            &mut state.settings_view_state,
            &state.settings_registry,
            &mut hooks,
        );
    });
}

/// 根据 `settings_state.appearance.theme` 与当前 `system_dark` 同步 Showcase 实际生效的三态主题。
pub fn sync_theme_from_preference(state: &mut GalleryState) {
    state.theme = state.settings_state.effective_theme_kind(state.system_dark);
}

/// 将线性 sRGB 颜色转换为窗口亚克力后景使用的 ARGB8  tint 色值。
fn color_to_acrylic_tint_argb(color: Color) -> u32 {
    let r = (unbound_math::color::linear_to_srgb(color.r.clamp(0.0, 1.0)) * 255.0).round() as u32;
    let g = (unbound_math::color::linear_to_srgb(color.g.clamp(0.0, 1.0)) * 255.0).round() as u32;
    let b = (unbound_math::color::linear_to_srgb(color.b.clamp(0.0, 1.0)) * 255.0).round() as u32;
    (0xCCu32 << 24) | ((r & 0xFF) << 16) | ((g & 0xFF) << 8) | (b & 0xFF)
}

/// 查找与给定连续 UI 缩放最接近的顶栏快捷缩放档位下标。
#[must_use]
pub fn nearest_zoom_step(scale: f32) -> usize {
    let mut best_idx = 0usize;
    let mut best_dist = f32::MAX;
    for (idx, &step) in ZOOM_STEPS.iter().enumerate() {
        let dist = (step - scale).abs();
        if dist < best_dist {
            best_dist = dist;
            best_idx = idx;
        }
    }
    best_idx
}

/// 将设置系统的后景偏好映射为 `unbound_backdrop::MaterialKind`。
pub const fn map_backdrop_material(kind: BackdropPreferenceKind) -> MaterialKind {
    match kind {
        BackdropPreferenceKind::Mica => MaterialKind::Mica,
        BackdropPreferenceKind::Tabbed => MaterialKind::MicaAlt,
        BackdropPreferenceKind::Acrylic => MaterialKind::Acrylic,
        BackdropPreferenceKind::None => MaterialKind::None,
    }
}

/// 计算当前设置态在给定主题与系统透明闸门下的生效后景材质与窗口后景（ADR-0091 二选一契约）。
///
/// 当处于任意自定义背景模式、高对比度主题或系统关闭透明效果时，运行时后景挂起为 `None`
/// 且绝不改写持久化 `settings.appearance.backdrop`。
#[must_use]
pub fn resolve_showcase_effective_backdrop(
    settings: &SettingsState,
    theme: ThemeKind,
    system_transparency_enabled: bool,
) -> (MaterialKind, WindowBackdropMaterial) {
    let effective_pref = resolve_effective_backdrop_preference(
        settings.background.mode,
        settings.appearance.backdrop,
        theme,
        system_transparency_enabled,
    );
    (
        map_backdrop_material(effective_pref),
        settings.effective_window_backdrop(theme, system_transparency_enabled),
    )
}

/// 将当前设置态的生效后景与后景强度同步至 Showcase 材质选择与 [`AppContext`]。
pub fn sync_effective_backdrop_to_showcase(state: &mut GalleryState, ctx: &mut AppContext) {
    let (material, window_backdrop) = resolve_showcase_effective_backdrop(
        &state.settings_state,
        ctx.theme,
        state.system_transparency_enabled,
    );
    let strength = state.settings_state.effective_backdrop_strength();
    state.backdrop_selection.material = material;
    state.set_backdrop_strength(strength);
    ctx.set_backdrop(Some(window_backdrop));
    ctx.set_backdrop_strength(strength);
}

/// 将 `SettingsState` 的全部核心偏好一次性同步至 Showcase 状态与 [`AppContext`]（用于重置后回写）。
fn sync_all_settings_to_showcase(state: &mut GalleryState, ctx: &mut AppContext) {
    sync_theme_from_preference(state);
    ctx.theme = state.settings_state.effective_theme_kind(state.system_dark);

    let accent = state
        .settings_state
        .resolve_accent_color(state.system_accent);
    state.backdrop_accent_tint = color_to_acrylic_tint_argb(accent);

    ctx.set_surface_style(state.settings_state.appearance.surface_style);
    ctx.set_corner_settings(state.settings_state.appearance.corner);
    ctx.set_tab_sizing(state.settings_state.appearance.tab_sizing);
    ctx.set_outline_settings(
        state
            .settings_state
            .appearance
            .outline_focus
            .to_theme_outline(),
    );
    ctx.set_focus_visual_policy(
        state
            .settings_state
            .appearance
            .outline_focus
            .effective_focus_visual_policy(),
    );
    sync_effective_backdrop_to_showcase(state, ctx);

    let scale = state.settings_state.display.clamped_ui_scale();
    state.custom_ui_scale = None;
    state.zoom_step = nearest_zoom_step(scale);
    let _ = ctx.set_ui_scale(scale);

    let parsed_locale = Locale::resolve_tag_or_system(&state.settings_state.language.locale_tag);
    state.apply_resolved_locale(parsed_locale);
    ctx.set_locale_enum(parsed_locale);
    let _ = ctx.set_date_time_format_settings(state.settings_state.language.date_time);

    apply_motion_to_context(&state.settings_state.motion, ctx);
    ctx.set_devtools_policy(state.settings_state.prompts_and_behavior.devtools_policy);
}

/// 将动效设置同步至运行时 [`AppContext::apply_motion_settings`]。
fn apply_motion_to_context(motion: &unbound_theme::MotionSettings, ctx: &mut AppContext) {
    ctx.apply_motion_settings(motion);
}

/// 将解码出的强类型 [`SettingsEvent`] 实时联动至 Showcase 自身状态与 [`AppContext`]。
pub fn apply_settings_event_to_showcase(
    state: &mut GalleryState,
    event: &SettingsEvent,
    ctx: &mut AppContext,
) {
    match event {
        SettingsEvent::ThemeChanged(_) => {
            sync_theme_from_preference(state);
            ctx.theme = state.settings_state.effective_theme_kind(state.system_dark);
            sync_effective_backdrop_to_showcase(state, ctx);
        }
        SettingsEvent::SurfaceStyleChanged(style) => {
            ctx.set_surface_style(*style);
        }
        SettingsEvent::CornerPresetChanged(_)
        | SettingsEvent::CornerRadiusScaleChanged(_)
        | SettingsEvent::CornerCustomNChanged(_) => {
            ctx.set_corner_settings(state.settings_state.appearance.corner);
        }
        SettingsEvent::TabWidthModeChanged(_)
        | SettingsEvent::TabFixedWidthChanged(_)
        | SettingsEvent::TabSizingChanged(_) => {
            ctx.set_tab_sizing(state.settings_state.appearance.tab_sizing);
        }
        SettingsEvent::OutlinePrimaryWidthChanged(_)
        | SettingsEvent::OutlineOutsetGapChanged(_)
        | SettingsEvent::FocusVisualPolicyChanged(_) => {
            ctx.set_outline_settings(
                state
                    .settings_state
                    .appearance
                    .outline_focus
                    .to_theme_outline(),
            );
            ctx.set_focus_visual_policy(
                state
                    .settings_state
                    .appearance
                    .outline_focus
                    .effective_focus_visual_policy(),
            );
        }
        SettingsEvent::AccentModeChanged(_) => {
            let accent = state
                .settings_state
                .resolve_accent_color(state.system_accent);
            state.backdrop_accent_tint = color_to_acrylic_tint_argb(accent);
        }
        SettingsEvent::BackdropChanged(_)
        | SettingsEvent::BackdropStrengthChanged(_)
        | SettingsEvent::BackgroundChanged(_) => {
            sync_effective_backdrop_to_showcase(state, ctx);
        }
        SettingsEvent::UiScaleChanged(_) => {
            let scale = state.settings_state.display.clamped_ui_scale();
            state.custom_ui_scale = Some(scale);
            state.zoom_step = nearest_zoom_step(scale);
            let _ = ctx.set_ui_scale(scale);
        }
        SettingsEvent::LocaleChanged(tag) => {
            let parsed = Locale::resolve_tag_or_system(tag);
            state.apply_resolved_locale(parsed);
            ctx.set_locale_enum(parsed);
        }
        SettingsEvent::DateTimeFormatChanged(dt) => {
            let _ = ctx.set_date_time_format_settings(*dt);
        }
        SettingsEvent::MotionChanged(motion) => {
            apply_motion_to_context(motion, ctx);
        }
        SettingsEvent::LoadingFeedbackChanged(loading_feedback) => {
            ctx.apply_loading_feedback_settings(loading_feedback);
        }
        SettingsEvent::DevToolsPolicyChanged(policy) => {
            ctx.set_devtools_policy(*policy);
        }
        SettingsEvent::ResetRequested(_) => {
            sync_all_settings_to_showcase(state, ctx);
        }
        SettingsEvent::ShowAccentOnTitleBarChanged(_)
        | SettingsEvent::FontChanged(_)
        | SettingsEvent::BrowsePictureRequested
        | SettingsEvent::BrowseSlideshowFolderRequested
        | SettingsEvent::UpdateSettingsChanged { .. }
        | SettingsEvent::UpdateReleaseNotesToggled(_)
        | SettingsEvent::UpdateManualDownloadToggled(_)
        | SettingsEvent::UpdateLocalPackageToggled(_)
        | SettingsEvent::UpdateLocalPackagePathChanged(_)
        | SettingsEvent::UpdateLocalPackageSha256Changed(_)
        | SettingsEvent::UpdateCheckRequested
        | SettingsEvent::UpdateDownloadRequested
        | SettingsEvent::UpdatePauseRequested
        | SettingsEvent::UpdateResumeRequested
        | SettingsEvent::UpdateCancelRequested
        | SettingsEvent::UpdateRestartNowRequested
        | SettingsEvent::UpdateCopyDownloadLinkRequested(_)
        | SettingsEvent::UpdateOpenDownloadLinkRequested(_)
        | SettingsEvent::UpdateBrowseLocalPackageRequested
        | SettingsEvent::UpdateInstallLocalPackageRequested { .. }
        | SettingsEvent::NetworkProfileModeChanged(_)
        | SettingsEvent::NetworkSettingsDraftChanged(_)
        | SettingsEvent::MirrorRuleReordered { .. }
        | SettingsEvent::MirrorRulesSortedByLatency
        | SettingsEvent::NetworkSaveRequested
        | SettingsEvent::NetworkDiscardDraftRequested
        | SettingsEvent::NetworkDetectSystemProxyRequested
        | SettingsEvent::NetworkTestConnectivityRequested
        | SettingsEvent::NetworkProbeMirrorsRequested
        | SettingsEvent::NetworkProbeSingleMirrorRequested(_)
        | SettingsEvent::NetworkImportProfileRequested
        | SettingsEvent::NetworkExportProfileRequested
        | SettingsEvent::NetworkImportRulesFromUrlRequested(_)
        | SettingsEvent::NetworkRestoreBuiltinMirrorsRequested
        | SettingsEvent::PromptDecisionChanged { .. }
        | SettingsEvent::PromptDecisionForgotten { .. }
        | SettingsEvent::PromptDecisionsCleared { .. }
        | SettingsEvent::WindowCloseBehaviorChanged(_)
        | SettingsEvent::DevToolsOpenRequested
        | SettingsEvent::BrowseVideoRequested
        | SettingsEvent::InstallArtifactRefresh
        | SettingsEvent::InstallArtifactSetEnabled { .. }
        | SettingsEvent::InstallArtifactRepair { .. }
        | SettingsEvent::InstallArtifactApplyBatch { .. }
        | SettingsEvent::InstallArtifactDiscardPending
        | SettingsEvent::ModuleNavigated { .. } => {}
        SettingsEvent::FramePacingChanged(_) => {
            ctx.set_frame_pacing_config(state.settings_state.display.sanitized_frame_pacing());
        }
    }
    state.bump();
}

/// 同步设置视图内的文本输入框（搜索框、Hex 颜色、网络代理与离线安装包路径/SHA-256）最新缓冲值。
pub fn sync_settings_text_inputs(ctx: &AppContext, state: &mut GalleryState) -> bool {
    let prev_query = state.settings_view_state.search_query.clone();
    let prev_hex = state.settings_view_state.hex_input.clone();
    let prev_proxy_host = state.settings_view_state.proxy_host_input.clone();
    let prev_proxy_port = state.settings_view_state.proxy_port_input.clone();
    let prev_proxy_bypass = state.settings_view_state.proxy_bypass_input.clone();
    let prev_local_path = state.settings_view_state.local_package_path_input.clone();
    let prev_local_sha = state.settings_view_state.local_package_sha256_input.clone();

    SettingsActionDecoder::sync_text_inputs(
        ctx,
        &mut state.settings_view_state,
        &state.settings_registry,
    );

    if state.settings_view_state.local_package_path_input != prev_local_path {
        state.settings_state.updates.local_package_path =
            state.settings_view_state.local_package_path_input.clone();
    }
    if state.settings_view_state.local_package_sha256_input != prev_local_sha {
        state.settings_state.updates.local_package_sha256 =
            state.settings_view_state.local_package_sha256_input.clone();
    }

    let changed = state.settings_view_state.search_query != prev_query
        || state.settings_view_state.hex_input != prev_hex
        || state.settings_view_state.proxy_host_input != prev_proxy_host
        || state.settings_view_state.proxy_port_input != prev_proxy_port
        || state.settings_view_state.proxy_bypass_input != prev_proxy_bypass
        || state.settings_view_state.local_package_path_input != prev_local_path
        || state.settings_view_state.local_package_sha256_input != prev_local_sha;
    if changed {
        state.bump();
    }
    changed
}

/// 设置页点击分发结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsClickOutcome {
    /// 目标节点不属于设置页控件。
    NotHandled,
    /// 设置页已消费并完成状态归约。
    Handled,
    /// 设置页已消费并需要桌面宿主执行平台边界动作（剪贴板、外部链接、文件框或退出交接）。
    HostAction(BridgeHostAction),
}

/// 处理设置页面内支持连续拖拽控件（滑块、色盘等）的实时预览分发。
///
/// 非拖拽型控件返回 [`SettingsClickOutcome::NotHandled`]，交由外层回退常规指针移动逻辑。
pub fn handle_settings_drag(
    node: u64,
    state: &mut GalleryState,
    ctx: &mut AppContext,
    updater: &mut ShowcaseUpdater,
    install_artifacts: &InstallArtifactsSettingsBridge,
) -> SettingsClickOutcome {
    if !SettingsActionDecoder::is_draggable_control_key(node) {
        return SettingsClickOutcome::NotHandled;
    }
    handle_settings_click(node, state, ctx, updater, install_artifacts)
}

/// 处理设置页面内控件的点击动作（含扩展行插槽、自定义模块、内置设置事件、安装产物与真实更新桥接）。
pub fn handle_settings_click(
    node: u64,
    state: &mut GalleryState,
    ctx: &mut AppContext,
    updater: &mut ShowcaseUpdater,
    install_artifacts: &InstallArtifactsSettingsBridge,
) -> SettingsClickOutcome {
    match node {
        ACTION_EXTRA_PIXEL_SNAP => {
            state.pixel_snap = !state.pixel_snap;
            state.bump();
            return SettingsClickOutcome::Handled;
        }
        ACTION_EXTRA_HUD_OVERLAY => {
            state.show_hud = !state.show_hud;
            state.bump();
            return SettingsClickOutcome::Handled;
        }
        ACTION_CUSTOM_TELEMETRY_OPT_IN => {
            state.custom_telemetry_opt_in = !state.custom_telemetry_opt_in;
            state.bump();
            return SettingsClickOutcome::Handled;
        }
        ACTION_CUSTOM_COMPACT_CARDS => {
            state.custom_compact_cards = !state.custom_compact_cards;
            state.bump();
            return SettingsClickOutcome::Handled;
        }
        _ => {}
    }

    // 先拉取最新滑块与文本输入瞬态缓冲，确保点击或拖拽滑块时解码读到当前帧数值。
    SettingsActionDecoder::sync_text_inputs(
        ctx,
        &mut state.settings_view_state,
        &state.settings_registry,
    );

    let decoded = if state.locale == Locale::EnUs {
        SettingsActionDecoder::decode(
            node,
            &state.settings_state,
            &mut state.settings_view_state,
            &state.settings_registry,
        )
    } else {
        SettingsActionDecoder::decode_with_locale(
            node,
            &state.settings_state,
            &mut state.settings_view_state,
            &state.settings_registry,
            state.locale,
        )
    };

    if let Some(event) = decoded {
        if install_artifacts.handle_event(&event, &mut state.settings_state)
            == InstallArtifactsBridgeOutcome::Handled
        {
            state.bump();
            return SettingsClickOutcome::Handled;
        }
        match updater.handle_settings_event(&event, &mut state.settings_state) {
            BridgeEventOutcome::Handled => {
                state.bump();
                return SettingsClickOutcome::Handled;
            }
            BridgeEventOutcome::HostAction(action) => {
                state.bump();
                return SettingsClickOutcome::HostAction(action);
            }
            BridgeEventOutcome::Ignored => {
                apply_event(&mut state.settings_state, &event);
                apply_settings_event_to_showcase(state, &event, ctx);
                return SettingsClickOutcome::Handled;
            }
        }
    }
    SettingsClickOutcome::NotHandled
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_icons::IconSource;
    use unbound_widgets::WidgetIcon;

    #[test]
    fn showcase_settings_l1_sidebar_uses_fluent_color_icons() {
        let registry = build_showcase_settings_registry();
        let modules = registry.modules();
        assert!(
            modules.len() >= 8,
            "expected 7 builtin modules + 1 showcase custom module"
        );
        for module in modules {
            assert!(
                matches!(module.icon, WidgetIcon::Source(IconSource::FluentColor(_))),
                "settings L1 sidebar module {:?} should use FluentColorIcon, got {:?}",
                module.id,
                module.icon
            );
        }
    }

    #[test]
    fn showcase_sync_effective_backdrop_suspends_on_custom_background_and_restores() {
        use unbound_theme::BackgroundMode;

        let mut state = GalleryState::default();
        state.system_transparency_enabled = true;
        state.settings_state.appearance.backdrop = BackdropPreferenceKind::Acrylic;
        state.settings_state.background.mode = BackgroundMode::FollowDesktop;

        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
        ctx.theme = ThemeKind::Dark;

        // 1. FollowDesktop 下正常启用后景。
        sync_effective_backdrop_to_showcase(&mut state, &mut ctx);
        assert_eq!(state.backdrop_selection.material, MaterialKind::Acrylic);
        assert_eq!(ctx.backdrop(), Some(WindowBackdropMaterial::Acrylic));

        // 2. 切换至全部 4 种自定义背景模式时，BackgroundChanged 必须挂起后景且保留持久化偏好。
        for mode in [
            BackgroundMode::Picture,
            BackgroundMode::SolidColor,
            BackgroundMode::Slideshow,
            BackgroundMode::Video,
        ] {
            let mut next_bg = state.settings_state.background.clone();
            next_bg.mode = mode;
            let ev = SettingsEvent::BackgroundChanged(next_bg);
            apply_event(&mut state.settings_state, &ev);
            apply_settings_event_to_showcase(&mut state, &ev, &mut ctx);

            assert_eq!(
                state.backdrop_selection.material,
                MaterialKind::None,
                "mode {mode:?} must suspend showcase backdrop material"
            );
            assert_eq!(
                ctx.backdrop(),
                Some(WindowBackdropMaterial::None),
                "mode {mode:?} must suspend AppContext window backdrop"
            );
            assert_eq!(
                state.settings_state.appearance.backdrop,
                BackdropPreferenceKind::Acrylic
            );
        }

        // 3. 切回 FollowDesktop 时无损恢复 Acrylic。
        let mut back_bg = state.settings_state.background.clone();
        back_bg.mode = BackgroundMode::FollowDesktop;
        let ev = SettingsEvent::BackgroundChanged(back_bg);
        apply_event(&mut state.settings_state, &ev);
        apply_settings_event_to_showcase(&mut state, &ev, &mut ctx);
        assert_eq!(state.backdrop_selection.material, MaterialKind::Acrylic);
        assert_eq!(ctx.backdrop(), Some(WindowBackdropMaterial::Acrylic));

        // 4. 高对比度或系统关闭透明时均挂起为 None。
        let (mat_hc, win_hc) = resolve_showcase_effective_backdrop(
            &state.settings_state,
            ThemeKind::HighContrast,
            true,
        );
        assert_eq!(mat_hc, MaterialKind::None);
        assert_eq!(win_hc, WindowBackdropMaterial::None);

        let (mat_off, win_off) =
            resolve_showcase_effective_backdrop(&state.settings_state, ThemeKind::Dark, false);
        assert_eq!(mat_off, MaterialKind::None);
        assert_eq!(win_off, WindowBackdropMaterial::None);
    }

    #[test]
    fn showcase_backdrop_strength_event_syncs_state_and_context() {
        let mut state = GalleryState::default();
        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
        ctx.theme = ThemeKind::Dark;

        let ev = SettingsEvent::BackdropStrengthChanged(0.42);
        apply_event(&mut state.settings_state, &ev);
        apply_settings_event_to_showcase(&mut state, &ev, &mut ctx);
        assert!((state.backdrop_strength - 0.42).abs() < 1e-6);
        assert!((ctx.backdrop_strength() - 0.42).abs() < 1e-6);

        // 非有限与越界值应经统一入口规范化。
        let nan_ev = SettingsEvent::BackdropStrengthChanged(f32::NAN);
        apply_event(&mut state.settings_state, &nan_ev);
        apply_settings_event_to_showcase(&mut state, &nan_ev, &mut ctx);
        assert!((state.backdrop_strength - 1.0).abs() < 1e-6);
        assert!((ctx.backdrop_strength() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn showcase_handle_settings_drag_routes_draggable_sliders_and_ignores_toggles() {
        let mut state = GalleryState::default();
        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
        let mut updater = ShowcaseUpdater::new_default();
        let install_artifacts = InstallArtifactsSettingsBridge::from_config(
            unbound_installer_bridge::InstallArtifactsConfig::new(),
        );

        // 非拖拽型开关不得在 Drag 事件中误触发状态翻转。
        let prev_pixel_snap = state.pixel_snap;
        assert_eq!(
            handle_settings_drag(
                ACTION_EXTRA_PIXEL_SNAP,
                &mut state,
                &mut ctx,
                &mut updater,
                &install_artifacts,
            ),
            SettingsClickOutcome::NotHandled
        );
        assert_eq!(state.pixel_snap, prev_pixel_snap);

        // 后景强度滑块拖拽经通用设置页分发更新状态与上下文。
        state.settings_view_state.backdrop_strength_input = 0.35;
        assert_eq!(
            handle_settings_drag(
                unbound_settings::SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY,
                &mut state,
                &mut ctx,
                &mut updater,
                &install_artifacts,
            ),
            SettingsClickOutcome::Handled
        );
        assert!((state.backdrop_strength - 0.35).abs() < 1e-6);
        assert!((ctx.backdrop_strength() - 0.35).abs() < 1e-6);

        // 圆角超椭圆指数滑块同样走统一拖拽通道。
        state.settings_view_state.corner_custom_n_input = 3.5;
        assert_eq!(
            handle_settings_drag(
                unbound_settings::SETTINGS_SLIDER_CORNER_N_KEY,
                &mut state,
                &mut ctx,
                &mut updater,
                &install_artifacts,
            ),
            SettingsClickOutcome::Handled
        );
        assert!((state.settings_state.appearance.corner.custom_n - 3.5).abs() < 1e-6);
    }

    #[test]
    fn showcase_settings_three_zone_sidebar_bilingual_and_custom_module_interaction() {
        use unbound_settings::SidebarEntry;

        let registry = build_showcase_settings_registry();

        // 1. 验证英文与中文下均投影为 Experience(4 项) -> Separator -> App(Header + Showcase Demo) -> Separator -> System(3 项)。
        for (locale, expected_header) in [
            (Locale::EnUs, "Showcase"),
            (Locale::ZhCn, "展厅扩展"), // lang-allow: bilingual ZhCn header assertion
        ] {
            let projection = registry.project_sidebar(locale);
            assert!(projection.footer_items.is_empty());
            assert_eq!(projection.entries.len(), 11);

            // 顶部 Experience 4 项。
            let exp_ids: Vec<_> = projection.entries[..4]
                .iter()
                .map(|entry| match entry {
                    SidebarEntry::Item { module_id, .. } => module_id.clone(),
                    other => panic!("expected Experience item, got {other:?}"),
                })
                .collect();
            assert_eq!(
                exp_ids,
                vec![
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Background),
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Display),
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Language),
                ]
            );

            // 自动分隔线 + App 分组头 + 自定义模块 + 自动分隔线。
            assert_eq!(projection.entries[4], SidebarEntry::Separator);
            assert_eq!(
                projection.entries[5],
                SidebarEntry::Header {
                    title: expected_header.to_owned(),
                }
            );
            assert!(matches!(
                &projection.entries[6],
                SidebarEntry::Item {
                    module_id: SettingsModuleId::Custom(id),
                    ..
                } if id == SHOWCASE_CUSTOM_MODULE_ID
            ));
            assert_eq!(projection.entries[7], SidebarEntry::Separator);

            // 末尾 System 3 项。
            let sys_ids: Vec<_> = projection.entries[8..11]
                .iter()
                .map(|entry| match entry {
                    SidebarEntry::Item { module_id, .. } => module_id.clone(),
                    other => panic!("expected System item, got {other:?}"),
                })
                .collect();
            assert_eq!(
                sys_ids,
                vec![
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Network),
                    SettingsModuleId::Builtin(BuiltinSettingsModule::PromptsAndBehavior),
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Updates),
                ]
            );
        }

        // 2. 验证语言切换与自定义模块交互行为一致。
        let mut state = GalleryState::default();
        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
        let mut updater = ShowcaseUpdater::new_default();
        let install_artifacts = InstallArtifactsSettingsBridge::from_config(
            unbound_installer_bridge::InstallArtifactsConfig::new(),
        );

        let zh_ev = SettingsEvent::LocaleChanged("zh-CN".to_owned());
        apply_event(&mut state.settings_state, &zh_ev);
        apply_settings_event_to_showcase(&mut state, &zh_ev, &mut ctx);
        assert_eq!(state.locale, Locale::ZhCn);

        let prev_telemetry = state.custom_telemetry_opt_in;
        assert_eq!(
            handle_settings_click(
                ACTION_CUSTOM_TELEMETRY_OPT_IN,
                &mut state,
                &mut ctx,
                &mut updater,
                &install_artifacts,
            ),
            SettingsClickOutcome::Handled
        );
        assert_eq!(state.custom_telemetry_opt_in, !prev_telemetry);

        let prev_compact = state.custom_compact_cards;
        assert_eq!(
            handle_settings_click(
                ACTION_CUSTOM_COMPACT_CARDS,
                &mut state,
                &mut ctx,
                &mut updater,
                &install_artifacts,
            ),
            SettingsClickOutcome::Handled
        );
        assert_eq!(state.custom_compact_cards, !prev_compact);
    }

    #[test]
    fn reset_appearance_and_global_syncs_outline_and_focus_policy_to_app_context() {
        use unbound_app::FocusVisualPolicy;
        use unbound_theme::OutlineMetrics;

        let mut state = GalleryState::default();
        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));

        // 1. 修改外框宽度、外扩贴合间距与焦点显示策略并同步至 AppContext。
        for ev in [
            SettingsEvent::OutlinePrimaryWidthChanged(3.5),
            SettingsEvent::OutlineOutsetGapChanged(2.5),
            SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
        ] {
            apply_event(&mut state.settings_state, &ev);
            apply_settings_event_to_showcase(&mut state, &ev, &mut ctx);
        }
        assert!((ctx.outline_metrics().selection_outline_width - 3.5).abs() < 1e-4);
        assert!((ctx.outline_metrics().outset_gap - 2.5).abs() < 1e-4);
        assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Always);

        // 2. 重置 Appearance 模块后，AppContext 内的外框度量与焦点策略必须同步清零回默认值。
        let reset_appearance =
            SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Appearance));
        apply_event(&mut state.settings_state, &reset_appearance);
        apply_settings_event_to_showcase(&mut state, &reset_appearance, &mut ctx);
        assert_eq!(ctx.outline_metrics(), OutlineMetrics::default());
        assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Auto);

        // 3. 再次修改后执行全局重置，同样必须同步回默认值。
        for ev in [
            SettingsEvent::OutlinePrimaryWidthChanged(1.25),
            SettingsEvent::OutlineOutsetGapChanged(1.5),
            SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
        ] {
            apply_event(&mut state.settings_state, &ev);
            apply_settings_event_to_showcase(&mut state, &ev, &mut ctx);
        }
        assert!((ctx.outline_metrics().selection_outline_width - 1.25).abs() < 1e-4);
        assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Always);

        let reset_all = SettingsEvent::ResetRequested(None);
        apply_event(&mut state.settings_state, &reset_all);
        apply_settings_event_to_showcase(&mut state, &reset_all, &mut ctx);
        assert_eq!(ctx.outline_metrics(), OutlineMetrics::default());
        assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Auto);
    }

    #[test]
    fn follow_system_locale_and_reset_preserve_auto_locale_tag() {
        let mut state = GalleryState::default();
        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));

        // 1. 先显式切到具体语种，确认 locale_tag 被同步为该语种。
        let zh_ev = SettingsEvent::LocaleChanged("zh-CN".to_owned());
        apply_event(&mut state.settings_state, &zh_ev);
        apply_settings_event_to_showcase(&mut state, &zh_ev, &mut ctx);
        assert_eq!(state.settings_state.language.locale_tag, "zh-CN");
        assert_eq!(state.locale, Locale::ZhCn);
        assert_eq!(ctx.locale(), Locale::ZhCn);

        // 2. 选择「跟随系统」（"auto"）后，运行时生效语种按系统解析，但设置态必须保留 "auto"。
        let auto_ev = SettingsEvent::LocaleChanged(unbound_app::AUTO_LOCALE_TAG.to_owned());
        apply_event(&mut state.settings_state, &auto_ev);
        apply_settings_event_to_showcase(&mut state, &auto_ev, &mut ctx);
        let expected_system = Locale::from_system();
        assert_eq!(
            state.settings_state.language.locale_tag,
            unbound_app::AUTO_LOCALE_TAG
        );
        assert_eq!(state.locale, expected_system);
        assert_eq!(ctx.locale(), expected_system);

        // 3. 切回非默认语种后执行全局重置，locale_tag 同样必须恢复并保持为 "auto"。
        let ja_ev = SettingsEvent::LocaleChanged("ja-JP".to_owned());
        apply_event(&mut state.settings_state, &ja_ev);
        apply_settings_event_to_showcase(&mut state, &ja_ev, &mut ctx);
        assert_eq!(state.settings_state.language.locale_tag, "ja-JP");

        let reset_all = SettingsEvent::ResetRequested(None);
        apply_event(&mut state.settings_state, &reset_all);
        apply_settings_event_to_showcase(&mut state, &reset_all, &mut ctx);
        assert_eq!(
            state.settings_state.language.locale_tag,
            unbound_app::AUTO_LOCALE_TAG
        );
        assert_eq!(state.locale, expected_system);
        assert_eq!(ctx.locale(), expected_system);
    }

    #[test]
    fn showcase_install_artifacts_hidden_by_default_and_activated_via_bridge() {
        use std::time::Duration;

        use crate::pages::components::install_artifacts_sandbox::{
            InstallArtifactsSandboxBackend, InstallArtifactsSandboxPreset,
        };
        use unbound_settings::{InstallArtifactStatus, SidebarEntry};

        // 1. 默认开发态/便携态：`Installation` 条件内置模块自动隐藏，不污染侧栏。
        let mut state = GalleryState::default();
        let default_proj = state
            .settings_registry
            .project_sidebar_for_state(Locale::EnUs, &state.settings_state);
        assert!(
            !default_proj.entries.iter().any(|entry| matches!(
                entry,
                SidebarEntry::Item {
                    module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Installation),
                    ..
                }
            )),
            "Installation module must stay hidden in dev/portable mode"
        );

        // 2. 注入模拟安装态桥接器后自动激活，并通过统一 handle_settings_click 闭环切换产物。
        let bridge =
            InstallArtifactsSandboxBackend::new(InstallArtifactsSandboxPreset::PerUser, false)
                .into_bridge();
        assert!(bridge.start_probe());
        assert!(bridge.wait_idle(Duration::from_secs(2)));
        bridge.sync(&mut state.settings_state);

        let installed_proj = state
            .settings_registry
            .project_sidebar_for_state(Locale::EnUs, &state.settings_state);
        assert!(
            installed_proj.entries.iter().any(|entry| matches!(
                entry,
                SidebarEntry::Item {
                    module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Installation),
                    ..
                }
            )),
            "Installation module must appear once runtime reports available artifacts"
        );

        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
        let mut updater = ShowcaseUpdater::new_default();
        let path_idx = state
            .settings_state
            .install_artifacts
            .artifacts
            .iter()
            .position(|a| a.id == "integration.path")
            .expect("integration.path artifact index");
        let toggle_key = unbound_settings::settings_install_artifact_toggle_key(path_idx);
        assert_eq!(
            handle_settings_click(toggle_key, &mut state, &mut ctx, &mut updater, &bridge),
            SettingsClickOutcome::Handled
        );
        assert!(bridge.wait_idle(Duration::from_secs(2)));
        bridge.sync(&mut state.settings_state);
        assert_eq!(
            state
                .settings_state
                .install_artifacts
                .find_artifact("integration.path")
                .map(|a| a.state),
            Some(InstallArtifactStatus::Present)
        );
    }
}
