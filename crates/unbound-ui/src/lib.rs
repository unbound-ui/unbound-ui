//! `unbound-ui` 外部桌面应用唯一域门面（Facade）。
//!
//! 对外按域具名导出核心能力，不再在 crate 根部平铺近百条重导出，也不再占用 `app`
//! 命名空间：
//! - [`desktop`]：开箱即用的桌面应用宿主（[`desktop::UnboundApp`]、[`desktop::run_app`]、
//!   [`desktop::FacadeAppAdapter`]、[`desktop::AppConfig`]、[`desktop::AppContext`] 与
//!   [`desktop::WakeHandle`]）；
//! - [`app`]：应用运行时与状态域（`unbound-app`，含 `AppRuntime`、`AssetHub`、
//!   `BoundSyncState`、`SyncOutcome`、`FormBindingStore`、`ViewBuilder` 等）；
//! - [`widgets`] / [`theme`] / [`input`] / [`abi`] / [`gpu`] / [`asset`] / [`canvas`] /
//!   [`text`] / [`settings`] / [`workspace`] / [`platform`] / [`math`] / [`icons`] /
//!   [`devtools`]：按域具名子模块；
//! - [`prelude`]：唯一权威精简预导入集合（≤ 50 个最高频核心符号）。
//!
//! 独立引擎与低频工具包（如 3D 渲染管线、DAG 布局、MCP 与独立更新器）保持直连，不塞入门面。
//! 默认启用 `surfaces` feature 以暴露 [`surfaces`]（`unbound-surfaces`），启用 `updater`
//! feature 时可选暴露 [`updater`] 模块。

pub mod canvas;
pub mod desktop;
/// 按域导出的核心国际化基础类型公开面（`unbound-i18n`）。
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
pub mod welcome;

/// 按域导出的应用运行时与状态管理公开面（`unbound-app`）。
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
    pub use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, ControlPlanePolicy, DagTableRowInput,
        DagTableSpec, DirtyFlags, EventOutcome, HostCapabilities, HostProfile,
        InlineBadgeStripSpec, LayoutQuery, LoadingGateState, LoadingPlaceholder, LoadingTierPolicy,
        MotionPolicy, PageTransitionFrame, PageTransitionState, PersistedUiStateSnapshot,
        PopupSizeStore, PromptDecisionRegistry, PromptDecisionStore, Propagation,
        ReorderLayoutStore, ScrollViewConfig, SemanticRegion, SkeletonDesc, TextHitSpan,
        TransitionMode, ViewBuilder, ViewContext,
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
        avoidance_session, console_capture, crash, date_time, external_drag_probe,
        floating_surface, flyout, form, host_capabilities, idle_auto_hide, input_arbiter,
        key_scope, launch, multi_window, panel_stack, path_completion, path_picker_dialog,
        path_picker_drop, persistence, scale_osd, splash, ui_state_scope,
    };
    pub use unbound_app::{command_palette_input_key, tour_widget_key};
}

/// 顶层统一崩溃运行时与诊断工具箱公开面（`unbound_app::crash`）。
pub use unbound_app::crash;

/// 按域导出的组件库公开面（`unbound-widgets`）。
pub mod widgets {
    pub use unbound_widgets::overlay::{
        BackdropRequest, MountedKey, OverlayAnchor, OverlayKind, OverlayMotionKind,
        OverlayPaddingPreset, ResolvedOverlayMotion,
    };
    pub use unbound_widgets::*;
}

/// 按域导出的主题与令牌公开面（`unbound-theme`）。
pub mod theme {
    pub use unbound_theme::*;
}

/// 按域导出的输入、快捷键与焦点路由公开面（经由 `unbound-app` 透出）。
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

/// 按域导出的节点、布局与层级 ABI 基础类型公开面。
pub mod abi {
    pub use unbound_app::{Edges, FillColor, NodeCursorIcon};
    pub use unbound_widgets::{LayerDepth, LayerTier};
}

/// 按域导出的 GPU 与自定义视口管线公开面（`unbound-gpu`）。
pub mod gpu {
    pub use unbound_gpu::*;
}

/// 按域导出的异步资源与缓存公开面（`unbound-app::assets`）。
pub mod asset {
    pub use unbound_app::assets::*;
}

/// 按域导出的工作空间、拖拽与拖放守卫公开面（`unbound-workspace`）。
pub mod workspace {
    pub use unbound_workspace::*;
}

/// 按域导出的跨平台窗口、剪贴板与系统能力公开面（`unbound-platform`）。
pub mod platform {
    pub use unbound_platform::*;
}

/// 按域导出的几何与色彩数学类型公开面（`unbound-math`）。
pub mod math {
    pub use unbound_math::*;
}

/// 按域导出的图标与图集公开面（`unbound-icons`）。
pub mod icons {
    pub use unbound_icons::*;
}

/// 按域导出的开发者工具与诊断契约公开面（`unbound-devtools`）。
pub mod devtools {
    pub use unbound_devtools::*;
}

/// 可选更新器 UI 桥接公开面（`updater` feature）。
#[cfg(feature = "updater")]
pub mod updater {
    pub use unbound_updater_ui::*;
}

/// 唯一权威精简预导入模块（严格 ≤ 50 个最高频核心符号）。
pub mod prelude {
    pub use crate::canvas::UiCanvas;
    pub use crate::desktop::{
        AppConfig, AppContext, BackdropPreference, ThemePreference, TitleBarConfig, UnboundApp,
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
        // 验证域模块下的核心类型路径完整性。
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

        // 确认类型签名可在域模块之间一致对齐。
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
        // 确认 prelude 中包含全部约定高频入口，且不引入重复命名空间污染。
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
}
