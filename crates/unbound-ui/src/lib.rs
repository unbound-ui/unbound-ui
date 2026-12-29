pub mod canvas;
pub mod desktop;
pub mod i18n {
    pub use unbound_i18n::*;
}
pub mod json_ui_state_store;
pub mod layout;
pub mod navigation;
pub mod reset;
pub mod settings;
#[cfg(feature = "surfaces")]
pub mod surfaces;
pub mod text;
pub mod theme_editor;
pub mod welcome;

pub mod app {
    pub use unbound_app::assets::AssetHub;
    pub use unbound_app::console_capture::{self as console, ConsoleCaptureConfig};
    pub use unbound_app::control_plane::InspectDiagnostic;
    pub use unbound_app::form::{
        BoundSyncState, FormBindingStore, FormMutator, SyncOutcome, WidgetValue,
    };
    pub use unbound_app::icon::AppIcon;
    pub use unbound_app::scale_osd::{ScaleOsdButton, ScaleOsdConfig, ScaleOsdFrame};
    pub use unbound_app::splash::{
        SplashBackground, SplashConfig, SplashController, SplashFrame, SplashPhase,
        SplashTickResult, StartupHandle, WakeHandle,
    };
    pub use unbound_app::theme_editor_window::{
        THEME_EDITOR_WINDOW_DEFAULT_HEIGHT, THEME_EDITOR_WINDOW_DEFAULT_WIDTH,
        THEME_EDITOR_WINDOW_MIN_HEIGHT, THEME_EDITOR_WINDOW_MIN_WIDTH, ThemeEditorAppFactory,
        ThemeEditorBoxedApp, ThemeEditorBridge, ThemeEditorEventOutcome, ThemeEditorHostEnv,
        ThemeEditorHostUpdate, ThemeEditorWindowSurface, apply_resolved_theme_to_context,
        format_theme_editor_window_title, resolve_safe_editor_theme_kind, safe_theme_lut,
        safe_theme_palette, theme_dirty_flags_to_app_dirty_flags, theme_editor_window_config,
    };
    pub use unbound_app::{
        ABSOLUTE_MIN_ZOOM, CameraSyncGroup, CameraSyncMode, CanvasCamera2D, DEFAULT_MAX_SYNC_ZOOM,
        DEFAULT_MIN_SYNC_ZOOM, DEFAULT_MIN_ZOOM, DEFAULT_PRIMARY_SYNC_GROUP,
        MIDDLE_DOUBLE_CLICK_MAX_DIST_PX, MIDDLE_DOUBLE_CLICK_MS, MIDDLE_ROTATE_SHIFT_STEP_DEG,
        MIDDLE_ROTATE_SNAP_STEP_DEG, MIDDLE_ROTATE_SNAP_TOLERANCE_DEG, MiddleRotateSessionState,
        MultiSyncGroupRouter, OrthoDualSourceProjection, PresentationSyncChange,
        ROTATE_ANIM_DURATION_SECS, ROTATE_STEP_DEG, RotationSnapResult, StageCameraInput,
        SyncAngleTransition, SyncBroadcastOutcome, SyncFilterMask, SyncGroupConfig, SyncScaleSpace,
        SyncViewportTransition, SyncedPaneCamera, SyncedViewportState, TransitionCoordMode,
        VIEWPORT_TRANSITION_DURATION_SECS, ViewportCamera2D, apply_ortho_view_inverse,
        apply_ortho_view_matrix, clamp_sync_zoom, compute_dynamic_min_zoom,
        compute_ortho_dual_source_uv, compute_rotated_fit_zoom, compute_rotation_snap,
        compute_step_snap_rotation, format_zoom_percent, format_zoom_percent_value,
        is_reserved_global_alt_shortcut, is_right_angle_multiple, normalize_angle_360,
        resolve_keyboard_targets, resolve_wheel_target, rotated_bounding_size,
        shortest_angle_delta_deg,
    };
    pub use unbound_app::{
        AppContext, AppEvent, AppHealthSnapshot, AppRuntime, AppVersionInfo, Application,
        BuiltinLifecycleCapabilityProvider, CAPABILITY_APP_CAPABILITIES,
        CAPABILITY_APP_GRACEFUL_EXIT, CAPABILITY_APP_HEALTH, CAPABILITY_APP_VERSION,
        CAPABILITY_PROTOCOL_VERSION, CapabilityRegistrar, ControlPlanePolicy, DagTableRowInput,
        DagTableSpec, DirtyFlags, EventOutcome, GracefulExitDecision, HostCapabilities,
        HostProfile, InlineBadgeStripSpec, LayoutQuery, LoadingGateState, LoadingPlaceholder,
        LoadingTierPolicy, MotionPolicy, PageTransitionFrame, PageTransitionState,
        PersistedUiStateSnapshot, PopupSizeStore, PromptDecisionRegistry, PromptDecisionStore,
        Propagation, ReorderLayoutStore, ScrollViewConfig, SemanticRegion, SkeletonDesc,
        TextHitSpan, TransitionMode, ViewBuilder, ViewContext,
    };
    pub use unbound_app::{
        COMPARE_FLAG_WIPE_CLIP_RECT, CompareColorMap, CompareDiffBinding, CompareDiffOp,
        CompareDiffParams, CompareMode, CompareSecondarySource, ContextMenuScreenshotPolicy,
        CustomLayoutEmitContext, CustomViewportFrameEntry, ExternalTextureAddressMode,
        ExternalTextureFilter, ExternalTextureFormat, ExternalTextureHandle, GpuCompareDiffParams,
        HdrAlphaMode, HdrChannelMode, HdrDiagnosticsConfig, HdrInspectorParams, HdrNormalMode,
        HdrToneMapOp, IMAGE_FLAG_COMPARE_DIFF, IMAGE_FLAG_TRANSPARENT_BORDER, LaunchMode,
        LaunchOptions, ManagedExternalTextureDesc, ModalAction, ModalSizePreset,
        MultiWindowCoordinator, StandardAlertDialog, StandardModal, StandardModalSpec,
        StandardModalWithFooter, TextureAddressMode, ViewportId, WindowCommand,
        WindowContentShieldState, WrappedTextDesc, evaluate_compare_texels,
        evaluate_compare_texels_in_viewport, evaluate_compare_texels_in_viewport_scaled,
    };
    pub use unbound_app::{
        avoidance_session, camera_sync, canvas_camera, capability, console_capture, crash,
        date_time, external_drag_probe, floating_surface, flyout, form, host_capabilities,
        idle_auto_hide, input_arbiter, key_scope, launch, multi_window, panel_stack,
        path_completion, path_picker_dialog, path_picker_drop, persistence, scale_osd, splash,
        ui_state_scope,
    };
    pub use unbound_app::{command_palette_input_key, tour_widget_key};
}

