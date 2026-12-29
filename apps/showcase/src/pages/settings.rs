use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::json;
use unbound_abi::{Align, Dim, Edges, Justify, Position, RawNodeDesc};
use unbound_app::settings::{SettingsIconSlot, SettingsPage};
use unbound_app::theme_editor_window::{ThemeEditorBridge, ThemeEditorHostEnv};
use unbound_app::{AppContext, Locale, ViewBuilder, mix_key};
use unbound_backdrop::MaterialKind;
use unbound_icons::FluentColorIcon;
use unbound_installer_bridge::{InstallArtifactsBridgeOutcome, InstallArtifactsSettingsBridge};
use unbound_math::{Color, Rect};
use unbound_platform::WindowBackdropMaterial;
use unbound_settings::{
    BackdropPreference, BuiltinSettingsModule, ControlSpec, ResetScope, SettingDefinition,
    SettingEffectLevel, SettingSurface, SettingValueType, SettingsActionDecoder, SettingsEvent,
    SettingsExtensionSlot, SettingsItemMeta, SettingsModuleDescriptor, SettingsModuleId,
    SettingsNavigationIntent, SettingsRegistry, SettingsRenderHooks, SettingsSidebarSurface,
    SettingsStore, SettingsStrings, SettingsSystemBuilder, SettingsViewBuilderExt,
    SettingsViewConfig, SettingsViewState, StandardDesktopCapabilities, ValueConstraint,
    render_settings_backup_and_reset_section_with_targets, store_backdrop_preference,
    store_background_settings, store_clamped_ui_scale, store_devtools_policy,
    store_effective_backdrop_strength, store_effective_theme_kind, store_resolve_accent_color,
    store_theme_preference, sync_declarative_controls_from_store, sync_declarative_inputs_to_store,
};
use unbound_settings_core::SelectOption;
use unbound_theme::{
    AccessibilityContext, CornerContext, CornerRole, ThemeKind, ThemePreference,
    ThemeResolveContext, ThemeSet, Token, typography,
};
use unbound_ui::settings::{
    InMemoryDiagnosticsBridge, InMemoryMcpSettingsBridge, InMemorySettingsPersistence,
    InMemoryShortcutsBridge, InMemorySystemIntegrationBridge, SettingsController,
    ThemePersistenceBridge, WriteUrgency,
};
use unbound_updater_ui::{BridgeEventOutcome, BridgeHostAction};
use unbound_widgets::{ButtonDesc, ButtonSize, ButtonVariant, SwitchDesc};

use crate::pages::{ExampleDef, PageInfo};
use crate::state::{GalleryState, ZOOM_STEPS};
use crate::updater::ShowcaseUpdater;

pub const SHOWCASE_CUSTOM_MODULE_ID: &str = "showcase_custom";
pub const SHOWCASE_SETTING_TELEMETRY_OPT_IN: &str = "showcase_custom.telemetry_opt_in";
pub const SHOWCASE_SETTING_CARD_DENSITY: &str = "showcase_custom.card_density";
pub const SHOWCASE_SETTING_WORKER_THREADS: &str = "showcase_custom.worker_threads";

pub const SHOWCASE_EXTERNAL_POPUP_SURFACE_ID: &str = "showcase.quick_inspector";
pub const SHOWCASE_SETTING_QUICK_INSPECTOR_OVERLAY: &str = "showcase_popup.quick_inspector_overlay";

const SETTINGS_VIEW_ROOT_KEY: u64 = 0x5348_5345_5454_0001;
const SETTINGS_VIEW_HOST_KEY: u64 = 0x5348_5345_5454_0002;

pub const ACTION_EXTRA_PIXEL_SNAP: u64 = 0x5348_5345_5454_1001;
pub const ACTION_EXTRA_HUD_OVERLAY: u64 = 0x5348_5345_5454_1002;
pub const ACTION_EXTERNAL_POPUP_CLOSE: u64 = 0x5348_5345_5454_3001;
pub const ACTION_EXTERNAL_POPUP_TOGGLE: u64 = 0x5348_5345_5454_3002;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalPopupDemoState {
    pub open: bool,
    pub surface_id: String,
    pub highlighted_item_id: String,
}

impl ExternalPopupDemoState {
    pub fn open_for(&mut self, surface_id: impl Into<String>, item_id: impl Into<String>) {
        self.open = true;
        self.surface_id = surface_id.into();
        self.highlighted_item_id = item_id.into();
    }

    pub fn close(&mut self) {
        self.open = false;
    }
}

pub const SETTINGS_INFO: PageInfo = PageInfo {
    title: "Settings",
    short: "Settings",
    description: "Unified declarative Windows 11 settings system backed by SettingsStore, SettingsController, four in-memory runtime bridges, SoftRestart workflow, and ExternalPopup search intents.",
    crates: &[
        "unbound-ui",
        "unbound-settings",
        "unbound-settings-core",
        "unbound-theme",
    ],
    keywords: "settings personalization theme accent backdrop background scale font language motion shortcuts diagnostics mcp storage workspace custom module declarative external popup",
};

pub const SETTINGS_EXAMPLES: &[ExampleDef] = &[];

#[must_use]
pub fn build_showcase_declarative_definitions() -> Vec<SettingDefinition> {
    vec![
        SettingDefinition::new(
            SHOWCASE_SETTING_TELEMETRY_OPT_IN,
            SHOWCASE_CUSTOM_MODULE_ID,
            SettingValueType::Bool,
            json!(true),
            crate::demo_i18n::demo_bilingual("Diagnostics telemetry opt-in", "诊断遥测采集开关"),
            ControlSpec::Toggle,
        )
        .with_description(crate::demo_i18n::demo_bilingual(
            "Collect local frame-time histograms for Showcase diagnostics.",
            "采集本地帧耗时直方图用于展厅性能诊断分析。",
        ))
        .with_search_aliases([
            crate::demo_i18n::demo_bilingual("telemetry", "遥测"),
            crate::demo_i18n::demo_bilingual("histogram", "直方图"),
        ]),
        SettingDefinition::new(
            SHOWCASE_SETTING_CARD_DENSITY,
            SHOWCASE_CUSTOM_MODULE_ID,
            SettingValueType::String,
            json!("comfortable"),
            crate::demo_i18n::demo_bilingual("Card layout density", "卡片布局密度"),
            ControlSpec::Select {
                options: vec![
                    SelectOption::new(
                        "comfortable",
                        crate::demo_i18n::demo_bilingual("Comfortable", "标准舒适"),
                    ),
                    SelectOption::new(
                        "compact",
                        crate::demo_i18n::demo_bilingual("Compact", "紧凑密集"),
                    ),
                    SelectOption::new(
                        "relaxed",
                        crate::demo_i18n::demo_bilingual("Relaxed", "宽松舒展"),
                    ),
                ],
            },
        )
        .with_description(crate::demo_i18n::demo_bilingual(
            "Select spacing density for Showcase gallery cards.",
            "为展厅示例卡片选择合适的排版与间距密度。",
        ))
        .with_constraint(ValueConstraint::EnumValues {
            allowed: vec![
                "comfortable".to_owned(),
                "compact".to_owned(),
                "relaxed".to_owned(),
            ],
        })
        .with_search_aliases([
            crate::demo_i18n::demo_bilingual("compact", "紧凑"),
            crate::demo_i18n::demo_bilingual("density", "密度"),
        ]),
        SettingDefinition::new(
            SHOWCASE_SETTING_WORKER_THREADS,
            SHOWCASE_CUSTOM_MODULE_ID,
            SettingValueType::Int,
            json!(4),
            crate::demo_i18n::demo_bilingual("Background worker threads", "后台工作线程数"),
            ControlSpec::Slider {
                min: 1.0,
                max: 16.0,
                step: 1.0,
                unit: Some("threads".to_owned()),
            },
        )
        .with_description(crate::demo_i18n::demo_bilingual(
            "Adjust sandbox worker thread pool size (demonstrates SoftRestart commit bar).",
            "调整沙箱后台线程池规模（用于演示 SoftRestart 三态提交栏）。",
        ))
        .with_constraint(ValueConstraint::IntRange {
            min: 1,
            max: 16,
            clamp: true,
        })
        .with_effect_level(SettingEffectLevel::SoftRestart)
        .with_search_aliases([
            crate::demo_i18n::demo_bilingual("threads", "线程"),
            crate::demo_i18n::demo_bilingual("soft restart", "软重启"),
        ]),
        SettingDefinition::new(
            SHOWCASE_SETTING_QUICK_INSPECTOR_OVERLAY,
            SHOWCASE_CUSTOM_MODULE_ID,
            SettingValueType::Bool,
            json!(false),
            crate::demo_i18n::demo_bilingual("Quick Inspector floating overlay", "快速检视浮动面板"),
            ControlSpec::Toggle,
        )
        .with_description(crate::demo_i18n::demo_bilingual(
            "Lives in an external popup surface; searching opens and highlights the Quick Inspector overlay.",
            "归属外部独立浮层表面；在全局设置搜索中命中后会发射 OpenExternalPopup 意图并高亮弹出该演示浮层。",
        ))
        .with_surface(SettingSurface::external_popup(
            SHOWCASE_EXTERNAL_POPUP_SURFACE_ID,
            crate::demo_i18n::demo_bilingual("Quick Inspector Popup", "快速检视浮层"),
        ))
        .with_reset_scope(ResetScope::ItemAndDomainAndAll)
        .with_search_aliases([
            crate::demo_i18n::demo_bilingual("quick inspector", "快速检视"),
            crate::demo_i18n::demo_bilingual("external popup", "外部弹窗"),
        ]),
    ]
}