pub use unbound_app::crash;

pub mod widgets {
    pub use unbound_widgets::overlay::{
        BackdropRequest, MountedKey, OverlayAnchor, OverlayKind, OverlayMotionKind,
        OverlayPaddingPreset, ResolvedOverlayMotion,
    };
    pub use unbound_widgets::*;
}

pub mod theme {
    pub use unbound_theme::*;
}

pub mod input {
    pub use unbound_app::input_arbiter;
    pub use unbound_app::{
        CommandId, CommandRegistry, CustomCursorId, F6Result, FocusCause, FocusChanged, FocusId,
        FocusNode, FocusScope, FocusTrapLevel, FocusVisualPolicy, FocusVisualState, InputChord,
        KeyChord, KeymapOverrides, Modifiers, NavAction, NavOutcome, NavState, NavTopology,
        PlatformKey, PointerButton, PointerEvent, RoutingPlan, RovingKey, RovingPolicy, ScopeId,
        ShortcutEngine, ShortcutInputEvent, TabNavigationMode, TextInputMode, TreeNavContext,
        TreeNavOp, TriggerPhase, VirtualCollectionKind, builtin_commands, builtin_contexts,
        derive_focus_id, derive_item_id, derive_scope_id, step_nav, step_nav_with_custom,
    };
}

pub mod abi {
    pub use unbound_app::{Edges, FillColor, NodeCursorIcon};
    pub use unbound_widgets::{LayerDepth, LayerTier};
}

pub mod gpu {
    pub use unbound_gpu::*;
}

pub mod asset {
    pub use unbound_app::assets::*;
}

pub mod workspace {
    pub use unbound_workspace::*;
}

pub mod platform {
    pub use unbound_platform::*;
}

pub mod math {
    pub use unbound_math::*;
}

pub mod icons {
    pub use unbound_icons::*;
}

pub mod devtools {
    pub use unbound_devtools::*;
}

#[cfg(feature = "updater")]
pub mod updater {
    pub use unbound_updater_ui::*;
}

pub mod prelude {
    pub use crate::canvas::UiCanvas;
    pub use crate::desktop::{
        AppConfig, AppContext, AppVersionInfo, BackdropPreference, CapabilityError,
        CapabilityProvider, CapabilityRegistrar, CapabilityResult, CapabilityRisk, CapabilitySpec,
        GracefulExitDecision, InvocationContext, ThemePreference, TitleBarConfig, UnboundApp,
        WakeHandle, run_app,
    };
    pub use crate::layout::{HStack, ScrollState, VStack, WidgetRouter};
    pub use crate::text::TextSystem;
    pub use unbound_app::assets::AssetHub;
    pub use unbound_app::form::{BoundSyncState, FormBindingStore, SyncOutcome};
    pub use unbound_app::{
        AppEvent, AppRuntime, Application, DirtyFlags, Edges, EventOutcome, Modifiers,
        PointerButton, ScrollViewConfig, ViewBuilder,
    };
    pub use unbound_icons::{FluentIcon, IconVariant};
    pub use unbound_math::{Color, Rect, Vec2};
    pub use unbound_platform::WindowBackdropMaterial;
    pub use unbound_theme::{Palette, ThemeKind, ThemeSet, Token};
    pub use unbound_widgets::overlay::{MountedKey, OverlayAnchor};
    pub use unbound_widgets::{
        LayerDepth, LayerTier, PersistKey, UiWidget, WidgetEventHandling, WidgetReduceOutcome,
    };
}