#[must_use]
pub fn build_showcase_settings_registry() -> SettingsRegistry {
    let mut capabilities = StandardDesktopCapabilities::all();
    capabilities.input_and_search = false;
    let mut registry = SettingsRegistry::with_standard_desktop_preset(&capabilities);

    registry.register_extra_items(
        BuiltinSettingsModule::Appearance,
        vec![
            SettingsItemMeta {
                item_id: "appearance.showcase_pixel_snap".to_owned(),
                module_id: SettingsModuleId::Builtin(BuiltinSettingsModule::Appearance),
                subpage_id: None,
                title: crate::demo_i18n::demo_bilingual(
                    "Pixel Snap alignment",
                    "像素网格对齐（Pixel Snap）",
                ),
                description: crate::demo_i18n::demo_bilingual(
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
                title: crate::demo_i18n::demo_bilingual(
                    "Live FPS HUD overlay",
                    "实时帧率 HUD 浮窗",
                ),
                description: crate::demo_i18n::demo_bilingual(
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

    let custom_module_id = SettingsModuleId::Custom(SHOWCASE_CUSTOM_MODULE_ID.to_owned());
    registry.register_module(SettingsModuleDescriptor::new(
        custom_module_id,
        crate::demo_i18n::demo_bilingual("Showcase Demo", "展厅自定义模块"),
        crate::demo_i18n::demo_bilingual(
            "Declarative custom module auto-rendered from SettingDefinition with zero manual glue.",
            "基于 SettingDefinition 自动渲染与 revision 双向同步的声明式自定义模块（零手写胶水）。",
        ),
        FluentColorIcon::Apps,
    ));

    registry
}

#[must_use]
pub fn build_showcase_settings_controller() -> SettingsController {
    let mut builder = SettingsSystemBuilder::new()
        .with_registry(build_showcase_settings_registry())
        .with_initial_module(SettingsModuleId::Custom(
            unbound_settings::STANDARD_GENERAL_MODULE_ID.to_owned(),
        ));
    for def in build_showcase_declarative_definitions() {
        builder = builder.register_definition(def);
    }
    let (store, registry, view_state) = builder.build().into_parts();

    let mut controller =
        SettingsController::new(store, Arc::new(InMemorySettingsPersistence::new()));
    *controller.registry_mut() = registry;
    *controller.view_state_mut() = view_state;

    controller
        .with_shortcuts_bridge(Arc::new(InMemoryShortcutsBridge::new()))
        .with_diagnostics_bridge(Arc::new(InMemoryDiagnosticsBridge::new()))
        .with_mcp_bridge(Arc::new(InMemoryMcpSettingsBridge::new()))
        .with_system_integration_bridge(Arc::new(InMemorySystemIntegrationBridge::new()))
}

struct ShowcaseSettingsHooks {
    locale: Locale,
    pixel_snap: bool,
    show_hud: bool,
    external_popup: ExternalPopupDemoState,
}

impl ShowcaseSettingsHooks {
    fn render_switch_card(
        view: &mut ViewBuilder<'_>,
        card_key: u64,
        switch_key: u64,
        title: &str,
        description: &str,
        checked: bool,
    ) {
        let mut card = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(Align::Center)
            .justify(Justify::SpaceBetween)
            .padding(Edges::ltrb(16.0, 12.0, 16.0, 12.0))
            .gap(16.0)
            .fill(u32::from(Token::CARD_BG.raw()))
            .border(u32::from(Token::CARD_BORDER.raw()), 1.0)
            .radius(CornerRole::Card.base_radius());
        card.min_height = Dim::px(typography::geometry::SETTINGS_CARD_MIN_HEIGHT);
        card.flex_shrink = 0.0;
        card.min_width = Dim::px(0.0);

        view.container(card_key, card, |row| {
            let mut text_col = RawNodeDesc::container().column().gap(2.0);
            text_col.flex_grow = 1.0;
            text_col.min_width = Dim::px(0.0);
            row.container(mix_key(card_key, 0x01), text_col, |col| {
                col.text_primary(
                    mix_key(card_key, 0x02),
                    title,
                    typography::font_size::BODY,
                    typography::weight::REGULAR,
                );
                col.text_muted(
                    mix_key(card_key, 0x03),
                    description,
                    typography::font_size::CAPTION,
                );
            });
            row.switch(
                switch_key,
                SwitchDesc::new(Rect::ZERO, "")
                    .with_on(checked)
                    .with_accessible_name(title),
            );
        });
    }
}

impl SettingsRenderHooks for ShowcaseSettingsHooks {
    fn render_slot(
        &mut self,
        page: &mut SettingsPage<'_, '_>,
        slot: SettingsExtensionSlot<'_>,
        store: &SettingsStore,
    ) {
        if slot == SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Storage) {
            let strings = SettingsStrings::for_locale(self.locale);
            render_settings_backup_and_reset_section_with_targets(
                page,
                mix_key(SETTINGS_VIEW_ROOT_KEY, 0x570a_bace),
                store,
                &strings,
                true,
            );
            return;
        }
        if slot == SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Diagnostics) {
            let is_zh = self.locale.is_zh();
            page.section(
                mix_key(SETTINGS_VIEW_ROOT_KEY, 0xd1a6_0001),
                if is_zh {
                    "宿主诊断扩展"
                } else {
                    "Host diagnostics extensions"
                },
                |sec| {
                    sec.toggle_card(
                        mix_key(SETTINGS_VIEW_ROOT_KEY, 0xd1a6_0002),
                        SettingsIconSlot::ExplicitlyIconless,
                        if is_zh {
                            "Showcase 诊断工具与版本摘要"
                        } else {
                            "Showcase diagnostics tools & about summary"
                        },
                        if is_zh {
                            "通过 ModuleFooterSections(Diagnostics) 扩展槽挂载宿主专属诊断入口与运行时摘要。"
                        } else {
                            "Mounted via ModuleFooterSections(Diagnostics) for host-specific diagnostic tools and runtime summary."
                        },
                        |right, _| {
                            right.unscoped(|ui| {
                                ui.text_muted(
                                    mix_key(SETTINGS_VIEW_ROOT_KEY, 0xd1a6_0003),
                                    if is_zh {
                                        "独立诊断页"
                                    } else {
                                        "Dedicated page"
                                    },
                                    typography::font_size::CAPTION,
                                );
                            });
                        },
                    );
                },
            );
            return;
        }
        if slot != SettingsExtensionSlot::ModuleFooterSections(BuiltinSettingsModule::Appearance) {
            return;
        }
        let is_zh = self.locale.is_zh();
        let section_title = if is_zh {
            "展厅渲染扩展"
        } else {
            "Showcase rendering extensions"
        };
        let pixel_snap = self.pixel_snap;
        let show_hud = self.show_hud;
        page.section(
            mix_key(ACTION_EXTRA_PIXEL_SNAP, 0x10),
            section_title,
            |sec| {
                sec.toggle_card(
                    mix_key(ACTION_EXTRA_PIXEL_SNAP, 0x20),
                    SettingsIconSlot::ExplicitlyIconless,
                    if is_zh {
                        "像素网格对齐（Pixel Snap）"
                    } else {
                        "Pixel Snap alignment"
                    },
                    if is_zh {
                        "将布局边界贴合物理像素网格，保持边缘锐利清晰。"
                    } else {
                        "Snap layout geometry to physical device pixels for crisp edges."
                    },
                    |right, _| {
                        right.unscoped(|ui| {
                            ui.switch(
                                ACTION_EXTRA_PIXEL_SNAP,
                                SwitchDesc::new(Rect::ZERO, "").with_on(pixel_snap),
                            );
                        });
                    },
                );
                sec.toggle_card(
                    mix_key(ACTION_EXTRA_HUD_OVERLAY, 0x20),
                    SettingsIconSlot::ExplicitlyIconless,
                    if is_zh {
                        "实时帧率 HUD 浮窗"
                    } else {
                        "Live FPS HUD overlay"
                    },
                    if is_zh {
                        "在窗口右上角叠加显示实时帧率、图元数与帧耗时面板。"
                    } else {
                        "Show floating frame-rate and primitive count telemetry overlay."
                    },
                    |right, _| {
                        right.unscoped(|ui| {
                            ui.switch(
                                ACTION_EXTRA_HUD_OVERLAY,
                                SwitchDesc::new(Rect::ZERO, "").with_on(show_hud),
                            );
                        });
                    },
                );
            },
        );
    }

    fn render_overlays(
        &mut self,
        view: &mut ViewBuilder<'_>,
        store: &SettingsStore,
        _view_state: &SettingsViewState,
    ) {
        if !self.external_popup.open {
            return;
        }
        let is_zh = self.locale.is_zh();
        let overlay_enabled = store
            .get_value(SHOWCASE_SETTING_QUICK_INSPECTOR_OVERLAY)
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let mut popup = RawNodeDesc::container()
            .column()
            .width(Dim::px(380.0))
            .padding(Edges::ltrb(16.0, 14.0, 16.0, 14.0))
            .gap(10.0)
            .fill(u32::from(Token::CARD_BG.raw()))
            .border(u32::from(Token::ACCENT.raw()), 1.5)
            .radius(CornerRole::Overlay.base_radius());
        popup.position = Position::Absolute as u8;
        popup.inset = Edges {
            left: 0.0,
            top: 20.0,
            right: 24.0,
            bottom: 0.0,
        };

        let popup_key = mix_key(ACTION_EXTERNAL_POPUP_CLOSE, 0x9001);
        view.container(popup_key, popup, |card| {
            let header_row = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .align(Align::Center)
                .justify(Justify::SpaceBetween)
                .gap(8.0);
            card.container(mix_key(popup_key, 0x01), header_row, |hdr| {
                hdr.text_primary(
                    mix_key(popup_key, 0x02),
                    if is_zh {
                        "外部弹窗表面演示 · Quick Inspector"
                    } else {
                        "External Popup Surface · Quick Inspector"
                    },
                    typography::font_size::BODY_STRONG,
                    typography::weight::SEMIBOLD,
                );
                hdr.button(
                    ACTION_EXTERNAL_POPUP_CLOSE,
                    ButtonDesc::label(if is_zh { "关闭" } else { "Close" })
                        .variant(ButtonVariant::Subtle)
                        .size(ButtonSize::Sm),
                );
            });

            card.text_muted(
                mix_key(popup_key, 0x03),
                format!(
                    "surface_id: {} · item_id: {}",
                    self.external_popup.surface_id, self.external_popup.highlighted_item_id
                ),
                typography::font_size::CAPTION,
            );

            Self::render_switch_card(
                card,
                mix_key(popup_key, 0x04),
                ACTION_EXTERNAL_POPUP_TOGGLE,
                if is_zh {
                    "快速检视浮动面板"
                } else {
                    "Quick Inspector floating overlay"
                },
                if is_zh {
                    "由全局搜索 OpenExternalPopup 意图拉起并高亮定位，修改直接写入 SettingsStore。"
                } else {
                    "Opened via OpenExternalPopup search intent; toggling writes directly to SettingsStore."
                },
                overlay_enabled,
            );
        });
    }
}

pub fn render_settings_page(
    view: &mut ViewBuilder<'_>,
    content_rect: Rect,
    state: &mut GalleryState,
) {
    let backdrop_pref =
        unbound_settings::store_backdrop_preference(state.settings_controller.store());
    let bg_settings =
        unbound_settings::store_background_settings(state.settings_controller.store());
    let effective_theme = unbound_settings::store_effective_theme_kind(
        state.settings_controller.store(),
        state.system_dark,
    );
    let degradation = unbound_app::derive_backdrop_degradation_reason(
        backdrop_pref,
        &bg_settings,
        effective_theme,
        state.system_transparency_enabled,
        state.premultiplied_alpha_supported,
        &state.backdrop_plan,
    );
    let config = SettingsViewConfig::new(state.locale)
        .with_sidebar(true)
        .with_sidebar_surface(SettingsSidebarSurface::NavBg)
        .with_system_dark(state.system_dark)
        .with_system_accent(state.system_accent)
        .with_system_transparency(state.system_transparency_enabled)
        .with_backdrop_degradation_reason(degradation);

    let mut hooks = ShowcaseSettingsHooks {
        locale: state.locale,
        pixel_snap: state.pixel_snap,
        show_hud: state.show_hud,
        external_popup: state.external_popup_demo.clone(),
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

    let (store, view_state, registry) = state.settings_controller.parts_mut();
    view.container(SETTINGS_VIEW_HOST_KEY, host_desc, |host| {
        let _ = host.settings_system(
            SETTINGS_VIEW_ROOT_KEY,
            &config,
            store,
            view_state,
            registry,
            &mut hooks,
        );
    });
}

#[must_use]
pub fn default_showcase_floating_theme_path() -> PathBuf {
    if let Some(explicit) = std::env::var_os("UNBOUND_SHOWCASE_FLOATING_THEME_PATH") {
        let path = PathBuf::from(explicit);
        if !path.as_os_str().is_empty() {
            return path;
        }
    }
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("unbound-showcase").join("floating_theme.json")
}

#[must_use]
pub fn init_showcase_floating_theme(
    controller: &mut SettingsController,
    path: PathBuf,
    host_title: impl Into<String>,
    initial_theme: ThemeKind,
    transparency_enabled: bool,
) -> ThemeEditorBridge {
    let persistence = Arc::new(Mutex::new(ThemePersistenceBridge::with_default_debounce(
        path,
    )));
    controller.set_theme_persistence(Some(persistence));
    let resolve_ctx = ThemeResolveContext::new(
        AccessibilityContext::new(initial_theme, transparency_enabled),
        CornerContext::default(),
        1.0,
    );
    let _ = controller.load_theme_from_persistence(&ThemeSet::default_set(), resolve_ctx);
    let bridge = ThemeEditorBridge::new(
        controller.committed_floating_theme().clone(),
        ThemeEditorHostEnv {
            host_theme: initial_theme,
            a11y: AccessibilityContext::new(initial_theme, transparency_enabled),
            host_title: host_title.into(),
            ..ThemeEditorHostEnv::default()
        },
    );
    controller.set_theme_editor_bridge(Some(bridge.clone()));
    bridge
}

pub fn sync_showcase_floating_theme(state: &mut GalleryState, ctx: &mut AppContext) -> bool {
    let synced = state.settings_controller.sync_theme_editor_bridge(ctx);
    if synced {
        state.bump();
    }
    synced
}

pub fn sync_theme_from_preference(state: &mut GalleryState) {
    state.theme = store_effective_theme_kind(state.settings_controller.store(), state.system_dark);
}

fn color_to_acrylic_tint_argb(color: Color) -> u32 {
    let r = (unbound_math::color::linear_to_srgb(color.r.clamp(0.0, 1.0)) * 255.0).round() as u32;
    let g = (unbound_math::color::linear_to_srgb(color.g.clamp(0.0, 1.0)) * 255.0).round() as u32;
    let b = (unbound_math::color::linear_to_srgb(color.b.clamp(0.0, 1.0)) * 255.0).round() as u32;
    (0xCCu32 << 24) | ((r & 0xFF) << 16) | ((g & 0xFF) << 8) | (b & 0xFF)
}

#[must_use]
pub fn nearest_zoom_step(scale: f32) -> usize {
    ZOOM_STEPS
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            (*a - scale)
                .abs()
                .partial_cmp(&(*b - scale).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map_or(0, |(idx, _)| idx)
}

#[must_use]
pub const fn map_backdrop_material(kind: BackdropPreference) -> MaterialKind {
    match kind {
        BackdropPreference::None | BackdropPreference::Transparent => MaterialKind::None,
        BackdropPreference::Mica => MaterialKind::Mica,
        BackdropPreference::Tabbed => MaterialKind::MicaAlt,
        BackdropPreference::Acrylic => MaterialKind::Acrylic,
        BackdropPreference::System => MaterialKind::FollowSystem,
    }
}

#[must_use]
pub fn resolve_showcase_effective_backdrop(
    store: &SettingsStore,
    resolved_theme: ThemeKind,
    system_transparency_enabled: bool,
) -> (MaterialKind, WindowBackdropMaterial) {
    let preferred = store_backdrop_preference(store);
    let bg = store_background_settings(store);
    let effective = unbound_theme::resolve_effective_backdrop_preference_layered(
        bg.mode,
        bg.clamped_opacity(),
        preferred,
        resolved_theme,
        system_transparency_enabled,
    );
    (
        map_backdrop_material(effective),
        match effective {
            BackdropPreference::None => WindowBackdropMaterial::None,
            BackdropPreference::Mica => WindowBackdropMaterial::Mica,
            BackdropPreference::Tabbed => WindowBackdropMaterial::Tabbed,
            BackdropPreference::Acrylic => WindowBackdropMaterial::Acrylic,
            BackdropPreference::System => WindowBackdropMaterial::System,
            BackdropPreference::Transparent => WindowBackdropMaterial::Transparent,
        },
    )
}

pub fn sync_effective_backdrop_to_showcase(state: &mut GalleryState, ctx: &mut AppContext) {
    let resolved_theme =
        store_effective_theme_kind(state.settings_controller.store(), state.system_dark);
    let (material, window_backdrop) = resolve_showcase_effective_backdrop(
        state.settings_controller.store(),
        resolved_theme,
        state.system_transparency_enabled,
    );
    let strength = store_effective_backdrop_strength(state.settings_controller.store());
    state.backdrop_selection.material = material;
    state.set_backdrop_strength(strength);
    ctx.set_backdrop(Some(window_backdrop));
    ctx.set_backdrop_strength(strength);
    ctx.set_background_settings(store_background_settings(state.settings_controller.store()));
    ctx.set_transparency_enabled(state.system_transparency_enabled);
}

pub fn sync_showcase_shell_from_store(state: &mut GalleryState, ctx: &mut AppContext) {
    state
        .settings_controller
        .apply_to_context(ctx, state.system_dark, state.system_accent);

    let store = state.settings_controller.store();
    let resolved_theme = store_effective_theme_kind(store, state.system_dark);
    state.theme = resolved_theme;
    ctx.theme = resolved_theme;

    let accent = store_resolve_accent_color(store, state.system_accent);
    state.backdrop_accent_tint = color_to_acrylic_tint_argb(accent);

    let ui_scale = store_clamped_ui_scale(store);
    let applied_scale = ctx.set_ui_scale(ui_scale);
    state.custom_ui_scale = Some(applied_scale);
    state.zoom_step = nearest_zoom_step(applied_scale);

    let locale_tag = store.builtin().language.locale.clone();
    let devtools_policy = store_devtools_policy(store);
    let resolved_locale = Locale::resolve_tag_or_system(&locale_tag);
    if state.locale != resolved_locale {
        state.apply_resolved_locale(resolved_locale);
    }
    ctx.set_locale_enum(resolved_locale);

    ctx.set_devtools_policy(devtools_policy);
    if devtools_policy == unbound_settings::DevToolsPolicy::Disabled {
        state.show_devtools = false;
    }

    {
        let (store, view_state, _) = state.settings_controller.parts_mut();
        let _ = sync_declarative_controls_from_store(ctx, store, view_state);
    }

    sync_effective_backdrop_to_showcase(state, ctx);
}

pub fn apply_settings_event_to_showcase(
    state: &mut GalleryState,
    event: &SettingsEvent,
    ctx: &mut AppContext,
) {
    state
        .settings_controller
        .handle_settings_event(event, WriteUrgency::Discrete);
    {
        let (store, view_state, _) = state.settings_controller.parts_mut();
        let _ = unbound_ui::reset::handle_settings_reset_event(
            &mut state.reset_bridge,
            event,
            store,
            view_state,
        );
    }

    if let Some(SettingsNavigationIntent::OpenExternalPopup {
        surface_id,
        item_id,
    }) = state
        .settings_controller
        .view_state_mut()
        .take_pending_navigation_intent()
    {
        state.external_popup_demo.open_for(surface_id, item_id);
    }

    match event {
        SettingsEvent::FramePacingChanged(_) => {
            ctx.set_frame_pacing_config(unbound_settings::store_frame_pacing_config(
                state.settings_controller.store(),
            ));
        }
        SettingsEvent::SoftRestartRequested => {
            state
                .settings_controller
                .view_state_mut()
                .soft_restart_applied_summary = Some(if state.locale.is_zh() {
                "已热应用暂存更改并完成沙箱软重启回执。".to_owned()
            } else {
                "Staged changes applied and sandbox soft restart completed.".to_owned()
            });
            state
                .settings_controller
                .handle_settings_event(&SettingsEvent::SoftRestartApplied, WriteUrgency::Discrete);
        }
        SettingsEvent::DevToolsOpenRequested => {
            if store_devtools_policy(state.settings_controller.store())
                != unbound_settings::DevToolsPolicy::Disabled
            {
                state.show_devtools = true;
            }
        }
        SettingsEvent::DevToolsPolicyChanged(policy) => {
            ctx.set_devtools_policy(*policy);
            if *policy == unbound_settings::DevToolsPolicy::Disabled {
                state.show_devtools = false;
            }
        }
        _ => {}
    }

    sync_showcase_shell_from_store(state, ctx);
    state.bump();
}

pub fn sync_settings_text_inputs(ctx: &AppContext, state: &mut GalleryState) -> bool {
    let prev_query = state.settings_controller.view_state().search_query.clone();
    let prev_hex = state.settings_controller.view_state().hex_input.clone();
    let prev_proxy_host = state
        .settings_controller
        .view_state()
        .proxy_host_input
        .clone();
    let prev_proxy_port = state
        .settings_controller
        .view_state()
        .proxy_port_input
        .clone();
    let prev_proxy_bypass = state
        .settings_controller
        .view_state()
        .proxy_bypass_input
        .clone();
    let prev_local_path = state
        .settings_controller
        .view_state()
        .local_package_path_input
        .clone();
    let prev_local_sha = state
        .settings_controller
        .view_state()
        .local_package_sha256_input
        .clone();

    let config = SettingsViewConfig::new(state.locale)
        .with_sidebar(true)
        .with_system_dark(state.system_dark)
        .with_system_accent(state.system_accent)
        .with_system_transparency(state.system_transparency_enabled);
    let declarative_events = {
        let (store, view_state, registry) = state.settings_controller.parts_mut();
        SettingsActionDecoder::sync_text_inputs(ctx, view_state, registry, &config);
        if view_state.local_package_path_input != prev_local_path {
            view_state.updates_runtime.local_package_path =
                view_state.local_package_path_input.clone();
        }
        if view_state.local_package_sha256_input != prev_local_sha {
            view_state.updates_runtime.local_package_sha256 =
                view_state.local_package_sha256_input.clone();
        }
        sync_declarative_inputs_to_store(ctx, store, view_state)
    };

    if !declarative_events.is_empty() {
        let _ = state
            .settings_controller
            .schedule_save_if_dirty(WriteUrgency::Continuous);
    }

    let vs = state.settings_controller.view_state();
    let changed = !declarative_events.is_empty()
        || vs.search_query != prev_query
        || vs.hex_input != prev_hex
        || vs.proxy_host_input != prev_proxy_host
        || vs.proxy_port_input != prev_proxy_port
        || vs.proxy_bypass_input != prev_proxy_bypass
        || vs.local_package_path_input != prev_local_path
        || vs.local_package_sha256_input != prev_local_sha;
    if changed {
        state.bump();
    }
    changed
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsClickOutcome {
    NotHandled,
    Handled,
    HostAction(BridgeHostAction),
}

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
        ACTION_EXTERNAL_POPUP_CLOSE => {
            state.external_popup_demo.close();
            state.bump();
            return SettingsClickOutcome::Handled;
        }
        ACTION_EXTERNAL_POPUP_TOGGLE => {
            let current = state
                .settings_controller
                .store()
                .get_value(SHOWCASE_SETTING_QUICK_INSPECTOR_OVERLAY)
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let _ = state.settings_controller.set_value(
                SHOWCASE_SETTING_QUICK_INSPECTOR_OVERLAY,
                json!(!current),
                WriteUrgency::Discrete,
            );
            state.bump();
            return SettingsClickOutcome::Handled;
        }
        _ => {}
    }

    let prev_view_state = state.settings_controller.view_state().clone();
    let Some(event) = state.settings_controller.decode_and_handle_action(
        node,
        ctx,
        state.system_dark,
        state.system_accent,
    ) else {
        if *state.settings_controller.view_state() != prev_view_state {
            if let Some(SettingsNavigationIntent::OpenExternalPopup {
                surface_id,
                item_id,
            }) = state
                .settings_controller
                .view_state_mut()
                .take_pending_navigation_intent()
            {
                state.external_popup_demo.open_for(surface_id, item_id);
            }
            state.bump();
            return SettingsClickOutcome::Handled;
        }
        return SettingsClickOutcome::NotHandled;
    };

    if let Some(SettingsNavigationIntent::OpenExternalPopup {
        surface_id,
        item_id,
    }) = state
        .settings_controller
        .view_state_mut()
        .take_pending_navigation_intent()
    {
        state.external_popup_demo.open_for(surface_id, item_id);
    }

    {
        let (store, view_state, _) = state.settings_controller.parts_mut();
        if unbound_ui::reset::handle_settings_reset_event(
            &mut state.reset_bridge,
            &event,
            store,
            view_state,
        ) {
            sync_showcase_shell_from_store(state, ctx);
            state.bump();
            return SettingsClickOutcome::Handled;
        }
    }

    let install_outcome = {
        let (_, view_state, _) = state.settings_controller.parts_mut();
        install_artifacts.handle_event(&event, view_state)
    };
    if matches!(install_outcome, InstallArtifactsBridgeOutcome::Handled) {
        state.bump();
        return SettingsClickOutcome::Handled;
    }

    let updater_outcome = {
        let (store, view_state, _) = state.settings_controller.parts_mut();
        updater.handle_settings_event(&event, store, view_state)
    };
    match updater_outcome {
        BridgeEventOutcome::Handled => {
            sync_showcase_shell_from_store(state, ctx);
            state.bump();
            SettingsClickOutcome::Handled
        }
        BridgeEventOutcome::HostAction(action) => {
            sync_showcase_shell_from_store(state, ctx);
            state.bump();
            SettingsClickOutcome::HostAction(action)
        }
        BridgeEventOutcome::Ignored => {
            match &event {
                SettingsEvent::FramePacingChanged(_) => {
                    ctx.set_frame_pacing_config(unbound_settings::store_frame_pacing_config(
                        state.settings_controller.store(),
                    ));
                }
                SettingsEvent::SoftRestartRequested => {
                    state.settings_controller.handle_settings_event(
                        &SettingsEvent::SoftRestartApplied,
                        WriteUrgency::Discrete,
                    );
                }
                SettingsEvent::DevToolsOpenRequested
                    if store_devtools_policy(state.settings_controller.store())
                        != unbound_settings::DevToolsPolicy::Disabled =>
                {
                    state.show_devtools = true;
                }
                _ => {}
            }
            sync_showcase_shell_from_store(state, ctx);
            state.bump();
            SettingsClickOutcome::Handled
        }
    }
}

pub fn set_showcase_theme_preference(state: &mut GalleryState, preference: ThemePreference) {
    state.settings_controller.handle_settings_event(
        &SettingsEvent::ThemeChanged(preference),
        WriteUrgency::Discrete,
    );
    sync_theme_from_preference(state);
}

#[must_use]
pub fn current_theme_preference(state: &GalleryState) -> ThemePreference {
    store_theme_preference(state.settings_controller.store())
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_settings::STANDARD_GENERAL_MODULE_ID;

    #[test]
    fn showcase_settings_registry_exposes_all_builtin_and_custom_modules() {
        let controller = build_showcase_settings_controller();
        let registry = controller.registry();
        assert!(registry.is_standard_desktop_preset());
        assert_eq!(registry.modules().len(), 13);
        assert_eq!(
            controller.view_state().active_module,
            SettingsModuleId::Custom(STANDARD_GENERAL_MODULE_ID.to_owned())
        );
        assert_eq!(
            registry.reset_cleanup_host_module(),
            Some(SettingsModuleId::Builtin(BuiltinSettingsModule::Storage))
        );
        assert!(
            registry
                .find_module(&SettingsModuleId::Custom(
                    SHOWCASE_CUSTOM_MODULE_ID.to_owned()
                ))
                .is_some()
        );
        for module in registry.modules() {
            assert!(
                matches!(
                    module.icon,
                    unbound_widgets::WidgetIcon::Source(unbound_widgets::IconSource::FluentColor(
                        _
                    ))
                ),
                "settings module {:?} must use color icon in L1 sidebar, got {:?}",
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
        state.settings_controller.handle_settings_event(
            &SettingsEvent::BackdropChanged(BackdropPreference::Acrylic),
            WriteUrgency::Discrete,
        );
        let mut init_bg = store_background_settings(state.settings_controller.store());
        init_bg.mode = BackgroundMode::None;
        state.settings_controller.handle_settings_event(
            &SettingsEvent::BackgroundChanged(init_bg),
            WriteUrgency::Discrete,
        );

        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
        ctx.theme = ThemeKind::Dark;

        sync_effective_backdrop_to_showcase(&mut state, &mut ctx);
        assert_eq!(state.backdrop_selection.material, MaterialKind::Acrylic);
        assert_eq!(ctx.backdrop(), Some(WindowBackdropMaterial::Acrylic));

        for mode in [
            BackgroundMode::Picture,
            BackgroundMode::SolidColor,
            BackgroundMode::Slideshow,
            BackgroundMode::Video,
        ] {
            let mut next_bg = store_background_settings(state.settings_controller.store());
            next_bg.mode = mode;
            let ev = SettingsEvent::BackgroundChanged(next_bg);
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
                store_backdrop_preference(state.settings_controller.store()),
                BackdropPreference::Acrylic
            );
        }

        let mut back_bg = store_background_settings(state.settings_controller.store());
        back_bg.mode = BackgroundMode::None;
        let ev = SettingsEvent::BackgroundChanged(back_bg);
        apply_settings_event_to_showcase(&mut state, &ev, &mut ctx);
        assert_eq!(state.backdrop_selection.material, MaterialKind::Acrylic);
        assert_eq!(ctx.backdrop(), Some(WindowBackdropMaterial::Acrylic));

        let (mat_hc, win_hc) = resolve_showcase_effective_backdrop(
            state.settings_controller.store(),
            ThemeKind::HighContrast,
            true,
        );
        assert_eq!(mat_hc, MaterialKind::None);
        assert_eq!(win_hc, WindowBackdropMaterial::None);

        let (mat_off, win_off) = resolve_showcase_effective_backdrop(
            state.settings_controller.store(),
            ThemeKind::Dark,
            false,
        );
        assert_eq!(mat_off, MaterialKind::None);
        assert_eq!(win_off, WindowBackdropMaterial::None);
    }

    #[test]
    fn showcase_backdrop_strength_event_syncs_state_and_context() {
        let mut state = GalleryState::default();
        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
        ctx.theme = ThemeKind::Dark;

        let ev = SettingsEvent::BackdropStrengthChanged(0.42);
        apply_settings_event_to_showcase(&mut state, &ev, &mut ctx);
        assert!((state.backdrop_strength - 0.42).abs() < 1e-6);
        assert!((ctx.backdrop_strength() - 0.42).abs() < 1e-6);

        let nan_ev = SettingsEvent::BackdropStrengthChanged(f32::NAN);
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

        state
            .settings_controller
            .view_state_mut()
            .backdrop_strength_input = 0.35;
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

        state
            .settings_controller
            .view_state_mut()
            .corner_custom_n_input = 3.5;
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
        assert!(
            (unbound_settings::store_corner_settings(state.settings_controller.store()).custom_n
                - 3.5)
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn showcase_settings_three_zone_sidebar_bilingual_and_declarative_custom_module() {
        use unbound_settings::SidebarEntry;

        let controller = build_showcase_settings_controller();

        assert!(
            !controller
                .registry()
                .exceeds_sidebar_hard_limit(Some(controller.view_state())),
            "showcase sidebar visible items must not exceed SETTINGS_SIDEBAR_HARD_MAX_ITEMS"
        );
        assert_eq!(
            controller
                .registry()
                .visible_sidebar_item_count(Some(controller.view_state())),
            12
        );
        for locale in [Locale::EnUs, Locale::ZhCn] {
            let projection = controller
                .registry()
                .project_sidebar_for_state(locale, controller.view_state());
            assert!(projection.footer_items.is_empty());
            assert_eq!(projection.entries.len(), 14);
            assert!(
                !projection
                    .entries
                    .iter()
                    .any(|entry| matches!(entry, SidebarEntry::Header { .. })),
                "flat sidebar must never emit static SidebarEntry::Header"
            );

            let exp_ids: Vec<_> = projection.entries[..2]
                .iter()
                .map(|entry| match entry {
                    SidebarEntry::Item { module_id, .. } => module_id.clone(),
                    other => panic!("expected Experience item, got {other:?}"),
                })
                .collect();
            assert_eq!(
                exp_ids,
                vec![
                    SettingsModuleId::Custom(STANDARD_GENERAL_MODULE_ID.to_owned()),
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Language),
                ]
            );

            assert_eq!(projection.entries[2], SidebarEntry::Separator);
            let app_optional_ids: Vec<_> = projection.entries[3..8]
                .iter()
                .map(|entry| match entry {
                    SidebarEntry::Item { module_id, .. } => module_id.clone(),
                    other => panic!("expected App optional item, got {other:?}"),
                })
                .collect();
            assert_eq!(
                app_optional_ids,
                vec![
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Workspace),
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Shortcuts),
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Storage),
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Mcp),
                    SettingsModuleId::Builtin(BuiltinSettingsModule::SystemAndPermissions),
                ]
            );
            assert!(matches!(
                &projection.entries[8],
                SidebarEntry::Item {
                    module_id: SettingsModuleId::Custom(id),
                    ..
                } if id == SHOWCASE_CUSTOM_MODULE_ID
            ));
            assert_eq!(projection.entries[9], SidebarEntry::Separator);

            let sys_ids: Vec<_> = projection.entries[10..14]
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
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Diagnostics),
                    SettingsModuleId::Builtin(BuiltinSettingsModule::Updates),
                ]
            );
        }

        let mut state = GalleryState::default();
        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));
        let mut updater = ShowcaseUpdater::new_default();
        let install_artifacts = InstallArtifactsSettingsBridge::from_config(
            unbound_installer_bridge::InstallArtifactsConfig::new(),
        );

        let zh_ev = SettingsEvent::LocaleChanged("zh-CN".to_owned());
        apply_settings_event_to_showcase(&mut state, &zh_ev, &mut ctx);
        assert_eq!(state.locale, Locale::ZhCn);

        let toggle_key =
            unbound_settings::declarative_toggle_key(SHOWCASE_SETTING_TELEMETRY_OPT_IN);
        assert_eq!(
            handle_settings_click(
                toggle_key,
                &mut state,
                &mut ctx,
                &mut updater,
                &install_artifacts
            ),
            SettingsClickOutcome::Handled
        );
        assert_eq!(
            state
                .settings_controller
                .store()
                .get_value(SHOWCASE_SETTING_TELEMETRY_OPT_IN),
            Some(json!(false))
        );

        let soft_ev = SettingsEvent::DeclarativeValueChanged {
            key: SHOWCASE_SETTING_WORKER_THREADS.to_owned(),
            value: json!(8),
        };
        apply_settings_event_to_showcase(&mut state, &soft_ev, &mut ctx);
        assert!(state.settings_controller.store().requires_soft_restart());
    }

    #[test]
    fn reset_appearance_and_global_syncs_outline_and_focus_policy_to_app_context() {
        use unbound_app::FocusVisualPolicy;
        use unbound_theme::OutlineMetrics;

        let mut state = GalleryState::default();
        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));

        for ev in [
            SettingsEvent::OutlinePrimaryWidthChanged(3.5),
            SettingsEvent::OutlineOutsetGapChanged(2.5),
            SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
        ] {
            apply_settings_event_to_showcase(&mut state, &ev, &mut ctx);
        }
        assert!((ctx.outline_metrics().selection_outline_width - 3.5).abs() < 1e-4);
        assert!((ctx.outline_metrics().outset_gap - 2.5).abs() < 1e-4);
        assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Always);

        let reset_appearance =
            SettingsEvent::ResetRequested(Some(BuiltinSettingsModule::Appearance));
        apply_settings_event_to_showcase(&mut state, &reset_appearance, &mut ctx);
        assert_eq!(ctx.outline_metrics(), OutlineMetrics::default());
        assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Auto);

        for ev in [
            SettingsEvent::OutlinePrimaryWidthChanged(1.25),
            SettingsEvent::OutlineOutsetGapChanged(1.5),
            SettingsEvent::FocusVisualPolicyChanged(FocusVisualPolicy::Always),
        ] {
            apply_settings_event_to_showcase(&mut state, &ev, &mut ctx);
        }
        assert!((ctx.outline_metrics().selection_outline_width - 1.25).abs() < 1e-4);
        assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Always);

        let reset_all = SettingsEvent::ResetRequested(None);
        apply_settings_event_to_showcase(&mut state, &reset_all, &mut ctx);
        assert_eq!(ctx.outline_metrics(), OutlineMetrics::default());
        assert_eq!(ctx.focus_visual_policy(), FocusVisualPolicy::Auto);
    }

    #[test]
    fn follow_system_locale_and_reset_preserve_auto_locale_tag() {
        let mut state = GalleryState::default();
        let mut ctx = AppContext::new(unbound_math::Vec2::new(1280.0, 800.0));

        let zh_ev = SettingsEvent::LocaleChanged("zh-CN".to_owned());
        apply_settings_event_to_showcase(&mut state, &zh_ev, &mut ctx);
        assert_eq!(
            state.settings_controller.store().builtin().language.locale,
            "zh-CN"
        );
        assert_eq!(state.locale, Locale::ZhCn);
        assert_eq!(ctx.locale(), Locale::ZhCn);

        let auto_ev = SettingsEvent::LocaleChanged(unbound_app::AUTO_LOCALE_TAG.to_owned());
        apply_settings_event_to_showcase(&mut state, &auto_ev, &mut ctx);
        let expected_system = Locale::from_system();
        assert_eq!(
            state.settings_controller.store().builtin().language.locale,
            unbound_app::AUTO_LOCALE_TAG
        );
        assert_eq!(state.locale, expected_system);
        assert_eq!(ctx.locale(), expected_system);

        let ja_ev = SettingsEvent::LocaleChanged("ja-JP".to_owned());
        apply_settings_event_to_showcase(&mut state, &ja_ev, &mut ctx);
        assert_eq!(
            state.settings_controller.store().builtin().language.locale,
            "ja-JP"
        );

        let reset_all = SettingsEvent::ResetRequested(None);
        apply_settings_event_to_showcase(&mut state, &reset_all, &mut ctx);
        assert_eq!(
            state.settings_controller.store().builtin().language.locale,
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

        let mut state = GalleryState::default();
        let default_proj = state
            .settings_controller
            .registry()
            .project_sidebar_for_state(Locale::EnUs, state.settings_controller.view_state());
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

        let bridge =
            InstallArtifactsSandboxBackend::new(InstallArtifactsSandboxPreset::PerUser, false)
                .into_bridge();
        assert!(bridge.start_probe());
        assert!(bridge.wait_idle(Duration::from_secs(2)));
        bridge.sync(state.settings_controller.view_state_mut());

        let installed_proj = state
            .settings_controller
            .registry()
            .project_sidebar_for_state(Locale::EnUs, state.settings_controller.view_state());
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
            .settings_controller
            .view_state()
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
        bridge.sync(state.settings_controller.view_state_mut());
        assert_eq!(
            state
                .settings_controller
                .view_state()
                .install_artifacts
                .find_artifact("integration.path")
                .map(|a| a.state),
            Some(InstallArtifactStatus::Present)
        );
    }

    #[test]
    fn showcase_settings_page_passes_headless_layout_invariants() {
        use unbound_app::testing::assert_headless_layout_invariants;
        use unbound_app::{AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
        use unbound_math::Vec2;

        struct ShowcaseSettingsApp {
            gallery: GalleryState,
        }

        impl Application for ShowcaseSettingsApp {
            type State = ();

            fn init(&mut self, _: &mut AppContext) -> Self::State {}

            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                render_settings_page(ui, Rect::new(0.0, 0.0, 1280.0, 1400.0), &mut self.gallery);
            }
        }

        for module in [
            SettingsModuleId::Custom(STANDARD_GENERAL_MODULE_ID.to_owned()),
            SettingsModuleId::Builtin(BuiltinSettingsModule::Storage),
            SettingsModuleId::Builtin(BuiltinSettingsModule::Diagnostics),
            SettingsModuleId::Builtin(BuiltinSettingsModule::Updates),
            SettingsModuleId::Custom(SHOWCASE_CUSTOM_MODULE_ID.to_owned()),
        ] {
            let mut gallery = GalleryState::default();
            gallery.settings_controller.parts_mut().1.active_module = module;
            let mut rt =
                AppRuntime::new(ShowcaseSettingsApp { gallery }, Vec2::new(1280.0, 1400.0));
            let _ = rt.frame(0.0);
            assert_headless_layout_invariants(&rt);
        }
    }

    #[test]
    fn showcase_soft_restart_handler_revert_and_bilingual_banner_layout() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use unbound_app::testing::assert_headless_layout_invariants;
        use unbound_app::{AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
        use unbound_math::Vec2;

        let mut state = GalleryState::default();
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        assert!(
            !state.settings_controller.store().requires_soft_restart(),
            "showcase controller must anchor boot baseline on construction"
        );

        let restart_hits = Arc::new(AtomicUsize::new(0));
        let restart_hits_cb = Arc::clone(&restart_hits);
        state
            .settings_controller
            .set_soft_restart_handler(Some(Arc::new(move || {
                restart_hits_cb.fetch_add(1, Ordering::SeqCst);
            })));

        apply_settings_event_to_showcase(
            &mut state,
            &SettingsEvent::DeclarativeValueChanged {
                key: SHOWCASE_SETTING_WORKER_THREADS.to_owned(),
                value: json!(10),
            },
            &mut ctx,
        );
        assert!(state.settings_controller.store().requires_soft_restart());
        assert_eq!(
            state
                .settings_controller
                .store()
                .pending_soft_restart_changes()
                .len(),
            1
        );

        apply_settings_event_to_showcase(
            &mut state,
            &SettingsEvent::SoftRestartRevertRequested,
            &mut ctx,
        );
        assert!(!state.settings_controller.store().requires_soft_restart());
        assert_eq!(
            state
                .settings_controller
                .store()
                .get_value(SHOWCASE_SETTING_WORKER_THREADS),
            Some(json!(4))
        );

        struct ShowcaseSoftRestartApp {
            gallery: GalleryState,
        }
        impl Application for ShowcaseSoftRestartApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                render_settings_page(ui, Rect::new(0.0, 0.0, 1000.0, 900.0), &mut self.gallery);
            }
        }

        for locale in [Locale::EnUs, Locale::ZhCn] {
            let mut gallery = GalleryState::default();
            gallery.locale = locale;
            gallery.settings_controller.parts_mut().1.active_module =
                SettingsModuleId::Custom(SHOWCASE_CUSTOM_MODULE_ID.to_owned());
            gallery.settings_controller.handle_settings_event(
                &SettingsEvent::DeclarativeValueChanged {
                    key: SHOWCASE_SETTING_WORKER_THREADS.to_owned(),
                    value: json!(12),
                },
                WriteUrgency::Discrete,
            );
            let mut rt =
                AppRuntime::new(ShowcaseSoftRestartApp { gallery }, Vec2::new(1000.0, 900.0));
            let _ = rt.frame(0.0);
            assert_headless_layout_invariants(&rt);
        }

        apply_settings_event_to_showcase(
            &mut state,
            &SettingsEvent::DeclarativeValueChanged {
                key: SHOWCASE_SETTING_WORKER_THREADS.to_owned(),
                value: json!(12),
            },
            &mut ctx,
        );
        apply_settings_event_to_showcase(
            &mut state,
            &SettingsEvent::SoftRestartRequested,
            &mut ctx,
        );
        assert_eq!(restart_hits.load(Ordering::SeqCst), 1);
        assert!(!state.settings_controller.store().requires_soft_restart());
        assert!(state.settings_controller.view_state().soft_restart_applied);
        assert!(
            state
                .settings_controller
                .view_state()
                .soft_restart_applied_summary
                .as_deref()
                .is_some_and(|s| !s.is_empty()),
            "expected Applied receipt banner summary to be populated"
        );
    }

    #[test]
    fn showcase_floating_theme_end_to_end_preset_editor_preview_apply_discard_and_restart() {
        use std::sync::atomic::{AtomicU64, Ordering};

        use unbound_app::theme_editor_window::apply_resolved_theme_to_context;
        use unbound_math::Vec2;
        use unbound_theme::FloatingTintPreset;
        use unbound_ui::theme_editor::{ThemeEditorAction, ThemeEditorController};

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "unbound_showcase_floating_theme_e2e_{}_{id}",
            std::process::id()
        ));
        let path = dir.join("floating_theme.json");

        let mut state = GalleryState::default();
        let bridge = init_showcase_floating_theme(
            &mut state.settings_controller,
            path.clone(),
            "Unbound UI Gallery",
            ThemeKind::Dark,
            true,
        );
        let mut ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        ctx.theme = ThemeKind::Dark;

        apply_settings_event_to_showcase(
            &mut state,
            &SettingsEvent::FloatingThemePresetSelected(FloatingTintPreset::DeepClear),
            &mut ctx,
        );
        assert_eq!(
            state.settings_controller.view_state().floating_theme_preset,
            FloatingTintPreset::DeepClear
        );
        assert!(bridge.take_host_update().is_some());

        apply_settings_event_to_showcase(
            &mut state,
            &SettingsEvent::ThemeEditorOpenRequested,
            &mut ctx,
        );
        assert!(bridge.take_open_request());
        bridge.set_editor_open(true);
        assert!(bridge.keep_host_active_preview());

        let mut editor = ThemeEditorController::new(bridge.clone());
        assert!(editor.handle_action(ThemeEditorAction::SetSurfaceOpacity(0.76)));
        let preview_update = bridge
            .take_host_update()
            .expect("live preview update must be published");
        assert!(preview_update.committed_file.is_none());
        let _ = apply_resolved_theme_to_context(
            &mut ctx,
            &preview_update.resolved,
            preview_update.dirty_flags,
        );
        assert!(!sync_showcase_floating_theme(&mut state, &mut ctx));

        assert!(editor.handle_action(ThemeEditorAction::Discard));
        let discard_update = bridge
            .take_host_update()
            .expect("discard must publish rollback preview");
        assert!(discard_update.committed_file.is_none());
        assert_eq!(
            state
                .settings_controller
                .committed_floating_theme()
                .overlays
                .tint_preset,
            Some(FloatingTintPreset::DeepClear)
        );

        assert!(editor.handle_action(ThemeEditorAction::SelectPreset(
            FloatingTintPreset::CoolSlate
        )));
        assert!(editor.handle_action(ThemeEditorAction::SetSurfaceOpacity(0.82)));
        assert!(editor.handle_action(ThemeEditorAction::Apply));
        let committed_update = bridge
            .take_host_update()
            .expect("apply must publish committed update");
        assert!(committed_update.committed_file.is_some());
        bridge.set_editor_open(false);
        assert!(sync_showcase_floating_theme(&mut state, &mut ctx));
        assert_eq!(
            state.settings_controller.view_state().floating_theme_preset,
            FloatingTintPreset::CoolSlate
        );

        let mut restarted = GalleryState::default();
        let _restarted_bridge = init_showcase_floating_theme(
            &mut restarted.settings_controller,
            path,
            "Unbound UI Gallery",
            ThemeKind::Dark,
            true,
        );
        assert_eq!(
            restarted
                .settings_controller
                .view_state()
                .floating_theme_preset,
            FloatingTintPreset::CoolSlate
        );
        assert_eq!(
            restarted
                .settings_controller
                .committed_floating_theme()
                .overlays
                .surface_opacity,
            Some(0.82)
        );

        let mut hc_ctx = AppContext::new(Vec2::new(1280.0, 800.0));
        hc_ctx.theme = ThemeKind::HighContrast;
        hc_ctx.set_transparency_enabled(false);
        assert!(
            restarted
                .settings_controller
                .apply_committed_floating_theme_to_context(&mut hc_ctx)
        );
        let (hc_resolved, _) = unbound_theme::resolve_theme_file(
            restarted.settings_controller.committed_floating_theme(),
            &ThemeSet::default_set(),
            ThemeResolveContext::new(
                AccessibilityContext::new(hc_ctx.theme, hc_ctx.transparency_enabled()),
                hc_ctx.corner_context(),
                hc_ctx.ui_scale(),
            ),
        );
        assert_eq!(
            hc_resolved.surface.effective_style,
            unbound_theme::SurfaceStyle::Solid
        );
        assert_eq!(hc_ctx.theme, ThemeKind::HighContrast);
        assert!(!hc_ctx.transparency_enabled());

        let _ = std::fs::remove_dir_all(dir);
    }
}