#[cfg(test)]
mod facade_contract_tests {
    use crate::{
        abi, app, asset, crash, desktop, gpu, icons, input, math, platform, prelude, theme,
        widgets, workspace,
    };

    #[test]
    fn facade_domain_modules_expose_core_wave2_entrypoints() {
        let _tier = abi::LayerTier::Flow;
        let _depth = abi::LayerDepth::local(0);
        let _edges = abi::Edges::ZERO;
        let _btn = input::PointerButton::Left;
        let _rect = math::Rect::ZERO;
        let _token = theme::Token::TEXT_PRIMARY;
        let _icon = icons::FluentIcon::Settings;
        let _key = widgets::MountedKey::from_raw(1);
        let _anchor = widgets::OverlayAnchor::Mounted(_key);
        let _sync = app::BoundSyncState::new(1, app::WidgetValue::Bool(true));
        let _outcome = app::SyncOutcome::Initialized;
        let _ = _outcome.should_apply_to_widget();
        let _persist = widgets::PersistKey::new("facade.contract");
        let _drag = workspace::ActiveDragKind::None;
        let _chevron = widgets::ChevronVisibility::Always;
        let _mat = platform::WindowBackdropMaterial::Mica;
        let _preset = crash::CrashPreset::DesktopApp;

        fn _assert_types<A: app::Application, U: desktop::UnboundApp>(
            _rt: Option<app::AppRuntime<A>>,
            _hub: Option<asset::AssetHub>,
            _cfg: Option<desktop::AppConfig>,
            _adapter: Option<desktop::FacadeAppAdapter<U>>,
            _present: Option<gpu::PresentSyncMode>,
            _crash_rt: Option<crash::CrashRuntime>,
        ) {
        }
    }

    #[test]
    fn prelude_exposes_core_symbols_with_strict_budget() {
        let _tier = prelude::LayerTier::Flow;
        let _depth = prelude::LayerDepth::tier(prelude::LayerTier::Flow, 0);
        let _edges = prelude::Edges::ZERO;
        let _btn = prelude::PointerButton::Left;
        let _key = prelude::MountedKey::from_raw(7);
        let _anchor = prelude::OverlayAnchor::Mounted(_key);
        let _outcome = prelude::SyncOutcome::Unchanged;
        let _scroll = prelude::ScrollViewConfig::vertical();
        let _handling = prelude::WidgetEventHandling::Ignored;

        fn _assert_prelude_types<A: prelude::Application>(
            _rt: Option<prelude::AppRuntime<A>>,
            _hub: Option<prelude::AssetHub>,
            _sync: Option<prelude::BoundSyncState>,
            _store: Option<prelude::FormBindingStore>,
            _app: Option<prelude::AppConfig>,
            _wake: Option<prelude::WakeHandle>,
        ) {
        }
    }

    #[test]
    fn facade_exposes_unified_canvas_multiviewport_sync_and_spatial_clip_contracts() {
        let source_id = widgets::CanvasSourceId(1);
        let scene_id = widgets::CanvasSceneId(1);
        let pane_id = widgets::StagePaneId(1);
        let scene = widgets::CanvasSceneSpec::single(scene_id, source_id);
        let policy = widgets::AttributeScopePolicy::default_policy();
        let viewport = widgets::SceneViewportSpec::new(pane_id, scene_id);
        let effective = viewport.resolve_presentation(&scene, &policy);
        assert_eq!(effective.tiling, widgets::ViewportTilingMode::Off);

        let layout = widgets::StageLayout::from_preset(
            widgets::StagePreset::Grid2x2,
            &[
                widgets::StagePaneId(1),
                widgets::StagePaneId(2),
                widgets::StagePaneId(3),
                widgets::StagePaneId(4),
            ],
        );
        assert_eq!(layout.max_panes, widgets::MAX_STAGE_PANES);
        let _scene_preset = widgets::SceneStageLayoutPreset::from_layout("quad", &layout, policy);
        let _tree_preset = widgets::StageTreePreset::from_layout("quad", &layout);

        let mut router = app::MultiSyncGroupRouter::new();
        router.set_group_config(
            app::DEFAULT_PRIMARY_SYNC_GROUP,
            app::SyncGroupConfig::new(
                app::SyncScaleSpace::NormalizedFit,
                app::SyncFilterMask::default_mask(),
            ),
        );
        let _cam = app::CanvasCamera2D::default();

        let clips = gpu::build_parallel_stripe_clips([0.0, 0.0, 100.0, 100.0], 0.0, &[0.5]);
        assert_eq!(clips.len(), 2);
        let _mode = gpu::SpatialClipMode::LinearBand;
        let _flag = gpu::CLIP_FLAG_SPATIAL_CLIP;

        let ctrl = widgets::MultiLayerWipeController::new(3);
        assert_eq!(
            ctrl.state().mode,
            widgets::WipeGeometryMode::ParallelStripes
        );
        assert_eq!(ctrl.chrome_opacity(), 0.0);
    }
}
